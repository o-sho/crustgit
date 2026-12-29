//! Logs 画面用データモデル・Git 取得ロジック・各種パーサーモジュール。
//!
//! コミット履歴（`git log -z`）、前後コミット（`fetch_surrounding_commits`）、
//! マージ内子コミット、変更ファイル差分（`git diff-tree -z`）の取得とパースを担当します。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;

use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::output::{decode_git_output, format_git_command_error, sanitize_display_text};
use crate::git::repo::GitRepo;
use crate::git::status::SpecialStatus;

/// コミット検索の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    /// コミットメッセージ（`--grep --fixed-strings`）。
    Message,
    /// 作成者（`--author --fixed-strings`）。
    Author,
    /// コミットハッシュ（前方一致）。
    Hash,
    /// ファイルパス（Windows 準拠ワイルドカード / 部分一致）。
    Path,
}

/// コミットに付与された参照バッジ（リモートブランチ・タグ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefBadge {
    /// リモート追跡ブランチ（例: `origin/main`）。
    Remote(String),
    /// タグ（例: `v1.0.0`）。
    Tag(String),
}

/// コミット一覧の1行を表すエントリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitEntry {
    /// 40/64桁のフルハッシュ（`%H`）。Git コマンド引数には必ずこちらを使用する。
    pub full_hash: String,
    /// 画面表示用の先頭7桁短縮ハッシュ。
    pub short_hash: String,
    /// 親コミットのフルハッシュ一覧（`%P`）。
    pub parents: Vec<String>,
    /// リモート参照・タグのバッジ一覧（`%D` から抽出）。
    pub refs: Vec<RefBadge>,
    /// コミットメッセージ1行目（`%s`）。
    pub subject: String,
    /// コミットメッセージ本文（`%b`）。
    pub body: String,
    /// 作成者名（`%an`）。
    pub author_name: String,
    /// 作成者メールアドレス（`%ae`）。
    pub author_email: String,
    /// 作成日時（`%ad`）。
    pub date: String,
}

impl CommitEntry {
    /// 親コミットが2つ以上あるマージコミットかどうかを返します。
    pub fn is_merge(&self) -> bool {
        self.parents.len() >= 2
    }
}

/// マージコミット詳細ペインに表示する子コミット情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedSubCommit {
    /// 40/64桁のフルハッシュ。
    pub full_hash: String,
    /// 先頭7桁の短縮ハッシュ。
    pub short_hash: String,
    /// 作成日時。
    pub date: String,
    /// 作成者名。
    pub author_name: String,
    /// コミットメッセージ1行目。
    pub subject: String,
}

/// コミット内の変更ファイル情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogFileChange {
    /// 変更ステータス（`A`/`M`/`D`/`R`/`C`/`T`/`U`）。
    pub status: String,
    /// ファイルパス（リネーム・コピー時は変更後パス）。
    pub path: String,
    /// リネーム・コピー時の変更前パス。
    pub old_path: Option<String>,
    /// 追加行数（バイナリ時は `None`）。
    pub added: Option<usize>,
    /// 削除行数（バイナリ時は `None`）。
    pub deleted: Option<usize>,
    /// バイナリファイルかどうか（`--numstat` が `-` の場合 `true`）。
    pub is_binary: bool,
    /// サブモジュール（gitlink / モード `160000`）かどうか。
    pub is_submodule: bool,
}

impl LogFileChange {
    /// 削除されたファイルかどうか（通常モードの `D` および `--cc` モードの `DD` 等）を返します。
    pub fn is_deleted(&self) -> bool {
        !self.status.is_empty() && self.status.chars().all(|c| c == 'D')
    }
}

/// Logs 画面ヘッダー用のリポジトリ状態スナップショット。
#[derive(Debug, Clone, Default)]
pub struct LogsHeaderSnapshot {
    /// 現在のブランチ名（Detached HEAD 時は短縮ハッシュ等）。
    pub current_branch: String,
    /// Detached HEAD 状態かどうか。
    pub is_detached: bool,
    /// 上流に対する先行コミット数（`ahead`）。
    pub ahead: usize,
    /// 上流に対する遅延コミット数（`behind`）。
    pub behind: usize,
    /// 特殊状態（`MERGE_HEAD` 等）。
    pub special_status: Option<SpecialStatus>,
    /// 現在のブランチの上流追跡ブランチ名（例: `"origin/main"`）。
    pub upstream_branch: Option<String>,
    /// 現在の `HEAD` が指すフルハッシュ。
    pub head_commit_hash: Option<String>,
    /// 選択可能なブランチ一覧（ローカル＋リモート、シンボリックRef除外）。
    pub branches: Vec<String>,
}

/// フルハッシュから画面表示用の先頭7桁短縮ハッシュを生成します。
pub fn to_short_hash(full_hash: &str) -> String {
    full_hash.chars().take(7).collect()
}

/// `git log --decorate=full` の `%D` 装飾文字列をパースして `RefBadge` のリストを返します。
///
/// - `tag: refs/tags/<name>`（または `tag: <name>`）は `RefBadge::Tag(<name>)` としてすべて保持します。
/// - リモート参照（`refs/remotes/<remote>/<branch>`、ただし `.../HEAD` を除く）は `RefBadge::Remote` として保持します。
/// - ローカルブランチ（`refs/heads/...`）・`HEAD` 単体・`HEAD -> ...`・未修飾トークンは無視します。
pub fn parse_ref_badges(decorations: &str) -> Vec<RefBadge> {
    let mut badges = Vec::new();
    for raw in decorations.split(',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        if let Some(tag_name) = token.strip_prefix("tag: ") {
            let tag = tag_name.trim();
            let tag = tag.strip_prefix("refs/tags/").unwrap_or(tag);
            if !tag.is_empty() {
                badges.push(RefBadge::Tag(tag.to_string()));
            }
            continue;
        }
        // "HEAD -> ...", "HEAD", ローカルブランチ, ".../HEAD" シンボリックRefは除外する
        if token == "HEAD"
            || token.starts_with("HEAD -> ")
            || token.starts_with("refs/heads/")
            || token.ends_with("/HEAD")
        {
            continue;
        }
        // リモート追跡ブランチ（例: "refs/remotes/origin/main"）のみ保持する
        if let Some(remote) = token.strip_prefix("refs/remotes/") {
            let remote = remote.trim();
            if !remote.is_empty() {
                badges.push(RefBadge::Remote(remote.to_string()));
            }
        }
    }
    badges
}

/// `git log -z` 出力をパースして `CommitEntry` のベクタを返します。
pub fn parse_commit_log_output(raw: &[u8]) -> Vec<CommitEntry> {
    let mut entries = Vec::new();
    for record in raw.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let mut fields = text.split('\x1f');
        let full_hash = match fields.next() {
            Some(h) if !h.trim().is_empty() => h.trim().to_string(),
            _ => continue,
        };
        let parents_raw = fields.next().unwrap_or("");
        let parents: Vec<String> = parents_raw
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .collect();
        let decorations = fields.next().unwrap_or("");
        let refs = parse_ref_badges(decorations);
        let subject = sanitize_display_text(fields.next().unwrap_or("")).replace('\n', " ");
        let body = sanitize_display_text(fields.next().unwrap_or(""))
            .trim_end()
            .to_string();
        let author_name = fields.next().unwrap_or("").to_string();
        let author_email = fields.next().unwrap_or("").to_string();
        let date = fields.next().unwrap_or("").to_string();

        entries.push(CommitEntry {
            short_hash: to_short_hash(&full_hash),
            full_hash,
            parents,
            refs,
            subject,
            body,
            author_name,
            author_email,
            date,
        });
    }
    entries
}

/// Logs 画面ヘッダー用のリポジトリ状態スナップショットを取得します。
pub fn fetch_logs_header_snapshot(working_dir: &Path) -> LogsHeaderSnapshot {
    let repo = GitRepo::new(working_dir);
    let mut snap = LogsHeaderSnapshot {
        special_status: repo.special_status(),
        ..Default::default()
    };

    // 現在のブランチ名 / Detached HEAD 状態
    let branch_out = repo
        .command(false)
        .args(["symbolic-ref", "--short", "HEAD"])
        .output();
    if let Ok(out) = branch_out {
        if out.status.success() {
            snap.current_branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
            snap.is_detached = false;
        } else {
            snap.is_detached = true;
            if let Ok(rev_out) = repo
                .command(false)
                .args(["rev-parse", "--short", "HEAD"])
                .output()
            {
                if rev_out.status.success() {
                    snap.current_branch =
                        format!("HEAD ({})", String::from_utf8_lossy(&rev_out.stdout).trim());
                } else {
                    snap.current_branch = "HEAD (unborn)".to_string();
                }
            }
        }
    }

    // 現在の HEAD フルハッシュ
    snap.head_commit_hash = resolve_ref_full_hash(working_dir, "HEAD");

    // 上流追跡ブランチ名と Ahead / Behind 数（上流ブランチが存在する場合）
    if !snap.is_detached {
        if let Ok(up_out) = repo
            .command(false)
            .args(["rev-parse", "--symbolic-full-name", "@{upstream}"])
            .output()
            && up_out.status.success()
        {
            let raw = String::from_utf8_lossy(&up_out.stdout);
            let s = raw.trim();
            let up = s
                .strip_prefix("refs/remotes/")
                .or_else(|| s.strip_prefix("refs/heads/"))
                .unwrap_or(s);
            if !up.is_empty() {
                snap.upstream_branch = Some(up.to_string());
            }
        }
        if let Ok(ab_out) = repo
            .command(false)
            .args(["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])
            .output()
            && ab_out.status.success()
        {
            let text = String::from_utf8_lossy(&ab_out.stdout);
            let mut parts = text.split_whitespace();
            if let (Some(b), Some(a)) = (parts.next(), parts.next()) {
                snap.behind = b.parse::<usize>().unwrap_or(0);
                snap.ahead = a.parse::<usize>().unwrap_or(0);
            }
        }
    }

    // 選択可能なブランチ一覧（ローカル + リモート、シンボリックRef除外）
    if let Ok(refs_out) = repo
        .command(false)
        .args([
            "for-each-ref",
            "--format=%(refname)%09%(symref)",
            "refs/heads",
            "refs/remotes",
        ])
        .output()
        && refs_out.status.success()
    {
        let text = String::from_utf8_lossy(&refs_out.stdout);
        for line in text.lines() {
            let mut cols = line.splitn(2, '\t');
            let full_ref = cols.next().unwrap_or("").trim();
            let symref = cols.next().unwrap_or("").trim();
            // シンボリックRef（例: origin/HEAD）は除外する
            if !symref.is_empty() {
                continue;
            }
            let is_remote = full_ref.starts_with("refs/remotes/");
            let Some(name) = full_ref
                .strip_prefix("refs/heads/")
                .or_else(|| full_ref.strip_prefix("refs/remotes/"))
            else {
                continue;
            };
            if !name.is_empty() && !(is_remote && name.ends_with("/HEAD")) {
                snap.branches.push(name.to_string());
            }
        }
    }
    snap
}

/// 短縮ブランチ名を完全修飾参照（`refs/heads/...` / `refs/remotes/...`）へ解決します。
///
/// 空文字・`HEAD`・既に `refs/` 始まり・40桁16進ハッシュはそのまま返します。
/// 同名タグが存在する場合でもブランチ側を優先して解決します。
pub(crate) fn resolve_branch_full_ref(working_dir: &Path, target_ref: &str) -> String {
    let target = target_ref.trim();
    if target.is_empty() {
        return "HEAD".to_string();
    }
    if target == "HEAD"
        || target.starts_with("refs/")
        || (target.len() == 40 && target.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return target.to_string();
    }
    let head_ref = format!("refs/heads/{target}");
    if GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", "--quiet", &head_ref])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return head_ref;
    }
    let remote_ref = format!("refs/remotes/{target}");
    if GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", "--quiet", &remote_ref])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return remote_ref;
    }
    target.to_string()
}

/// 指定された `target_ref` のフルハッシュを解決します。
pub fn resolve_ref_full_hash(working_dir: &Path, target_ref: &str) -> Option<String> {
    let r = resolve_branch_full_ref(working_dir, target_ref);
    if crate::git::validate::validate_revision_arg(&r).is_err() {
        return None;
    }
    GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", &r])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 指定された `target_ref` がリモートブランチ（`refs/remotes/<target_ref>`）かどうかを判定します。
pub fn is_remote_ref(working_dir: &Path, target_ref: &str) -> bool {
    let target = target_ref.trim();
    if target.is_empty()
        || target == "HEAD"
        || target.starts_with("refs/heads/")
        || target.starts_with("refs/tags/")
    {
        return false;
    }
    let ref_path = if target.starts_with("refs/remotes/") {
        target.to_string()
    } else {
        format!("refs/remotes/{target}")
    };
    GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", "--quiet", &ref_path])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 指定された `target_ref` に対応する追跡リモートブランチ名を解決します。
///
/// - `target_ref` がリモートブランチ（`refs/remotes/<target_ref>`）なら `Some(target_ref)` を返します。
/// - `"HEAD"` またはローカルブランチなら `@{upstream}` で取得した追跡リモート名を返します。
pub fn resolve_upstream_branch(working_dir: &Path, target_ref: &str) -> Option<String> {
    let target = if target_ref.trim().is_empty() {
        "HEAD"
    } else {
        target_ref.trim()
    };
    if is_remote_ref(working_dir, target) {
        return Some(
            target
                .strip_prefix("refs/remotes/")
                .unwrap_or(target)
                .to_string(),
        );
    }

    let resolved = resolve_branch_full_ref(working_dir, target);
    let query = if resolved == "HEAD" {
        "@{upstream}".to_string()
    } else if let Some(local_name) = resolved.strip_prefix("refs/heads/") {
        // Git の `<branch>@{upstream}` は短縮ブランチ名のみ受け付けるため `refs/heads/` を除去する
        format!("{local_name}@{{upstream}}")
    } else {
        format!("{resolved}@{{upstream}}")
    };
    GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--symbolic-full-name", &query])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            let raw = String::from_utf8_lossy(&o.stdout);
            let s = raw.trim();
            s.strip_prefix("refs/remotes/")
                .or_else(|| s.strip_prefix("refs/heads/"))
                .unwrap_or(s)
                .to_string()
        })
        .filter(|s| !s.is_empty())
}

/// 対象ブランチと追跡リモートの進行（`ahead`）・分岐（`behind`）ハッシュ集合を取得します。
///
/// リモートブランチ直接閲覧時や追跡リモート未設定時は、両方とも空集合を返します。
pub fn fetch_branch_divergence_sets(
    working_dir: &Path,
    target_ref: &str,
    upstream_branch: Option<&str>,
    is_remote_target: bool,
) -> (HashSet<String>, HashSet<String>) {
    if is_remote_target {
        return (HashSet::new(), HashSet::new());
    }
    let Some(up) = upstream_branch.filter(|s| !s.is_empty()) else {
        return (HashSet::new(), HashSet::new());
    };
    let target = resolve_branch_full_ref(working_dir, target_ref);
    let up_ref = resolve_branch_full_ref(working_dir, up);

    let collect_rev_list = |range: &str| -> HashSet<String> {
        GitRepo::new(working_dir)
            .command(false)
            .args(["rev-list", range])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    };

    let ahead = collect_rev_list(&format!("{up_ref}..{target}"));
    let behind = collect_rev_list(&format!("{target}..{up_ref}"));
    (ahead, behind)
}

/// 対象リファレンスの第1親本線（`git rev-list --first-parent`）に含まれるコミットハッシュ集合を取得します。
pub fn fetch_first_parent_hashes(
    working_dir: &Path,
    target_ref: &str,
    limit: Option<usize>,
) -> HashSet<String> {
    let target = resolve_branch_full_ref(working_dir, target_ref);
    if crate::git::validate::validate_revision_arg(&target).is_err() {
        return HashSet::new();
    }
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["rev-list", "--first-parent"]);
    if let Some(n) = limit {
        cmd.args(["-n", &n.to_string()]);
    }
    cmd.arg(&target);
    cmd.output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// 4文字以上の16進数ハッシュプレフィックスを `git rev-parse` でフルハッシュへ解決します。
///
/// 同名のブランチ／タグ名への誤解決を防ぐため、解決されたフルハッシュが
/// `needle_lower` で前方一致する場合のみ `Some` を返します。
fn resolve_commit_hash_prefix(working_dir: &Path, needle_lower: &str) -> Option<String> {
    if needle_lower.len() < 4 || !needle_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let spec = format!("{needle_lower}^{{commit}}");
    GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", "--quiet", &spec])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|h| !h.is_empty() && h.to_ascii_lowercase().starts_with(needle_lower))
}

/// `commit_hash` が `branch_ref` の履歴（祖先）に含まれているかを判定します。
fn is_commit_ancestor_of(working_dir: &Path, commit_hash: &str, branch_ref: &str) -> bool {
    GitRepo::new(working_dir)
        .command(false)
        .args(["merge-base", "--is-ancestor", commit_hash, branch_ref])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 特定コミット1件を日付・パスフィルタ付き（`--no-walk`）で取得します。
fn fetch_single_commit_log_with_filters(
    working_dir: &Path,
    resolved_full_hash: &str,
    since_date: Option<&str>,
    until_date: Option<&str>,
    show_out_of_scope: bool,
    rel_anchor_path: Option<&str>,
) -> Result<Vec<CommitEntry>, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "log",
        "-z",
        "--decorate=full",
        "--no-walk",
        "-n",
        "1",
        "--pretty=format:%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%ad",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
    ]);

    if let Some(since) = since_date.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg(format!("--since={since} 00:00:00"));
    }
    if let Some(until) = until_date.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg(format!("--until={until} 23:59:59"));
    }

    cmd.arg(resolved_full_hash);

    if !show_out_of_scope
        && let Some(rel) = rel_anchor_path
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != ".")
    {
        cmd.arg("--");
        cmd.arg(rel);
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git log (hash lookup): {e}"))?;
    if !out.status.success() {
        return Err(format_git_command_error(&out, "git log"));
    }
    Ok(parse_commit_log_output(&out.stdout))
}

/// Windows 準拠のパス検索クエリを正規化・検証します。
///
/// 禁則文字（`<`, `>`, `"`, `|`）、ドライブレター付き絶対パス（`[A-Za-z]:`）、
/// 親ディレクトリ参照（`..`）を含む場合は `None` を返します。
fn normalize_windows_path_query(query: &str) -> Option<String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed.chars().filter(|c| !c.is_control()).collect();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().any(|c| matches!(c, '<' | '>' | '"' | '|')) {
        return None;
    }
    let mut normalized = cleaned.replace('\\', "/");
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    if normalized.split('/').any(|seg| seg == "..") {
        return None;
    }
    while let Some(rest) = normalized
        .strip_prefix("./")
        .or_else(|| normalized.strip_prefix('/'))
    {
        normalized = rest.to_string();
    }
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

/// Windows 準拠のファイルパス検索クエリから Git pathspec（`:(top,icase)...`）を組み立てます。
pub(super) fn build_path_search_pathspec(
    query: &str,
    scope_anchor: Option<&str>,
) -> Option<String> {
    let normalized = normalize_windows_path_query(query)?;
    let has_wildcard = normalized.contains('*') || normalized.contains('?');
    let escaped = normalized.replace('[', r"\[").replace(']', r"\]");
    let pattern = if has_wildcard {
        escaped
    } else {
        format!("*{escaped}*")
    };

    if let Some(raw_anchor) = scope_anchor {
        let anchor_norm = raw_anchor.replace('\\', "/");
        let anchor_trimmed = anchor_norm.trim_end_matches('/');
        if !anchor_trimmed.is_empty() {
            let escaped_anchor = anchor_trimmed
                .replace('[', r"\[")
                .replace(']', r"\]")
                .replace('*', r"\*")
                .replace('?', r"\?");
            let anchor_segs: Vec<&str> = anchor_trimmed.split('/').collect();
            let norm_segs: Vec<&str> = normalized.split('/').collect();
            if norm_segs.len() >= anchor_segs.len()
                && anchor_segs
                    .iter()
                    .zip(norm_segs.iter())
                    .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
            {
                let rest_segs = &norm_segs[anchor_segs.len()..];
                if rest_segs.is_empty() {
                    return Some(format!(":(top,icase){escaped_anchor}/*"));
                }
                let rest = rest_segs.join("/");
                let escaped_rest = rest.replace('[', r"\[").replace(']', r"\]");
                let rest_has_wildcard = rest.contains('*') || rest.contains('?');
                return if rest_has_wildcard {
                    Some(format!(":(top,icase){escaped_anchor}/{escaped_rest}"))
                } else {
                    Some(format!(":(top,icase){escaped_anchor}/{escaped_rest}*"))
                };
            }
            return Some(format!(":(top,icase){escaped_anchor}/{pattern}"));
        }
    }

    Some(format!(":(top,icase){pattern}"))
}

/// `*`（0文字以上）と `?`（任意の1文字）のみをワイルドカードとして照合します。
fn wildcard_match_chars(pattern: &[char], text: &[char]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti: usize = 0;

    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }

    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// ファイル単位スコープ時に対象ファイルパス `path` が Windows 仕様の検索クエリに一致するか判定します。
fn matches_windows_path_query(path: &str, query: &str) -> bool {
    let Some(norm_query) = normalize_windows_path_query(query) else {
        return false;
    };
    let mut norm_path = path.replace('\\', "/");
    while let Some(rest) = norm_path
        .strip_prefix("./")
        .or_else(|| norm_path.strip_prefix('/'))
    {
        norm_path = rest.to_string();
    }
    let query_lower = norm_query.to_lowercase();
    let path_lower = norm_path.to_lowercase();
    if query_lower.contains('*') || query_lower.contains('?') {
        let p_chars: Vec<char> = query_lower.chars().collect();
        let t_chars: Vec<char> = path_lower.chars().collect();
        wildcard_match_chars(&p_chars, &t_chars)
    } else {
        path_lower.contains(&query_lower)
    }
}

/// 指定したリポジトリのコミット履歴を取得します。
#[allow(clippy::too_many_arguments)]
pub fn fetch_commit_logs(
    working_dir: &Path,
    target_ref: &str,
    limit: usize,
    since_date: Option<&str>,
    until_date: Option<&str>,
    search_kind: SearchKind,
    search_query: &str,
    show_out_of_scope: bool,
    rel_anchor_path: Option<&str>,
) -> Result<Vec<CommitEntry>, String> {
    let raw_target = if target_ref.trim().is_empty() {
        "HEAD"
    } else {
        target_ref.trim()
    };
    if let Err(e) = crate::git::validate::validate_revision_arg(raw_target) {
        return Err(e.to_string());
    }
    let target = resolve_branch_full_ref(working_dir, raw_target);
    let upstream = resolve_upstream_branch(working_dir, raw_target);
    let upstream_full = upstream
        .as_deref()
        .map(|u| resolve_branch_full_ref(working_dir, u));

    let trimmed_query = search_query.trim();
    if search_kind == SearchKind::Hash && !trimmed_query.is_empty() {
        let needle = trimmed_query.to_ascii_lowercase();
        if !needle.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Vec::new());
        }
        // 4文字以上の16進数ハッシュは git rev-parse で直接解決を試み、
        // limit（1000件）より古い履歴にあるコミットも取得できるようにする
        if let Some(resolved_hash) = resolve_commit_hash_prefix(working_dir, &needle) {
            let reachable = is_commit_ancestor_of(working_dir, &resolved_hash, &target)
                || upstream_full
                    .as_deref()
                    .filter(|u| *u != target.as_str())
                    .is_some_and(|u| is_commit_ancestor_of(working_dir, &resolved_hash, u));
            if !reachable {
                return Ok(Vec::new());
            }
            return fetch_single_commit_log_with_filters(
                working_dir,
                &resolved_hash,
                since_date,
                until_date,
                show_out_of_scope,
                rel_anchor_path,
            );
        }
    }

    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "log",
        "-z",
        "--decorate=full",
        "-n",
        &limit.to_string(),
        "--pretty=format:%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%ad",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
    ]);

    if let Some(since) = since_date.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg(format!("--since={since} 00:00:00"));
    }
    if let Some(until) = until_date.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg(format!("--until={until} 23:59:59"));
    }

    if !trimmed_query.is_empty() {
        match search_kind {
            SearchKind::Message => {
                cmd.arg("-i");
                cmd.arg("--fixed-strings");
                cmd.arg(format!("--grep={trimmed_query}"));
            }
            SearchKind::Author => {
                cmd.arg("-i");
                cmd.arg("--fixed-strings");
                cmd.arg(format!("--author={trimmed_query}"));
            }
            SearchKind::Hash => {
                // 短すぎる/曖昧なハッシュは取得結果の full_hash に対して前方一致で絞り込む
            }
            SearchKind::Path => {
                // pathspec は対象ブランチ引数の後ろに `-- <pathspec>` として渡す
            }
        }
    }

    cmd.arg(&target);
    // ローカルブランチ表示時は追跡リモートも併せて渡し、Reset 後や未 Pull 時の分岐を可視化する
    if let Some(up_full) = upstream_full
        && up_full != target
    {
        cmd.arg(up_full);
    }

    let valid_rel_anchor = if !show_out_of_scope {
        rel_anchor_path
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != ".")
    } else {
        None
    };

    if search_kind == SearchKind::Path && !trimmed_query.is_empty() {
        if let Some(rel) = valid_rel_anchor {
            if working_dir.join(rel).is_dir() {
                let Some(pathspec) = build_path_search_pathspec(trimmed_query, Some(rel)) else {
                    return Ok(Vec::new());
                };
                cmd.arg("--");
                cmd.arg(pathspec);
            } else {
                if !matches_windows_path_query(rel, trimmed_query) {
                    return Ok(Vec::new());
                }
                cmd.arg("--");
                cmd.arg(rel);
            }
        } else {
            let Some(pathspec) = build_path_search_pathspec(trimmed_query, None) else {
                return Ok(Vec::new());
            };
            cmd.arg("--");
            cmd.arg(pathspec);
        }
    } else if let Some(rel) = valid_rel_anchor {
        cmd.arg("--");
        cmd.arg(rel);
    }

    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git log: {e}"))?;
    if !out.status.success() {
        let stderr = decode_git_output(&out.stderr);
        // Unborn HEAD（初回コミット前）はエラーにせず空リストを返す
        if stderr.contains("does not have any commits yet") {
            return Ok(Vec::new());
        }
        return Err(format_git_command_error(&out, "git log"));
    }

    let mut entries = parse_commit_log_output(&out.stdout);
    if search_kind == SearchKind::Hash && !trimmed_query.is_empty() {
        let needle = trimmed_query.to_ascii_lowercase();
        entries.retain(|e| e.full_hash.to_ascii_lowercase().starts_with(&needle));
    }

    Ok(entries)
}

/// 指定コミットの前後最大 50 件（合計最大 101 件）を取得し、中心コミットのインデックスも返します。
pub fn fetch_surrounding_commits(
    working_dir: &Path,
    target_ref: &str,
    center_full_hash: &str,
) -> Result<(Vec<CommitEntry>, Option<usize>), String> {
    let target = resolve_branch_full_ref(working_dir, target_ref);
    if let Err(e) = crate::git::validate::validate_revision_arg(&target) {
        return Err(e.to_string());
    }
    if let Err(e) = crate::git::validate::validate_revision_arg(center_full_hash) {
        return Err(e.to_string());
    }

    // 新しい側（最大 50 件）。center_full_hash が target_ref の祖先にない等で失敗した場合は空として扱う。
    let range = format!("{center_full_hash}..{target}");
    let mut newer_entries = Vec::new();
    if let Ok(out) = GitRepo::new(working_dir)
        .command(false)
        .args([
            "log",
            "-z",
            "--decorate=full",
            &range,
            "--reverse",
            "-n",
            "50",
            "--pretty=format:%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%ad",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
        ])
        .output()
        && out.status.success()
    {
        newer_entries = parse_commit_log_output(&out.stdout);
        // --reverse で古い→新しい順に返るため、一覧表示順（新しい→古い）に反転する
        newer_entries.reverse();
    }

    // 該当コミット＋古い側（最大 51 件）
    let older_out = GitRepo::new(working_dir)
        .command(false)
        .args([
            "log",
            "-z",
            "--decorate=full",
            center_full_hash,
            "-n",
            "51",
            "--pretty=format:%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%ad",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
        ])
        .output()
        .map_err(|e| format!("Failed to run git log (surrounding): {e}"))?;

    if !older_out.status.success() {
        return Err(format_git_command_error(&older_out, "git log"));
    }

    let older_entries = parse_commit_log_output(&older_out.stdout);
    Ok(combine_surrounding_commits(
        newer_entries,
        older_entries,
        center_full_hash,
    ))
}

pub(super) fn combine_surrounding_commits(
    newer_entries: Vec<CommitEntry>,
    older_entries: Vec<CommitEntry>,
    center_full_hash: &str,
) -> (Vec<CommitEntry>, Option<usize>) {
    let mut combined = Vec::with_capacity(newer_entries.len() + older_entries.len());
    combined.extend(newer_entries);
    combined.extend(older_entries);
    let center_idx = combined
        .iter()
        .position(|e: &CommitEntry| e.full_hash == center_full_hash);
    (combined, center_idx)
}

/// マージコミットで取り込まれた子コミット一覧（詳細ペイン列挙用）を取得します。
pub fn fetch_merged_subcommits(
    working_dir: &Path,
    merge_full_hash: &str,
) -> Result<Vec<MergedSubCommit>, String> {
    // <hash>^1..<hash> により、第1親側になく第2親以降で取り込まれたコミットのみを抽出する
    let range = format!("{merge_full_hash}^1..{merge_full_hash}");
    let out = GitRepo::new(working_dir)
        .command(false)
        .args([
            "log",
            "-z",
            &range,
            "--pretty=format:%H%x1f%ad%x1f%an%x1f%s",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
        ])
        .output()
        .map_err(|e| format!("Failed to run git log (merged subcommits): {e}"))?;

    if !out.status.success() {
        return Err(format_git_command_error(&out, "git log"));
    }

    let mut subs = Vec::new();
    for record in out.stdout.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(record);
        let mut fields = text.split('\x1f');
        let h = match fields.next() {
            Some(s) if !s.trim().is_empty() => s.trim().to_string(),
            _ => continue,
        };
        if h == merge_full_hash {
            continue;
        }
        let date = fields.next().unwrap_or("").to_string();
        let author_name = fields.next().unwrap_or("").to_string();
        let subject = fields.next().unwrap_or("").to_string();
        subs.push(MergedSubCommit {
            short_hash: to_short_hash(&h),
            full_hash: h,
            date,
            author_name,
            subject,
        });
    }

    Ok(subs)
}

/// マージコミットで取り込まれた子コミット一覧（コミット一覧切り替え用）を取得します。
pub fn fetch_merged_commit_entries(
    working_dir: &Path,
    merge_full_hash: &str,
) -> Result<Vec<CommitEntry>, String> {
    // <hash>^1..<hash> により、マージで取り込まれたコミット群のみを抽出する
    let range = format!("{merge_full_hash}^1..{merge_full_hash}");
    let out = GitRepo::new(working_dir)
        .command(false)
        .args([
            "log",
            "-z",
            "--decorate=full",
            &range,
            "--pretty=format:%H%x1f%P%x1f%D%x1f%s%x1f%b%x1f%an%x1f%ae%x1f%ad",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
        ])
        .output()
        .map_err(|e| format!("Failed to run git log (merged entries): {e}"))?;

    if !out.status.success() {
        return Err(format_git_command_error(&out, "git log"));
    }

    let entries = parse_commit_log_output(&out.stdout);
    Ok(entries)
}

/// 単一または複数コミット選択時の変更ファイル一覧（ステータス・行数増減・バイナリ・サブモジュール判定）を取得します。
///
/// `selected_oldest_to_newest` は古い順に並べたフルハッシュのスライスを渡してください。
/// 複数選択時かつ `include_oldest_parent == false` の場合は純粋な 2 点間（`oldest → newest`）を比較し、
/// 単一選択時または `include_oldest_parent == true` の場合は `oldest^1 → newest`（親がない場合は `EMPTY_TREE_HASH`）を比較します。
pub fn fetch_commit_file_changes(
    working_dir: &Path,
    selected_oldest_to_newest: &[String],
    include_oldest_parent: bool,
) -> Result<Vec<LogFileChange>, String> {
    if selected_oldest_to_newest.is_empty() {
        return Ok(Vec::new());
    }

    let mut name_status_cmd = GitRepo::new(working_dir).command(false);
    let mut numstat_cmd = GitRepo::new(working_dir).command(false);
    let mut raw_cmd = GitRepo::new(working_dir).command(false);

    let oldest = &selected_oldest_to_newest[0];
    let newest = &selected_oldest_to_newest[selected_oldest_to_newest.len() - 1];

    let base = if selected_oldest_to_newest.len() == 1 || include_oldest_parent {
        // oldest に第1親があるか確認し、初回コミット（親なし）の場合は EMPTY_TREE_HASH へフォールバックする
        let has_parent = GitRepo::new(working_dir)
            .command(false)
            .args(["rev-parse", "--verify", &format!("{oldest}^1")])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if has_parent {
            format!("{oldest}^1")
        } else {
            EMPTY_TREE_HASH.to_string()
        }
    } else {
        oldest.clone()
    };

    name_status_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--name-status",
        "-z",
        &base,
        newest,
    ]);
    numstat_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--numstat",
        "-z",
        &base,
        newest,
    ]);
    raw_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--raw",
        "-z",
        &base,
        newest,
    ]);

    let (ns_res, num_res, raw_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| name_status_cmd.output());
        let h_num = s.spawn(|| numstat_cmd.output());
        let h_raw = s.spawn(|| raw_cmd.output());
        (h_ns.join(), h_num.join(), h_raw.join())
    });

    let ns_out = ns_res
        .map_err(|_| "Worker thread panicked for git diff-tree --name-status".to_string())?
        .map_err(|e| format!("Failed to run git diff-tree --name-status: {e}"))?;
    if !ns_out.status.success() {
        return Err(format_git_command_error(
            &ns_out,
            "git diff-tree --name-status",
        ));
    }

    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git diff-tree --numstat".to_string())?
        .map_err(|e| format!("Failed to run git diff-tree --numstat: {e}"))?;
    if !num_out.status.success() {
        return Err(format_git_command_error(
            &num_out,
            "git diff-tree --numstat",
        ));
    }

    let submodule_paths = raw_res
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| parse_submodule_paths_from_raw_z(&o.stdout))
        .unwrap_or_default();

    let mut files = parse_diff_tree_outputs(&ns_out.stdout, &num_out.stdout, &submodule_paths);
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// 複数コミットの変更ファイル一覧を `git diff-tree --stdin`（`--name-status` / `--numstat` の 2 プロセス）で一括取得します。
pub fn fetch_commit_file_changes_batch(
    working_dir: &Path,
    full_hashes: &[String],
) -> Result<HashMap<String, Vec<LogFileChange>>, String> {
    use std::io::Write;

    if full_hashes.is_empty() {
        return Ok(HashMap::new());
    }

    let stdin_payload = format!("{}\n", full_hashes.join("\n"));

    let run_batch = |mode_flag: &str, label: &str| -> Result<Vec<u8>, String> {
        let mut child = GitRepo::new(working_dir)
            .command(false)
            .args([
                "diff-tree",
                "--stdin",
                "-r",
                "--root",
                "-m",
                "--first-parent",
                "-z",
                "--format=tformat:%x1e%H%x1e",
                mode_flag,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn {label}: {e}"))?;

        let stdin = child.stdin.take();
        let payload = stdin_payload.as_bytes();
        let (write_res, output_res) = std::thread::scope(|s| {
            let writer = s.spawn(move || {
                if let Some(mut stdin) = stdin {
                    stdin.write_all(payload)
                } else {
                    Ok(())
                }
            });
            let output_res = child.wait_with_output();
            (writer.join(), output_res)
        });

        let output = output_res.map_err(|e| format!("Failed to wait for {label}: {e}"))?;
        if !output.status.success() {
            return Err(format_git_command_error(&output, label));
        }
        write_res
            .map_err(|_| format!("Stdin writer thread panicked for {label}"))?
            .map_err(|e| format!("Failed to write stdin for {label}: {e}"))?;
        Ok(output.stdout)
    };

    let (ns_res, num_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| run_batch("--name-status", "git diff-tree --stdin --name-status"));
        let h_num = s.spawn(|| run_batch("--numstat", "git diff-tree --stdin --numstat"));
        (h_ns.join(), h_num.join())
    });

    let ns_out = ns_res.map_err(|_| {
        "Worker thread panicked for git diff-tree --stdin --name-status".to_string()
    })??;
    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git diff-tree --stdin --numstat".to_string())??;

    fn trim_payload(mut bytes: &[u8]) -> &[u8] {
        while let Some(&first) = bytes.first() {
            if first == 0 || first == b'\n' {
                bytes = &bytes[1..];
            } else {
                break;
            }
        }
        while let Some(&last) = bytes.last() {
            if last == 0 || last == b'\n' {
                bytes = &bytes[..bytes.len() - 1];
            } else {
                break;
            }
        }
        bytes
    }

    fn split_sections(raw: &[u8]) -> HashMap<String, &[u8]> {
        let mut map = HashMap::new();
        let mut iter = raw.split(|&b| b == 0x1e);
        // 先頭の \x1e より前（通常は空）をスキップ
        let _ = iter.next();
        while let (Some(hash_bytes), Some(payload)) = (iter.next(), iter.next()) {
            let hash = String::from_utf8_lossy(hash_bytes).trim().to_string();
            if !hash.is_empty() {
                map.insert(hash, trim_payload(payload));
            }
        }
        map
    }

    let ns_map = split_sections(&ns_out);
    let num_map = split_sections(&num_out);
    let empty_subs = HashSet::new();

    let mut result = HashMap::with_capacity(full_hashes.len());
    for hash in full_hashes {
        let ns_slice = ns_map.get(hash).copied().unwrap_or(&[]);
        let num_slice = num_map.get(hash).copied().unwrap_or(&[]);
        let mut files = if ns_slice.is_empty() && num_slice.is_empty() {
            Vec::new()
        } else {
            parse_diff_tree_outputs(ns_slice, num_slice, &empty_subs)
        };
        sort_file_changes_by_path(&mut files);
        result.insert(hash.clone(), files);
    }

    Ok(result)
}

/// マージコミット作成時の手動修正・コンフリクト解消ファイルのみを `git show --remerge-diff` で取得します。
pub fn fetch_merge_resolution_file_changes(
    working_dir: &Path,
    merge_full_hash: &str,
) -> Result<Vec<LogFileChange>, String> {
    let (ns_res, num_res, raw_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--name-status",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        let h_num = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--numstat",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        let h_raw = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--raw",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        (h_ns.join(), h_num.join(), h_raw.join())
    });

    let ns_out = ns_res
        .map_err(|_| {
            "Worker thread panicked for git show --remerge-diff --name-status".to_string()
        })?
        .map_err(|e| format!("Failed to run git show --remerge-diff --name-status: {e}"))?;
    if !ns_out.status.success() {
        return Err(format_git_command_error(
            &ns_out,
            "git show --remerge-diff --name-status",
        ));
    }

    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git show --remerge-diff --numstat".to_string())?
        .map_err(|e| format!("Failed to run git show --remerge-diff --numstat: {e}"))?;
    if !num_out.status.success() {
        return Err(format_git_command_error(
            &num_out,
            "git show --remerge-diff --numstat",
        ));
    }

    let submodule_paths = raw_res
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| parse_submodule_paths_from_raw_z(&o.stdout))
        .unwrap_or_default();

    let mut files = parse_diff_tree_outputs(&ns_out.stdout, &num_out.stdout, &submodule_paths);
    files = normalize_remerge_file_changes(files);
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// `--remerge-diff` 出力における衝突サフィックス（例: `path~90aeae2 (msg)` / `path~HEAD`）を除去し、
/// 同一パスへ解決されたエントリを 1 行に統合します。
pub(super) fn normalize_remerge_file_changes(changes: Vec<LogFileChange>) -> Vec<LogFileChange> {
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, LogFileChange> = HashMap::new();

    for mut item in changes {
        let norm_path = strip_remerge_conflict_suffix(&item.path).to_string();
        let norm_old = item
            .old_path
            .as_deref()
            .map(|p| strip_remerge_conflict_suffix(p).to_string());

        item.path = norm_path.clone();
        if let Some(ref old) = norm_old {
            if old == &item.path {
                // 仮想衝突パスからの R/C は実質同一パスの変更（または解決）として扱う
                item.old_path = None;
                if item.status == "R" || item.status == "C" {
                    item.status = "M".to_string();
                }
            } else {
                item.old_path = Some(old.clone());
            }
        }

        if let Some(existing) = merged.get_mut(&norm_path) {
            existing.status = merge_remerge_statuses(&existing.status, &item.status);
            if existing.old_path.is_none() {
                existing.old_path = item.old_path;
            }
            existing.added = match (existing.added, item.added) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            existing.deleted = match (existing.deleted, item.deleted) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            existing.is_binary |= item.is_binary;
            existing.is_submodule |= item.is_submodule;
        } else {
            order.push(norm_path.clone());
            merged.insert(norm_path, item);
        }
    }

    order
        .into_iter()
        .filter_map(|k| merged.remove(&k))
        .collect()
}

/// `--remerge-diff` の仮想ツリーで付与される衝突サフィックスを除去します。
///
/// 対象パターン:
/// - `<path>~<hex7+> (<subject>)` （`git show --remerge-diff` の標準形式）
/// - `<path>~<hex7+>`
/// - `<path>~HEAD` / `<path>~MERGE_HEAD`
///
/// 通常のファイル名に含まれる `~`（例: `foo~1.txt`, `file.txt~`）は誤爆しないようそのまま返します。
fn strip_remerge_conflict_suffix(path: &str) -> &str {
    let file_part_start = path.rfind('/').map(|idx| idx + 1).unwrap_or(0);
    let file_part = &path[file_part_start..];
    let Some(tilde_rel) = file_part.rfind('~') else {
        return path;
    };
    let suffix = &file_part[tilde_rel + 1..];
    if is_remerge_conflict_suffix(suffix) {
        &path[..file_part_start + tilde_rel]
    } else {
        path
    }
}

fn is_remerge_conflict_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    if suffix == "HEAD" || suffix == "MERGE_HEAD" {
        return true;
    }
    // `<hex7+> (<subject>)`
    if let Some((oid_part, rest)) = suffix.split_once(" (")
        && rest.ends_with(')')
        && is_short_or_full_hex_oid(oid_part)
    {
        return true;
    }
    // `<hex7+>`
    is_short_or_full_hex_oid(suffix)
}

fn is_short_or_full_hex_oid(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn merge_remerge_statuses(a: &str, b: &str) -> String {
    if a == b {
        return a.to_string();
    }
    // D と A/M/R/C/T が混在する場合は最終的にファイルが存在するため M へ統合
    match (a, b) {
        ("D", "A") | ("A", "D") | ("D", "M") | ("M", "D") => "M".to_string(),
        ("D", other) | (other, "D") => other.to_string(),
        ("M", _) | (_, "M") => "M".to_string(),
        _ => a.to_string(),
    }
}

/// 変更ファイル一覧をパス名の昇順（大文字・小文字を区別しない比較を優先）でソートします。
fn sort_file_changes_by_path(items: &mut [LogFileChange]) {
    items.sort_by(|a, b| {
        a.path
            .to_ascii_lowercase()
            .cmp(&b.path.to_ascii_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
}

/// `git diff-tree --raw -z` 出力からモード `160000`（gitlink / サブモジュール）のパス集合を抽出します。
pub fn parse_submodule_paths_from_raw_z(raw: &[u8]) -> HashSet<String> {
    let mut set = HashSet::new();
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|t| !t.is_empty()).collect();
    let mut i = 0;
    while i < tokens.len() {
        let meta = String::from_utf8_lossy(tokens[i]);
        // 例: ":160000 160000 <old> <new> M"
        // オブジェクトハッシュ内の偶然の "160000" 一致を避けるため、先頭2つのモードフィールドのみを確認する
        let mut meta_parts = meta.split_whitespace();
        let old_mode = meta_parts.next().unwrap_or("").trim_start_matches(':');
        let new_mode = meta_parts.next().unwrap_or("");
        let status_char = meta
            .split_whitespace()
            .last()
            .and_then(|s| s.chars().next())
            .unwrap_or(' ');
        let is_gitlink = new_mode == "160000" || (status_char == 'D' && old_mode == "160000");
        if status_char == 'R' || status_char == 'C' {
            // リネーム・コピー時は old_path, new_path の 2 トークンを消費する
            if i + 2 < tokens.len() {
                if is_gitlink {
                    set.insert(String::from_utf8_lossy(tokens[i + 2]).to_string());
                }
                i += 3;
                continue;
            }
        } else if i + 1 < tokens.len() {
            if is_gitlink {
                set.insert(String::from_utf8_lossy(tokens[i + 1]).to_string());
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    set
}

/// `--name-status -z` と `--numstat -z` の出力を結合して `LogFileChange` のリストを構築します。
pub fn parse_diff_tree_outputs(
    name_status_raw: &[u8],
    numstat_raw: &[u8],
    submodule_paths: &HashSet<String>,
) -> Vec<LogFileChange> {
    let stats_map = parse_numstat_z(numstat_raw);
    let tokens: Vec<&[u8]> = name_status_raw
        .split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .collect();

    let mut changes = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let status_tok = String::from_utf8_lossy(tokens[i]).to_string();
        let status_head = status_tok.chars().next().unwrap_or('M');

        if status_head == 'R' || status_head == 'C' {
            // `-z` 指定時、R/C エントリは `old_path` と `new_path` の 2 トークンが続くため両方消費する
            if i + 2 < tokens.len() {
                let old_path = String::from_utf8_lossy(tokens[i + 1]).to_string();
                let new_path = String::from_utf8_lossy(tokens[i + 2]).to_string();
                let (added, deleted, is_binary) = stats_map
                    .get(&new_path)
                    .copied()
                    .unwrap_or((None, None, false));
                let is_submodule = submodule_paths.contains(&new_path);
                changes.push(LogFileChange {
                    status: status_head.to_string(),
                    path: new_path,
                    old_path: Some(old_path),
                    added,
                    deleted,
                    is_binary,
                    is_submodule,
                });
                i += 3;
                continue;
            }
        } else if i + 1 < tokens.len() {
            let path = String::from_utf8_lossy(tokens[i + 1]).to_string();
            let (added, deleted, is_binary) =
                stats_map.get(&path).copied().unwrap_or((None, None, false));
            let is_submodule = submodule_paths.contains(&path);
            changes.push(LogFileChange {
                status: status_head.to_string(),
                path,
                old_path: None,
                added,
                deleted,
                is_binary,
                is_submodule,
            });
            i += 2;
            continue;
        }
        i += 1;
    }

    changes
}

/// `--numstat -z` 出力をパースし、`path -> (added, deleted, is_binary)` のマップを返します。
fn parse_numstat_z(numstat_raw: &[u8]) -> HashMap<String, (Option<usize>, Option<usize>, bool)> {
    let mut map = HashMap::new();
    let tokens: Vec<&[u8]> = numstat_raw
        .split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .collect();

    let mut i = 0;
    while i < tokens.len() {
        let line = String::from_utf8_lossy(tokens[i]);
        let mut parts = line.split('\t');
        let added_str = parts.next().unwrap_or("");
        let deleted_str = parts.next().unwrap_or("");
        let rest_path = parts.next().unwrap_or("");

        let is_binary = added_str == "-" || deleted_str == "-";
        let added = if is_binary {
            None
        } else {
            added_str.parse::<usize>().ok()
        };
        let deleted = if is_binary {
            None
        } else {
            deleted_str.parse::<usize>().ok()
        };

        if rest_path.is_empty() {
            // `-z` のリネーム/コピー時は `<added>\t<deleted>\t\0<old_path>\0<new_path>\0` となるため 2 トークン消費する
            if i + 2 < tokens.len() {
                let new_path = String::from_utf8_lossy(tokens[i + 2]).to_string();
                merge_numstat_entry(&mut map, new_path, added, deleted, is_binary);
                i += 3;
                continue;
            }
        } else {
            merge_numstat_entry(&mut map, rest_path.to_string(), added, deleted, is_binary);
        }
        i += 1;
    }

    map
}

fn merge_numstat_entry(
    map: &mut HashMap<String, (Option<usize>, Option<usize>, bool)>,
    path: String,
    added: Option<usize>,
    deleted: Option<usize>,
    is_binary: bool,
) {
    map.entry(path)
        .and_modify(|e| {
            e.0 = match (e.0, added) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            e.1 = match (e.1, deleted) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            e.2 |= is_binary;
        })
        .or_insert((added, deleted, is_binary));
}
