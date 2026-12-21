//! Logs 画面用データモデル・Git 取得ロジック・各種パーサーモジュール。
//!
//! コミット履歴（`git log -z`）、前後コミット（`fetch_surrounding_commits`）、
//! マージ内子コミット、変更ファイル差分（`git diff-tree -z`）の取得とパースを担当します。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;

use crate::git_runner::{
    decode_git_output, format_git_command_error, new_git_command, resolve_git_dir,
    sanitize_display_text,
};
use crate::views::changes_data::SpecialStatus;
use crate::views::diff_view::EMPTY_TREE_HASH;

/// コミット検索の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    /// コミットメッセージ（`--grep`）。
    Message,
    /// 作成者（`--author`）。
    Author,
    /// コミットハッシュ（前方一致）。
    Hash,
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
    #[allow(dead_code)]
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
    let mut snap = LogsHeaderSnapshot::default();

    // 特殊状態の検知（MERGE_HEAD 等）
    if let Some(git_dir) = resolve_git_dir(working_dir) {
        if git_dir.join("MERGE_HEAD").exists() {
            snap.special_status = Some(SpecialStatus::Merging);
        } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
            snap.special_status = Some(SpecialStatus::CherryPicking);
        } else if git_dir.join("REVERT_HEAD").exists() {
            snap.special_status = Some(SpecialStatus::Reverting);
        } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
            snap.special_status = Some(SpecialStatus::Rebasing);
        }
    }

    // 現在のブランチ名 / Detached HEAD 状態
    let branch_out = new_git_command(working_dir, false)
        .args(["symbolic-ref", "--short", "HEAD"])
        .output();
    if let Ok(out) = branch_out {
        if out.status.success() {
            snap.current_branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
            snap.is_detached = false;
        } else {
            snap.is_detached = true;
            if let Ok(rev_out) = new_git_command(working_dir, false)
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
        if let Ok(up_out) = new_git_command(working_dir, false)
            .args(["rev-parse", "--symbolic-full-name", "@{upstream}"])
            .output()
            && up_out.status.success() {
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
        if let Ok(ab_out) = new_git_command(working_dir, false)
            .args(["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])
            .output()
            && ab_out.status.success() {
                let text = String::from_utf8_lossy(&ab_out.stdout);
                let mut parts = text.split_whitespace();
                if let (Some(b), Some(a)) = (parts.next(), parts.next()) {
                    snap.behind = b.parse::<usize>().unwrap_or(0);
                    snap.ahead = a.parse::<usize>().unwrap_or(0);
                }
            }
    }

    // 選択可能なブランチ一覧（ローカル + リモート、シンボリックRef除外）
    if let Ok(refs_out) = new_git_command(working_dir, false)
        .args([
            "for-each-ref",
            "--format=%(refname)%09%(symref)",
            "refs/heads",
            "refs/remotes",
        ])
        .output()
        && refs_out.status.success() {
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
    if new_git_command(working_dir, false)
        .args(["rev-parse", "--verify", "--quiet", &head_ref])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return head_ref;
    }
    let remote_ref = format!("refs/remotes/{target}");
    if new_git_command(working_dir, false)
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
    if crate::git_runner::validate_revision_arg(&r).is_err() {
        return None;
    }
    new_git_command(working_dir, false)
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
    new_git_command(working_dir, false)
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
    new_git_command(working_dir, false)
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
        new_git_command(working_dir, false)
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
    if crate::git_runner::validate_revision_arg(&target).is_err() {
        return HashSet::new();
    }
    let mut cmd = new_git_command(working_dir, false);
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
    new_git_command(working_dir, false)
        .args(["rev-parse", "--verify", "--quiet", &spec])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|h| !h.is_empty() && h.to_ascii_lowercase().starts_with(needle_lower))
}

/// `commit_hash` が `branch_ref` の履歴（祖先）に含まれているかを判定します。
fn is_commit_ancestor_of(working_dir: &Path, commit_hash: &str, branch_ref: &str) -> bool {
    new_git_command(working_dir, false)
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
    let mut cmd = new_git_command(working_dir, false);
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
        && let Some(rel) = rel_anchor_path.map(str::trim).filter(|s| !s.is_empty() && *s != ".")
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
    if let Err(e) = crate::git_runner::validate_revision_arg(raw_target) {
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

    let mut cmd = new_git_command(working_dir, false);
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
                cmd.arg(format!("--grep={trimmed_query}"));
            }
            SearchKind::Author => {
                cmd.arg("-i");
                cmd.arg(format!("--author={trimmed_query}"));
            }
            SearchKind::Hash => {
                // 短すぎる/曖昧なハッシュは取得結果の full_hash に対して前方一致で絞り込む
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

    if !show_out_of_scope
        && let Some(rel) = rel_anchor_path.map(str::trim).filter(|s| !s.is_empty() && *s != ".") {
            cmd.arg("--");
            cmd.arg(rel);
        }

    let out = cmd.output().map_err(|e| format!("Failed to run git log: {e}"))?;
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
    if let Err(e) = crate::git_runner::validate_revision_arg(&target) {
        return Err(e.to_string());
    }
    if let Err(e) = crate::git_runner::validate_revision_arg(center_full_hash) {
        return Err(e.to_string());
    }

    // 新しい側（最大 50 件）。center_full_hash が target_ref の祖先にない等で失敗した場合は空として扱う。
    let range = format!("{center_full_hash}..{target}");
    let mut newer_entries = Vec::new();
    if let Ok(out) = new_git_command(working_dir, false)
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
        && out.status.success() {
            newer_entries = parse_commit_log_output(&out.stdout);
            // --reverse で古い→新しい順に返るため、一覧表示順（新しい→古い）に反転する
            newer_entries.reverse();
        }

    // 該当コミット＋古い側（最大 51 件）
    let older_out = new_git_command(working_dir, false)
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

fn combine_surrounding_commits(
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
    let out = new_git_command(working_dir, false)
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
    let out = new_git_command(working_dir, false)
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

    let mut name_status_cmd = new_git_command(working_dir, false);
    let mut numstat_cmd = new_git_command(working_dir, false);
    let mut raw_cmd = new_git_command(working_dir, false);

    let oldest = &selected_oldest_to_newest[0];
    let newest = &selected_oldest_to_newest[selected_oldest_to_newest.len() - 1];

    let base = if selected_oldest_to_newest.len() == 1 || include_oldest_parent {
        // oldest に第1親があるか確認し、初回コミット（親なし）の場合は EMPTY_TREE_HASH へフォールバックする
        let has_parent = new_git_command(working_dir, false)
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
        return Err(format_git_command_error(&ns_out, "git diff-tree --name-status"));
    }

    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git diff-tree --numstat".to_string())?
        .map_err(|e| format!("Failed to run git diff-tree --numstat: {e}"))?;
    if !num_out.status.success() {
        return Err(format_git_command_error(&num_out, "git diff-tree --numstat"));
    }

    let submodule_paths = raw_res
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| parse_submodule_paths_from_raw_z(&o.stdout))
        .unwrap_or_default();

    let mut files = parse_diff_tree_outputs(
        &ns_out.stdout,
        &num_out.stdout,
        &submodule_paths,
    );
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// マージコミット作成時の手動修正・コンフリクト解消ファイルのみを `git show --remerge-diff` で取得します。
pub fn fetch_merge_resolution_file_changes(
    working_dir: &Path,
    merge_full_hash: &str,
) -> Result<Vec<LogFileChange>, String> {
    let (ns_res, num_res, raw_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| {
            new_git_command(working_dir, false)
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
            new_git_command(working_dir, false)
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
            new_git_command(working_dir, false)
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
        .map_err(|_| "Worker thread panicked for git show --remerge-diff --name-status".to_string())?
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

    let mut files = parse_diff_tree_outputs(
        &ns_out.stdout,
        &num_out.stdout,
        &submodule_paths,
    );
    files = normalize_remerge_file_changes(files);
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// `--remerge-diff` 出力における衝突サフィックス（例: `path~90aeae2 (msg)` / `path~HEAD`）を除去し、
/// 同一パスへ解決されたエントリを 1 行に統合します。
fn normalize_remerge_file_changes(changes: Vec<LogFileChange>) -> Vec<LogFileChange> {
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
                let (added, deleted, is_binary) =
                    stats_map.get(&new_path).copied().unwrap_or((None, None, false));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ref_badges() {
        let badges = parse_ref_badges(
            "HEAD -> refs/heads/v1, tag: refs/tags/v1, refs/heads/feature/foo, refs/remotes/origin/main, refs/remotes/origin/HEAD",
        );
        assert_eq!(
            badges,
            vec![
                RefBadge::Tag("v1".to_string()),
                RefBadge::Remote("origin/main".to_string()),
            ]
        );
        // 未修飾トークンやタグプレフィックスなしのローカルブランチも無視されること
        let badges2 = parse_ref_badges(
            "HEAD, HEAD -> refs/heads/main, refs/remotes/origin/HEAD, tag: refs/tags/v1.0.0, tag: v1.0.1, dev, feature/bar, origin/main",
        );
        assert_eq!(
            badges2,
            vec![
                RefBadge::Tag("v1.0.0".to_string()),
                RefBadge::Tag("v1.0.1".to_string()),
            ]
        );
    }

    #[test]
    fn test_parse_commit_log_output_multiline_and_merge() {
        let rec1 = b"1111111111111111111111111111111111111111\x1f0000000000000000000000000000000000000000 2222222222222222222222222222222222222222\x1fHEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v2.0\x1fMerge branch 'feat'\x1fline1\nline2\n\x1fAlice\x1falice@example.com\x1f2026/11/29 12:00:00\0";
        let entries = parse_commit_log_output(rec1);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.full_hash, "1111111111111111111111111111111111111111");
        assert_eq!(e.short_hash, "1111111");
        assert!(e.is_merge());
        assert_eq!(e.parents.len(), 2);
        assert_eq!(e.body, "line1\nline2");
        assert_eq!(
            e.refs,
            vec![
                RefBadge::Remote("origin/main".to_string()),
                RefBadge::Tag("v2.0".to_string()),
            ]
        );
    }

    #[test]
    fn test_fetch_merge_resolution_file_changes_uses_remerge_diff() {
        let base = std::env::temp_dir().join(format!(
            "crustgit_test_remerge_list_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let git = |args: &[&str]| {
            let out = new_git_command(&base, false)
                .args(args)
                .stdin(Stdio::null())
                .output()
                .expect("git command should run");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).to_string()
        };

        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(base.join("auto.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n").unwrap();
        std::fs::write(base.join("conflict.txt"), "a\nb\nc\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-m", "base"]);

        git(&["checkout", "-b", "side"]);
        std::fs::write(base.join("auto.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10-side\n").unwrap();
        std::fs::write(base.join("conflict.txt"), "a\nb-side\nc\n").unwrap();
        git(&["commit", "-am", "side"]);

        git(&["checkout", "main"]);
        std::fs::write(base.join("auto.txt"), "1-main\n2\n3\n4\n5\n6\n7\n8\n9\n10\n").unwrap();
        std::fs::write(base.join("conflict.txt"), "a\nb-main\nc\n").unwrap();
        git(&["commit", "-am", "main"]);

        let _ = new_git_command(&base, false)
            .args(["merge", "side"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        std::fs::write(base.join("conflict.txt"), "a\nb-resolved\nc\n").unwrap();
        git(&["add", "conflict.txt"]);
        git(&["commit", "--no-edit"]);

        let merge_hash = git(&["rev-parse", "HEAD"]).trim().to_string();
        let changes = fetch_merge_resolution_file_changes(&base, &merge_hash)
            .expect("fetch_merge_resolution_file_changes should succeed");

        // 自動マージのみの auto.txt は除外され、手動解決した conflict.txt のみが取得されること
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "conflict.txt");
        assert_eq!(changes[0].status, "M");
        assert_eq!(changes[0].added, Some(1));
        assert_eq!(changes[0].deleted, Some(5));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_parse_diff_tree_outputs_rename_and_binary() {
        let ns = b"R100\0old/file.rs\0new/file.rs\0M\0assets/logo.png\0";
        let num = b"10\t2\t\0old/file.rs\0new/file.rs\0-\t-\tassets/logo.png\0";
        let subs = HashSet::new();

        let changes = parse_diff_tree_outputs(ns, num, &subs);
        assert_eq!(changes.len(), 2);

        assert_eq!(changes[0].status, "R");
        assert_eq!(changes[0].old_path.as_deref(), Some("old/file.rs"));
        assert_eq!(changes[0].path, "new/file.rs");
        assert_eq!(changes[0].added, Some(10));
        assert_eq!(changes[0].deleted, Some(2));
        assert!(!changes[0].is_binary);

        assert_eq!(changes[1].status, "M");
        assert_eq!(changes[1].path, "assets/logo.png");
        assert_eq!(changes[1].added, None);
        assert_eq!(changes[1].deleted, None);
        assert!(changes[1].is_binary);
    }

    #[test]
    fn test_normalize_remerge_file_changes_strips_conflict_suffixes_and_merges() {
        let input = vec![
            LogFileChange {
                status: "R".to_string(),
                path: "libs/sub".to_string(),
                old_path: Some("libs/sub~90aeae2 (m)".to_string()),
                added: Some(0),
                deleted: Some(0),
                is_binary: false,
                is_submodule: true,
            },
            LogFileChange {
                status: "D".to_string(),
                path: "libs/sub~1111111 (feat)".to_string(),
                old_path: None,
                added: Some(0),
                deleted: Some(1),
                is_binary: false,
                is_submodule: true,
            },
            LogFileChange {
                status: "D".to_string(),
                path: "docs/conflict.txt~HEAD".to_string(),
                old_path: None,
                added: Some(0),
                deleted: Some(2),
                is_binary: false,
                is_submodule: false,
            },
            LogFileChange {
                status: "A".to_string(),
                path: "docs/conflict.txt".to_string(),
                old_path: None,
                added: Some(3),
                deleted: Some(0),
                is_binary: false,
                is_submodule: false,
            },
            LogFileChange {
                status: "M".to_string(),
                path: "docs/notes~1.txt".to_string(),
                old_path: None,
                added: Some(1),
                deleted: Some(0),
                is_binary: false,
                is_submodule: false,
            },
            LogFileChange {
                status: "M".to_string(),
                path: "backup.txt~".to_string(),
                old_path: None,
                added: Some(1),
                deleted: Some(1),
                is_binary: false,
                is_submodule: false,
            },
        ];

        let out = normalize_remerge_file_changes(input);
        assert_eq!(out.len(), 4);

        assert_eq!(out[0].path, "libs/sub");
        assert_eq!(out[0].status, "M");
        assert_eq!(out[0].old_path, None);
        assert!(out[0].is_submodule);
        assert_eq!(out[0].added, Some(0));
        assert_eq!(out[0].deleted, Some(1));

        assert_eq!(out[1].path, "docs/conflict.txt");
        assert_eq!(out[1].status, "M");
        assert_eq!(out[1].added, Some(3));
        assert_eq!(out[1].deleted, Some(2));

        assert_eq!(out[2].path, "docs/notes~1.txt");
        assert_eq!(out[3].path, "backup.txt~");
    }

    #[test]
    fn test_parse_submodule_paths_from_raw_z_ignores_hash_collision() {
        let raw = b":100644 100644 abc160000def def160000abc M\0src/main.rs\0:160000 160000 1111111 2222222 M\0libs/sub\0";
        let subs = parse_submodule_paths_from_raw_z(raw);
        assert!(!subs.contains("src/main.rs"));
        assert!(subs.contains("libs/sub"));
    }

    fn make_dummy_commit(full_hash: &str) -> CommitEntry {
        CommitEntry {
            full_hash: full_hash.to_string(),
            short_hash: to_short_hash(full_hash),
            parents: Vec::new(),
            refs: Vec::new(),
            subject: String::new(),
            body: String::new(),
            author_name: String::new(),
            author_email: String::new(),
            date: String::new(),
        }
    }

    #[test]
    fn test_combine_surrounding_commits_returns_center_idx() {
        let newer = vec![
            make_dummy_commit("aaaaaaa111111111111111111111111111111111"),
            make_dummy_commit("bbbbbbb222222222222222222222222222222222"),
        ];
        let center_hash = "ccccccc333333333333333333333333333333333";
        let older = vec![
            make_dummy_commit(center_hash),
            make_dummy_commit("ddddddd444444444444444444444444444444444"),
        ];

        let (combined, center_idx) = combine_surrounding_commits(newer, older, center_hash);
        assert_eq!(combined.len(), 4);
        assert_eq!(center_idx, Some(2));
        assert_eq!(combined[2].full_hash, center_hash);
    }

    #[test]
    fn test_combine_surrounding_commits_missing_center_returns_none() {
        let newer = vec![make_dummy_commit("aaaaaaa111111111111111111111111111111111")];
        let older = vec![make_dummy_commit("ddddddd444444444444444444444444444444444")];

        let (combined, center_idx) = combine_surrounding_commits(
            newer,
            older,
            "ccccccc333333333333333333333333333333333",
        );
        assert_eq!(combined.len(), 2);
        assert_eq!(center_idx, None);
    }

    #[test]
    fn test_log_file_change_is_deleted() {
        let make = |status: &str| LogFileChange {
            status: status.to_string(),
            path: "a.txt".to_string(),
            old_path: None,
            added: None,
            deleted: None,
            is_binary: false,
            is_submodule: false,
        };
        assert!(make("D").is_deleted());
        assert!(make("DD").is_deleted());
        assert!(!make("M").is_deleted());
        assert!(!make("MD").is_deleted());
        assert!(!make("").is_deleted());
    }

    #[test]
    fn test_fetch_commit_file_changes_merge_commit() {
        let unique = format!(
            "crustgit_test_merge_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("base.txt"), "base\n").unwrap();
        run_git(&["add", "base.txt"]);
        run_git(&["commit", "-m", "initial"]);

        run_git(&["checkout", "-b", "feat"]);
        std::fs::write(repo_dir.join("feat_a.txt"), "a1\na2\n").unwrap();
        std::fs::write(repo_dir.join("feat_b.txt"), "b1\n").unwrap();
        run_git(&["add", "feat_a.txt", "feat_b.txt"]);
        run_git(&["commit", "-m", "feat commit"]);

        run_git(&["checkout", "main"]);
        run_git(&["merge", "--no-ff", "feat", "-m", "Merge feat"]);
        let merge_hash = run_git(&["rev-parse", "HEAD"]);

        let changes = fetch_commit_file_changes(&repo_dir, &[merge_hash], false).unwrap();
        let _ = std::fs::remove_dir_all(&repo_dir);

        assert_eq!(changes.len(), 2);
        let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        assert!(paths.contains(&"feat_a.txt"));
        assert!(paths.contains(&"feat_b.txt"));
        assert_eq!(changes[0].status, "A");
    }

    #[test]
    fn test_fetch_commit_file_changes_conflict_resolved_merge_no_duplicates() {
        let unique = format!(
            "crustgit_test_merge_conflict_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("shared.txt"), "base\n").unwrap();
        run_git(&["add", "shared.txt"]);
        run_git(&["commit", "-m", "initial"]);

        run_git(&["checkout", "-b", "feat"]);
        std::fs::write(repo_dir.join("shared.txt"), "feat\n").unwrap();
        run_git(&["add", "shared.txt"]);
        run_git(&["commit", "-m", "feat edit"]);

        run_git(&["checkout", "main"]);
        std::fs::write(repo_dir.join("shared.txt"), "main\n").unwrap();
        run_git(&["add", "shared.txt"]);
        run_git(&["commit", "-m", "main edit"]);

        // コンフリクトを発生させて手動解消してコミットする
        let merge_out = crate::git_runner::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(["merge", "--no-ff", "feat"])
            .output()
            .unwrap();
        assert!(!merge_out.status.success());

        std::fs::write(repo_dir.join("shared.txt"), "resolved\n").unwrap();
        run_git(&["add", "shared.txt"]);
        run_git(&["commit", "-m", "Merge feat with conflict resolution"]);
        let merge_hash = run_git(&["rev-parse", "HEAD"]);

        let changes = fetch_commit_file_changes(&repo_dir, &[merge_hash], false).unwrap();
        let _ = std::fs::remove_dir_all(&repo_dir);

        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "shared.txt");
        assert_eq!(changes[0].status, "M");
    }

    #[test]
    fn test_fetch_commit_file_changes_multi_commit_two_point_vs_include_parent() {
        let unique = format!(
            "crustgit_test_multi_diff_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("base.txt"), "0\n").unwrap();
        run_git(&["add", "base.txt"]);
        run_git(&["commit", "-m", "c1"]);

        std::fs::write(repo_dir.join("oldest.txt"), "1\n").unwrap();
        run_git(&["add", "oldest.txt"]);
        run_git(&["commit", "-m", "c2"]);
        let c2 = run_git(&["rev-parse", "HEAD"]);

        std::fs::write(repo_dir.join("newest.txt"), "2\n").unwrap();
        run_git(&["add", "newest.txt"]);
        run_git(&["commit", "-m", "c3"]);
        let c3 = run_git(&["rev-parse", "HEAD"]);

        // 純粋な 2 点間（c2 -> c3）: newest.txt のみ
        let two_point =
            fetch_commit_file_changes(&repo_dir, &[c2.clone(), c3.clone()], false).unwrap();
        assert_eq!(two_point.len(), 1);
        assert_eq!(two_point[0].path, "newest.txt");

        // 直前のコミットからの差分も含める（c2^1 -> c3）: oldest.txt と newest.txt
        let with_parent = fetch_commit_file_changes(&repo_dir, &[c2, c3], true).unwrap();
        let _ = std::fs::remove_dir_all(&repo_dir);

        let paths: Vec<&str> = with_parent.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, vec!["newest.txt", "oldest.txt"]);
    }

    #[test]
    fn test_fetch_first_parent_hashes() {
        let unique = format!(
            "crustgit_test_first_parent_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("a.txt"), "1\n").unwrap();
        run_git(&["add", "a.txt"]);
        run_git(&["commit", "-m", "c1"]);
        let c1 = run_git(&["rev-parse", "HEAD"]);

        run_git(&["checkout", "-b", "feat"]);
        std::fs::write(repo_dir.join("b.txt"), "2\n").unwrap();
        run_git(&["add", "b.txt"]);
        run_git(&["commit", "-m", "feat1"]);
        let f1 = run_git(&["rev-parse", "HEAD"]);

        run_git(&["checkout", "main"]);
        run_git(&["merge", "--no-ff", "feat", "-m", "merge feat"]);
        let m1 = run_git(&["rev-parse", "HEAD"]);

        let fp = fetch_first_parent_hashes(&repo_dir, "main", None);
        let fp_limited = fetch_first_parent_hashes(&repo_dir, "main", Some(1));
        let _ = std::fs::remove_dir_all(&repo_dir);

        assert!(fp.contains(&m1));
        assert!(fp.contains(&c1));
        assert!(!fp.contains(&f1));

        assert!(fp_limited.contains(&m1));
        assert!(!fp_limited.contains(&c1));
        assert!(!fp_limited.contains(&f1));
    }

    #[test]
    fn test_fetch_commit_logs_hash_search_prefix_and_beyond_limit() {
        let unique = format!(
            "crustgit_test_hash_search_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        let mut hashes = Vec::new();
        for i in 1..=5 {
            std::fs::write(repo_dir.join("file.txt"), format!("v{i}\n")).unwrap();
            run_git(&["add", "file.txt"]);
            run_git(&["commit", "-m", &format!("commit {i}")]);
            hashes.push(run_git(&["rev-parse", "HEAD"]));
        }

        // 別ブランチのみに存在するコミットを作成
        run_git(&["checkout", "-b", "side"]);
        std::fs::write(repo_dir.join("side.txt"), "side\n").unwrap();
        run_git(&["add", "side.txt"]);
        run_git(&["commit", "-m", "side only"]);
        let side_hash = run_git(&["rev-parse", "HEAD"]);
        run_git(&["checkout", "main"]);

        // 1. limit=2 より古い初回コミットを短縮ハッシュ（7桁）とフルハッシュで検索できること
        let oldest_full = &hashes[0];
        let oldest_short = &oldest_full[..7];
        let res_short = fetch_commit_logs(
            &repo_dir,
            "main",
            2,
            None,
            None,
            SearchKind::Hash,
            oldest_short,
            true,
            None,
        )
        .unwrap();
        assert_eq!(res_short.len(), 1);
        assert_eq!(res_short[0].full_hash, *oldest_full);

        let res_full = fetch_commit_logs(
            &repo_dir,
            "main",
            2,
            None,
            None,
            SearchKind::Hash,
            oldest_full,
            true,
            None,
        )
        .unwrap();
        assert_eq!(res_full.len(), 1);
        assert_eq!(res_full[0].full_hash, *oldest_full);

        // 2. ハッシュ途中の文字列（先頭不一致）ではヒットしないこと
        let middle_slice = &hashes[4][8..15];
        if !hashes.iter().any(|h| h.starts_with(middle_slice)) {
            let res_mid = fetch_commit_logs(
                &repo_dir,
                "main",
                10,
                None,
                None,
                SearchKind::Hash,
                middle_slice,
                true,
                None,
            )
            .unwrap();
            assert!(
                res_mid.is_empty(),
                "middle substring {middle_slice} should not match"
            );
        }

        // 3. 別ブランチのみのコミットは main からはヒットしないこと
        let res_side = fetch_commit_logs(
            &repo_dir,
            "main",
            10,
            None,
            None,
            SearchKind::Hash,
            &side_hash[..7],
            true,
            None,
        )
        .unwrap();
        assert!(res_side.is_empty());

        // 4. 非16進数クエリではヒットしないこと
        let res_non_hex = fetch_commit_logs(
            &repo_dir,
            "main",
            10,
            None,
            None,
            SearchKind::Hash,
            "HEAD",
            true,
            None,
        )
        .unwrap();
        assert!(res_non_hex.is_empty());

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn test_resolve_branch_full_ref_prefers_branch_over_same_name_tag() {
        let unique = format!(
            "crustgit_test_same_name_ref_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", "tagged commit"]);
        let tag_hash = run_git(&["rev-parse", "HEAD"]);
        run_git(&["tag", "v1"]);

        run_git(&["checkout", "-b", "v1"]);
        std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", "branch commit"]);
        let branch_hash = run_git(&["rev-parse", "HEAD"]);

        assert_ne!(tag_hash, branch_hash);
        assert_eq!(resolve_branch_full_ref(&repo_dir, "v1"), "refs/heads/v1");
        assert_eq!(
            resolve_branch_full_ref(&repo_dir, "HEAD"),
            "HEAD"
        );
        assert_eq!(resolve_branch_full_ref(&repo_dir, ""), "HEAD");
        assert_eq!(
            resolve_branch_full_ref(&repo_dir, "refs/tags/v1"),
            "refs/tags/v1"
        );
        assert_eq!(
            resolve_branch_full_ref(&repo_dir, &branch_hash),
            branch_hash
        );

        assert_eq!(
            resolve_ref_full_hash(&repo_dir, "v1").as_deref(),
            Some(branch_hash.as_str())
        );

        let entries = fetch_commit_logs(
            &repo_dir,
            "v1",
            10,
            None,
            None,
            SearchKind::Message,
            "",
            true,
            None,
        )
        .unwrap();
        assert_eq!(entries.first().map(|e| e.full_hash.as_str()), Some(branch_hash.as_str()));

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn test_is_remote_ref_handles_full_and_short_refs() {
        let unique = format!(
            "crustgit_test_is_remote_ref_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", "initial"]);
        let head_hash = run_git(&["rev-parse", "HEAD"]);
        run_git(&["tag", "v1"]);
        run_git(&["update-ref", "refs/remotes/origin/main", &head_hash]);

        assert!(is_remote_ref(&repo_dir, "refs/remotes/origin/main"));
        assert!(is_remote_ref(&repo_dir, "origin/main"));
        assert!(!is_remote_ref(&repo_dir, "refs/heads/main"));
        assert!(!is_remote_ref(&repo_dir, "refs/tags/v1"));

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn test_resolve_upstream_branch_with_same_name_tag() {
        let unique = format!(
            "crustgit_test_upstream_same_name_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let base_dir = std::env::temp_dir().join(unique);
        let remote_dir = base_dir.join("remote.git");
        let repo_dir = base_dir.join("local");
        std::fs::create_dir_all(&remote_dir).unwrap();
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |cwd: &Path, args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(cwd)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&remote_dir, &["init", "--bare", "-b", "main"]);
        run_git(&repo_dir, &["init", "-b", "main"]);
        run_git(&repo_dir, &["config", "user.name", "Test User"]);
        run_git(&repo_dir, &["config", "user.email", "test@example.com"]);
        run_git(
            &repo_dir,
            &["remote", "add", "origin", remote_dir.to_str().unwrap()],
        );

        std::fs::write(repo_dir.join("file.txt"), "tagged\n").unwrap();
        run_git(&repo_dir, &["add", "file.txt"]);
        run_git(&repo_dir, &["commit", "-m", "tagged commit"]);
        // 別コミットを指す同名タグ `main` を作成
        run_git(&repo_dir, &["tag", "main"]);

        std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
        run_git(&repo_dir, &["add", "file.txt"]);
        run_git(&repo_dir, &["commit", "-m", "branch commit"]);
        run_git(&repo_dir, &["push", "-u", "origin", "refs/heads/main:refs/heads/main"]);

        assert_eq!(
            resolve_upstream_branch(&repo_dir, "main"),
            Some("origin/main".to_string())
        );
        assert_eq!(
            resolve_upstream_branch(&repo_dir, "refs/heads/main"),
            Some("origin/main".to_string())
        );
        assert_eq!(
            resolve_upstream_branch(&repo_dir, "refs/remotes/origin/main"),
            Some("origin/main".to_string())
        );

        let _ = std::fs::remove_dir_all(&base_dir);
    }

    #[test]
    fn test_fetch_logs_header_snapshot_branches_with_same_name_tag() {
        let unique = format!(
            "crustgit_test_snapshot_same_name_tag_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let out = crate::git_runner::new_bare_git_command()
                .current_dir(&repo_dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);

        std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", "initial commit"]);
        let base_hash = run_git(&["rev-parse", "HEAD"]);
        run_git(&["tag", "v1"]);

        run_git(&["checkout", "-b", "v1"]);
        std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", "branch commit"]);

        // リモート追跡ブランチとリモート HEAD（実参照として作成された場合も含め除外対象）を追加
        run_git(&["update-ref", "refs/remotes/origin/main", &base_hash]);
        run_git(&["update-ref", "refs/remotes/origin/HEAD", &base_hash]);

        let snap = fetch_logs_header_snapshot(&repo_dir);
        assert!(
            snap.branches.iter().any(|b| b == "v1"),
            "expected 'v1' in {:?}",
            snap.branches
        );
        assert!(
            !snap.branches.iter().any(|b| b == "heads/v1"),
            "did not expect 'heads/v1' in {:?}",
            snap.branches
        );
        assert!(
            snap.branches.iter().any(|b| b == "main"),
            "expected 'main' in {:?}",
            snap.branches
        );
        assert!(
            snap.branches.iter().any(|b| b == "origin/main"),
            "expected 'origin/main' in {:?}",
            snap.branches
        );
        assert!(
            !snap.branches.iter().any(|b| b == "origin/HEAD"),
            "did not expect 'origin/HEAD' in {:?}",
            snap.branches
        );

        let _ = std::fs::remove_dir_all(&repo_dir);
    }
}
