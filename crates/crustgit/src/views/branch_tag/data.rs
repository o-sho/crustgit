//! Branch / Tag 画面のデータ取得・パース・ソートヘルパー。

use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;

use crate::git::command::suppress_askpass_git_env;
use crate::git::repo::GitRepo;
use crate::git::validate::validate_remote_name;

use super::{BranchTagSnapshot, RefItem};

/// 指定参照が指すコミット情報（フルハッシュ・日時・コミッター・件名1行目）を取得して整形します。
/// タグ参照の場合でも peeled commit を対象に取得します。
pub(super) fn fetch_commit_info(working_dir: &Path, full_ref: &str) -> Result<String, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "log",
        "-1",
        "--format=%H%x1f%cd%x1f%cn <%ce>%x1f%s",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
        full_ref,
        "--",
    ])
    .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to execute git log -1: {e}"))?;
    if !out.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &out,
            &format!("git log -1 {full_ref}"),
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    format_commit_info(&stdout)
}

/// `git log -1 --format=%H%x1f%cd%x1f%cn <%ce>%x1f%s` の出力をコピー用テキストへ整形します。
pub(super) fn format_commit_info(output: &str) -> Result<String, String> {
    let line = output.trim_matches(|c| c == '\r' || c == '\n');
    let mut parts = line.split('\x1f');
    let Some(hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("Commit info is empty".to_string());
    };
    let date = parts.next().map(str::trim).unwrap_or("");
    let committer = parts.next().map(str::trim).unwrap_or("");
    let subject = parts.next().map(str::trim).unwrap_or("");
    Ok(format!(
        "Commit: {hash}\nDate: {date}\nCommitter: {committer}\nMessage: {subject}"
    ))
}

/// ツールチップに表示するコミットメッセージ1行目の最大文字数。
pub(super) const BASE_TOOLTIP_MSG_MAX_CHARS: usize = 80;

/// 指定参照が指すコミット情報（Author / フルハッシュ / 日時 / 件名1行目）をツールチップ用に取得します。
pub(super) fn fetch_commit_tooltip(working_dir: &Path, full_ref: &str) -> Option<String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "log",
        "-1",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
        "--format=%an%x1f%H%x1f%cd%x1f%s",
        full_ref,
        "--",
    ])
    .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    format_commit_tooltip(&stdout)
}

/// `git log -1 --format=%an%x1f%H%x1f%cd%x1f%s` の出力をツールチップ用テキストへ整形します。
pub(super) fn format_commit_tooltip(output: &str) -> Option<String> {
    let line = output.trim_matches(|c| c == '\r' || c == '\n');
    let mut parts = line.split('\x1f');
    let author = crate::git::output::sanitize_display_text(parts.next()?).replace('\n', " ");
    let full_hash = parts.next()?.trim();
    if full_hash.is_empty() {
        return None;
    }
    let date = parts.next()?.trim();
    let subject =
        crate::git::output::sanitize_display_text(parts.next().unwrap_or("")).replace('\n', " ");
    let truncated_subject: String = if subject.chars().count() > BASE_TOOLTIP_MSG_MAX_CHARS {
        let s: String = subject.chars().take(BASE_TOOLTIP_MSG_MAX_CHARS).collect();
        format!("{s}...")
    } else {
        subject
    };
    Some(format!(
        "Author: {author}\nHash: {full_hash}\nDate: {date}\nMessage: {truncated_subject}"
    ))
}

/// デフォルトリモート名を取得します（`origin` 優先、なければ先頭リモート）。
fn default_remote_name(working_dir: &Path) -> Option<String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.arg("remote");
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let remotes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if remotes.iter().any(|r| r == "origin") {
        Some("origin".to_string())
    } else {
        remotes.into_iter().next()
    }
}

/// リモートリポジトリ上のタグ一覧を取得します（未プッシュタグ判定用）。
pub(super) fn fetch_remote_tags(working_dir: &Path, remote: &str) -> Option<HashSet<String>> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    suppress_askpass_git_env(&mut cmd);
    cmd.args(["ls-remote", "--tags", "--", remote])
        .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut set = HashSet::new();
    for line in text.lines() {
        if let Some((_, r)) = line.split_once('\t')
            && let Some(tag) = r.strip_prefix("refs/tags/")
        {
            let tag_name = tag.strip_suffix("^{}").unwrap_or(tag);
            set.insert(tag_name.to_string());
        }
    }
    Some(set)
}

/// `git for-each-ref` 等を実行して参照一覧スナップショットを構築します。
pub fn load_branch_tag_snapshot(working_dir: &Path) -> Result<BranchTagSnapshot, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "for-each-ref",
        "--sort=refname",
        "--format=%(HEAD)%1f%(refname)%1f%(if)%(*objectname)%(then)%(*objectname:short)%(else)%(objectname:short)%(end)%1f%(if)%(*committerdate)%(then)%(*committerdate:format-local:%Y/%m/%d %H:%M:%S)%(else)%(committerdate:format-local:%Y/%m/%d %H:%M:%S)%(end)%1f%(upstream)%1f%(upstream:track)%1f%(symref)%1f%(objecttype)%1f%(taggername)%1f%(taggerdate:format-local:%Y/%m/%d %H:%M:%S)%1f%(contents)%1e",
        "--",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
    ]);
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to execute git for-each-ref: {e}"))?;
    if !out.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &out,
            "git for-each-ref",
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut snap = parse_for_each_ref(&stdout);
    snap.repo_warning = detect_repo_warning(working_dir);
    snap.detached_head_label = detect_detached_head(working_dir, &snap);
    snap.init_default_branch = read_init_default_branch(working_dir);
    snap.default_remote = default_remote_name(working_dir);
    snap.single_branch_remote =
        detect_single_branch_remote(working_dir, snap.default_remote.as_deref());
    sort_snapshot_refs(&mut snap);
    Ok(snap)
}

/// `.git` ディレクトリ内の状態ファイルを確認し、マージ/リベース等の進行中ステータスを検出します。
fn detect_repo_warning(working_dir: &Path) -> Option<&'static str> {
    let git_dir = GitRepo::new(working_dir).git_dir()?;
    if git_dir.join("MERGE_HEAD").exists() {
        Some("MERGING")
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        Some("REBASING")
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        Some("CHERRY-PICKING")
    } else if git_dir.join("REVERT_HEAD").exists() {
        Some("REVERTING")
    } else {
        None
    }
}

/// どのローカルブランチもカレントでない場合（Detached HEAD）に `HEAD` の短縮ハッシュを返します。
fn detect_detached_head(working_dir: &Path, snap: &BranchTagSnapshot) -> Option<String> {
    if snap.local.iter().any(|b| b.is_current) {
        return None;
    }
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["rev-parse", "--short", "HEAD"]);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let hash = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if hash.is_empty() { None } else { Some(hash) }
}

/// 指定リモートの `remote.<remote>.fetch` が single-branch 設定かどうかを判定します。
/// `remote.<remote>.fetch` が未設定（空・終了コード 1 等）でも、`remote.<remote>.url` が
/// 非空で存在する場合はタグ指定の `--single-branch` クローン等とみなして `Some(remote)` を返します。
pub(super) fn detect_single_branch_remote(
    working_dir: &Path,
    remote: Option<&str>,
) -> Option<String> {
    let remote = remote?;
    if validate_remote_name(remote).is_err() {
        return None;
    }
    let fetch_key = format!("remote.{remote}.fetch");
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["config", "--get-all", &fetch_key]);
    let out = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || stdout.trim().is_empty() {
        let url_key = format!("remote.{remote}.url");
        let mut url_cmd = GitRepo::new(working_dir).command(false);
        url_cmd.args(["config", "--get", &url_key]);
        let url_out = url_cmd.output().ok()?;
        if !url_out.status.success() {
            return None;
        }
        let url = String::from_utf8_lossy(&url_out.stdout);
        return if url.trim().is_empty() {
            None
        } else {
            Some(remote.to_string())
        };
    }
    if is_single_branch_fetch_spec(&stdout) {
        Some(remote.to_string())
    } else {
        None
    }
}

/// `git config --get-all remote.<remote>.fetch` の出力から、
/// `refs/heads/*` ワイルドカードを含まず個別 `refs/heads/` または `refs/tags/` refspec のみを持つか判定します。
pub(super) fn is_single_branch_fetch_spec(output: &str) -> bool {
    let mut has_specific_ref = false;
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let spec = line.strip_prefix('+').unwrap_or(line);
        let src = spec.split(':').next().unwrap_or("");
        if src == "refs/heads/*" {
            return false;
        }
        if (src.starts_with("refs/heads/") || src.starts_with("refs/tags/")) && !src.contains('*') {
            has_specific_ref = true;
        }
    }
    has_specific_ref
}

/// `git config --get init.defaultBranch` からデフォルトブランチ名を取得します。
fn read_init_default_branch(working_dir: &Path) -> Option<String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["config", "--get", "init.defaultBranch"]);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() { None } else { Some(val) }
}

/// `git for-each-ref` 出力をパースして `BranchTagSnapshot` を構築します。
pub(super) fn parse_for_each_ref(output: &str) -> BranchTagSnapshot {
    let mut snap = BranchTagSnapshot::default();
    if output.contains('\x1e') {
        for line in output.split('\x1e') {
            parse_for_each_ref_record(line, &mut snap);
        }
    } else {
        for line in output.lines() {
            parse_for_each_ref_record(line, &mut snap);
        }
    }
    sort_snapshot_refs(&mut snap);
    snap
}

/// `git for-each-ref` の単一レコードをイテレータ走査でパースし、`Vec` アロケーションなしで `snap` に追加します。
fn parse_for_each_ref_record(record: &str, snap: &mut BranchTagSnapshot) {
    let line = record.trim_matches(|c| c == '\r' || c == '\n');
    if line.trim().is_empty() {
        return;
    }
    let mut parts = line.split('\x1f');
    let Some(head_raw) = parts.next() else {
        return;
    };
    let Some(full_ref_raw) = parts.next() else {
        return;
    };
    let Some(short_hash_raw) = parts.next() else {
        return;
    };
    let Some(date_raw) = parts.next() else {
        return;
    };

    let is_current = head_raw.trim() == "*";
    let full_ref = full_ref_raw.trim();
    let short_hash = short_hash_raw.trim().to_string();
    let date = date_raw.trim().to_string();
    let upstream_raw = parts.next().map(str::trim).unwrap_or("");
    let track_raw = parts.next().map(str::trim).unwrap_or("");
    let symref_raw = parts.next().map(str::trim).unwrap_or("");
    let obj_type = parts.next().map(str::trim).unwrap_or("");
    let tagger = parts.next().map(str::trim).unwrap_or("");
    let tagger_date = parts.next().map(str::trim).unwrap_or("");
    let contents = parts.next().map(str::trim).unwrap_or("");

    let is_gone = track_raw.contains("[gone]");
    let upstream_norm = upstream_raw
        .strip_prefix("refs/remotes/")
        .or_else(|| upstream_raw.strip_prefix("refs/heads/"))
        .unwrap_or(upstream_raw);
    let symref_norm = symref_raw
        .strip_prefix("refs/remotes/")
        .or_else(|| symref_raw.strip_prefix("refs/heads/"))
        .unwrap_or(symref_raw);
    let upstream = if upstream_norm.is_empty() || is_gone {
        None
    } else {
        Some(upstream_norm.to_string())
    };
    let (ahead, behind) = parse_track_counts(track_raw);

    if let Some(name) = full_ref.strip_prefix("refs/heads/") {
        snap.local.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current,
            upstream,
            is_gone,
            ahead,
            behind,
            is_unpushed_tag: false,
            annotation: None,
        });
    } else if let Some(name) = full_ref.strip_prefix("refs/remotes/") {
        if name.ends_with("/HEAD") {
            if !symref_norm.is_empty() {
                snap.protected_remote_branches
                    .insert(symref_norm.to_string());
            }
            return;
        }
        snap.remote.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current: false,
            upstream: None,
            is_gone: false,
            ahead: 0,
            behind: 0,
            is_unpushed_tag: false,
            annotation: None,
        });
    } else if let Some(name) = full_ref.strip_prefix("refs/tags/") {
        let annotation = if obj_type == "tag" {
            format_tag_annotation(tagger, tagger_date, contents)
        } else {
            None
        };
        snap.tags.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current: false,
            upstream: None,
            is_gone: false,
            ahead: 0,
            behind: 0,
            is_unpushed_tag: false,
            annotation,
        });
    }
}

/// 参照名を自然順（Natural Sort）＋大文字・小文字非区別の昇順（同値時は元の文字列順）で比較します。
///
/// - 連続する ASCII 数字列（`0`–`9`）は先頭ゼロを除いた桁数・辞書順で数値比較するため、
///   `u64` / `u128` を超える長い数字列でもオーバーフローせず安全に比較できます。
/// - 非数値文字は `to_ascii_lowercase()` で大文字・小文字を区別せず比較します。
pub(super) fn cmp_ref_name(a: &str, b: &str) -> std::cmp::Ordering {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Token<'a> {
        Num(&'a str),
        Char(char),
    }

    fn next_token<'a>(s: &'a str) -> Option<(Token<'a>, &'a str)> {
        let first = s.chars().next()?;
        if first.is_ascii_digit() {
            let num_end = s
                .char_indices()
                .find(|&(_, c)| !c.is_ascii_digit())
                .map_or(s.len(), |(idx, _)| idx);
            let digits = &s[..num_end];
            let trimmed = digits.trim_start_matches('0');
            Some((Token::Num(trimmed), &s[num_end..]))
        } else {
            let next_idx = first.len_utf8();
            Some((Token::Char(first.to_ascii_lowercase()), &s[next_idx..]))
        }
    }

    let mut rem_a = a;
    let mut rem_b = b;
    loop {
        match (next_token(rem_a), next_token(rem_b)) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some((tok_a, rest_a)), Some((tok_b, rest_b))) => {
                let ord = match (tok_a, tok_b) {
                    (Token::Num(na), Token::Num(nb)) => {
                        na.len().cmp(&nb.len()).then_with(|| na.cmp(nb))
                    }
                    (Token::Char(ca), Token::Char(cb)) => ca.cmp(&cb),
                    (Token::Num(_), Token::Char(cb)) => '0'.cmp(&cb),
                    (Token::Char(ca), Token::Num(_)) => ca.cmp(&'0'),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                rem_a = rest_a;
                rem_b = rest_b;
            }
        }
    }
}

/// `snap.local` の先頭に配置するデフォルトブランチ名を判定します。
///
/// 優先順:
/// 1. `<default_remote>/HEAD`（`protected_remote_branches`）の参照先
/// 2. `init.defaultBranch`
/// 3. `main` / `master`
fn resolve_default_local_branch(snap: &BranchTagSnapshot) -> Option<String> {
    let has_local = |name: &str| snap.local.iter().any(|b| b.name == name);

    if let Some(remote) = &snap.default_remote {
        let prefix = format!("{remote}/");
        let mut candidates: Vec<&str> = snap
            .protected_remote_branches
            .iter()
            .filter_map(|r| r.strip_prefix(&prefix))
            .filter(|name| has_local(name))
            .collect();
        candidates.sort_by(|a, b| cmp_ref_name(a, b));
        if let Some(found) = candidates.first() {
            return Some((*found).to_string());
        }
    }

    let mut fallback_remote_heads: Vec<&str> = snap
        .protected_remote_branches
        .iter()
        .filter_map(|r| r.split_once('/').map(|(_, branch)| branch))
        .filter(|name| has_local(name))
        .collect();
    fallback_remote_heads.sort_by(|a, b| cmp_ref_name(a, b));
    if let Some(found) = fallback_remote_heads.first() {
        return Some((*found).to_string());
    }

    if let Some(init_def) = &snap.init_default_branch
        && has_local(init_def)
    {
        return Some(init_def.clone());
    }

    for candidate in ["main", "master"] {
        if has_local(candidate) {
            return Some(candidate.to_string());
        }
    }

    None
}

/// `BranchTagSnapshot` 内のローカル（デフォルトブランチ先頭＋自然順昇順）・リモート（自然順昇順）・タグ（自然順降順）をソートします。
pub(super) fn sort_snapshot_refs(snap: &mut BranchTagSnapshot) {
    let default_local = resolve_default_local_branch(snap);
    snap.local.sort_by(|a, b| {
        let a_def = default_local.as_deref() == Some(a.name.as_str());
        let b_def = default_local.as_deref() == Some(b.name.as_str());
        b_def
            .cmp(&a_def)
            .then_with(|| cmp_ref_name(&a.name, &b.name))
    });
    snap.remote.sort_by(|a, b| cmp_ref_name(&a.name, &b.name));
    snap.tags.sort_by(|a, b| cmp_ref_name(&b.name, &a.name));
}

/// 注釈付きタグのタガー名・日時・メッセージ本文をツールチップ表示用に整形します（最大12行）。
fn format_tag_annotation(tagger: &str, tagger_date: &str, contents: &str) -> Option<String> {
    let mut lines = Vec::new();
    if !tagger.is_empty() || !tagger_date.is_empty() {
        let header = match (tagger.is_empty(), tagger_date.is_empty()) {
            (false, false) => format!("Tagger: {tagger} ({tagger_date})"),
            (false, true) => format!("Tagger: {tagger}"),
            (true, false) => format!("Date: {tagger_date}"),
            (true, true) => String::new(),
        };
        if !header.is_empty() {
            lines.push(header);
        }
    }
    let body = contents.trim();
    if !body.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        for line in body.lines().take(12) {
            lines.push(line.to_string());
        }
        if body.lines().count() > 12 {
            lines.push("...".to_string());
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// `%(upstream:track)` 文字列から `(ahead, behind)` を抽出します。
pub(super) fn parse_track_counts(track: &str) -> (u32, u32) {
    let mut ahead = 0;
    let mut behind = 0;
    let inner = track.trim().trim_start_matches('[').trim_end_matches(']');
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("ahead ") {
            if let Ok(n) = rest.trim().parse::<u32>() {
                ahead = n;
            }
        } else if let Some(rest) = p.strip_prefix("behind ")
            && let Ok(n) = rest.trim().parse::<u32>()
        {
            behind = n;
        }
    }
    (ahead, behind)
}

/// `git branch -d` のエラー出力が未マージによる失敗かどうかを判定します（大文字・小文字非区別）。
pub(super) fn is_not_fully_merged_error(err: &str) -> bool {
    err.to_ascii_lowercase().contains("not fully merged")
}

/// 失敗した Git コマンド出力からエラーメッセージを構築します。
///
/// `stderr` が空の場合は `stdout` へ、さらに空の場合は終了コード付きのメッセージへフォールバックします。
pub(super) fn format_git_failure_message(
    cmd_str: &str,
    stdout: &[u8],
    stderr: &[u8],
    exit_code: Option<i32>,
) -> String {
    crate::git::output::format_git_output_error(stderr, stdout, exit_code, cmd_str)
}
