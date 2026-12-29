//! Stash Manager の Git コマンド実行・出力パース・Diff 起動ロジック。

use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;

use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::output::{decode_git_output, format_git_command_error};
use crate::git::repo::GitRepo;
use crate::i18n::Lang;
use crate::logger;
use crate::settings::{DetectedTools, DiffMergeToolKind};

use super::{ApplyOutcome, StashChangedFile, StashDetailEntry};

// ============================================================================
// Git コマンド・パース・Diff 起動ロジック
// ============================================================================

/// 単一の Git コマンドを実行し、失敗時はデコード済みエラーメッセージを返します。
pub(super) fn run_git_simple(working_dir: &Path, args: &[String]) -> Result<(), String> {
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if !out.status.success() {
        let msg = format_git_command_error(&out, &cmd_str);
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    Ok(())
}

/// `git stash apply` または `pop` を実行し、コンフリクト発生時は `ApplyOutcome::Conflict` として返します。
pub(super) fn run_stash_apply_or_pop(
    working_dir: &Path,
    subcmd: &str,
    selector: &str,
) -> Result<ApplyOutcome, String> {
    let args = ["stash", subcmd, "--", selector];
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if out.status.success() {
        return Ok(ApplyOutcome::Success);
    }

    if GitRepo::new(working_dir).has_unmerged_files() {
        logger::log_line(
            "STASH_CONFLICT",
            &format!("`{cmd_str}` produced unmerged files"),
        );
        return Ok(ApplyOutcome::Conflict);
    }

    let msg = format_git_command_error(&out, &cmd_str);
    logger::log_line("ERROR", &msg);
    Err(msg)
}

/// `git stash list -z` を実行して詳細 Stash 一覧を取得します。
pub fn load_stash_detail_list(working_dir: &Path) -> Result<Vec<StashDetailEntry>, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["stash", "list", "-z", "--format=%gd%x1f%H%x1f%gs%x1f%ci"])
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git stash list: {e}"))?;
    if !out.status.success() {
        return Err(format_git_command_error(&out, "git stash list"));
    }
    Ok(parse_stash_list_z(&out.stdout))
}

/// 指定 Stash の変更ファイル一覧（`-u` 未追跡ファイルを含む）を取得します。
pub fn load_stash_files(
    working_dir: &Path,
    selector: &str,
) -> Result<Vec<StashChangedFile>, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["stash", "show", "-u", "--name-status", "-z", "--", selector])
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git stash show: {e}"))?;
    if !out.status.success() {
        return Err(format_git_command_error(&out, "git stash show"));
    }
    if out.stdout.is_empty() {
        return Ok(Vec::new());
    }

    // `^3` ツリーが存在する場合のみ未追跡ファイル一覧を取得する
    let mut untracked_set = HashSet::new();
    let third_parent = format!("{selector}^3");
    let mut verify_cmd = GitRepo::new(working_dir).command(false);
    verify_cmd
        .args(["rev-parse", "--verify", "-q", &third_parent])
        .stdin(Stdio::null());
    if verify_cmd.output().is_ok_and(|v| v.status.success()) {
        let mut ls_cmd = GitRepo::new(working_dir).command(false);
        ls_cmd
            .args(["ls-tree", "-r", "--name-only", "-z", &third_parent])
            .stdin(Stdio::null());
        if let Ok(ls_out) = ls_cmd.output()
            && ls_out.status.success()
        {
            for token in ls_out.stdout.split(|&b| b == 0).filter(|t| !t.is_empty()) {
                untracked_set.insert(decode_git_output(token));
            }
        }
    }

    // 全ツリー走査を避け、diff-tree --raw で変更対象のみから gitlink (160000) を判定する
    let parent_rev = format!("{selector}^");
    let submodule_paths = collect_gitlink_paths_from_diff_tree(working_dir, &parent_rev, selector);

    Ok(parse_stash_show_z(
        &out.stdout,
        &untracked_set,
        &submodule_paths,
    ))
}

/// `git diff-tree --no-commit-id -r -M -C --raw -z <left_rev> <right_rev>` からモード `160000`（gitlink）のパス集合を収集します。
fn collect_gitlink_paths_from_diff_tree(
    working_dir: &Path,
    left_rev: &str,
    right_rev: &str,
) -> HashSet<String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "-M",
        "-C",
        "--raw",
        "-z",
        left_rev,
        right_rev,
    ])
    .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return HashSet::new();
    };
    if !out.status.success() {
        return HashSet::new();
    }
    parse_gitlink_paths_from_diff_tree_raw_z(&out.stdout)
}

/// `git diff-tree --raw -z` の出力からモード `160000`（gitlink）のパス集合を抽出します。
pub fn parse_gitlink_paths_from_diff_tree_raw_z(raw: &[u8]) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());
    while let Some(meta_tok) = tokens.next() {
        let meta = decode_git_output(meta_tok);
        if !meta.starts_with(':') {
            continue;
        }
        let mut parts = meta[1..].split_whitespace();
        let old_mode = parts.next().unwrap_or("");
        let new_mode = parts.next().unwrap_or("");
        let _old_oid = parts.next();
        let _new_oid = parts.next();
        let status = parts.next().unwrap_or("");
        let is_gitlink = old_mode == "160000" || new_mode == "160000";

        if status.starts_with('R') || status.starts_with('C') {
            let Some(old_tok) = tokens.next() else {
                break;
            };
            let Some(new_tok) = tokens.next() else {
                break;
            };
            if is_gitlink {
                set.insert(decode_git_output(old_tok).trim_end_matches('/').to_string());
                set.insert(decode_git_output(new_tok).trim_end_matches('/').to_string());
            }
        } else {
            let Some(path_tok) = tokens.next() else {
                break;
            };
            if is_gitlink {
                set.insert(
                    decode_git_output(path_tok)
                        .trim_end_matches('/')
                        .to_string(),
                );
            }
        }
    }
    set
}

/// `git stash list -z --format="%gd%x1f%H%x1f%gs%x1f%ci"` のバイト列をパースします。
pub fn parse_stash_list_z(raw: &[u8]) -> Vec<StashDetailEntry> {
    raw.split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .filter_map(|rec| {
            let s = decode_git_output(rec);
            let mut parts = s.splitn(4, '\x1f');
            let selector = parts.next()?.trim().to_string();
            let hash = parts.next()?.trim().to_string();
            let message = parts.next()?.trim().to_string();
            let date_raw = parts.next()?.trim();
            Some(StashDetailEntry {
                selector,
                hash,
                message,
                date_formatted: format_stash_date(date_raw),
            })
        })
        .collect()
}

/// Git の `%ci` 日時文字列（`YYYY-MM-DD HH:MM:SS +ZZZZ`）を `yyyy/MM/dd HH:mm:ss` 形式に整形します。
pub fn format_stash_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(dt) = trimmed.get(..19)
        && dt.as_bytes().get(4) == Some(&b'-')
        && dt.as_bytes().get(7) == Some(&b'-')
    {
        return dt.replacen('-', "/", 2);
    }
    trimmed.to_string()
}

/// `git stash show -u --name-status -z` の出力をパースし、リネーム/コピーや未追跡・Submodule フラグを解決します。
pub fn parse_stash_show_z(
    raw: &[u8],
    untracked_paths: &HashSet<String>,
    submodule_paths: &HashSet<String>,
) -> Vec<StashChangedFile> {
    let mut files = Vec::new();
    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());

    while let Some(status_tok) = tokens.next() {
        let status_code = decode_git_output(status_tok);
        if status_code.starts_with('R') || status_code.starts_with('C') {
            let Some(old_tok) = tokens.next() else {
                break;
            };
            let Some(new_tok) = tokens.next() else {
                break;
            };
            let old_path = decode_git_output(old_tok);
            let new_path = decode_git_output(new_tok);
            let is_untracked = untracked_paths.contains(&new_path);
            let is_submodule =
                submodule_paths.contains(&new_path) || submodule_paths.contains(&old_path);
            files.push(StashChangedFile {
                status_code,
                path: new_path,
                orig_path: Some(old_path),
                is_untracked,
                is_submodule,
            });
        } else {
            let Some(path_tok) = tokens.next() else {
                break;
            };
            let path = decode_git_output(path_tok);
            let is_untracked = untracked_paths.contains(&path);
            let is_submodule = submodule_paths.contains(&path);
            files.push(StashChangedFile {
                status_code,
                path,
                orig_path: None,
                is_untracked,
                is_submodule,
            });
        }
    }
    files
}

/// 選択された Stash 変更ファイルの比較リビジョンを解決し、ビューアまたは外部ツールを起動します。
pub(super) fn launch_stash_file_diff(
    working_dir: &Path,
    stash_selector: &str,
    file: &StashChangedFile,
    tool_kind: DiffMergeToolKind,
    detected: &DetectedTools,
    lang: Lang,
) -> Option<String> {
    let (left_rev, right_rev, old_path, left_label, right_label) = if file.is_untracked {
        (
            EMPTY_TREE_HASH.to_string(),
            format!("{stash_selector}^3"),
            None,
            "(Empty)".to_string(),
            format!("{stash_selector}^3 (Untracked)"),
        )
    } else {
        (
            format!("{stash_selector}^"),
            stash_selector.to_string(),
            file.orig_path.clone(),
            format!("{stash_selector}^"),
            stash_selector.to_string(),
        )
    };

    if file.is_submodule {
        crate::views::submodule_diff::spawn_submodule_diff(
            &crate::views::submodule_diff::SubmoduleDiffRequest {
                working_dir: working_dir.to_path_buf(),
                path: file.path.clone(),
                left_rev,
                right_rev,
                left_label,
                right_label,
            },
        );
        return None;
    }

    let req = crate::views::diff_view::DiffRequest {
        working_dir: working_dir.to_path_buf(),
        path: file.path.clone(),
        old_path,
        left_rev,
        right_rev,
        left_label,
        right_label,
        remerge_diff: false,
    };

    match tool_kind {
        DiffMergeToolKind::BuiltIn => {
            crate::views::diff_view::spawn_builtin_diff(&req);
            None
        }
        DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
            crate::views::diff_view::launch_external_diff_with(&req, tool_kind, detected, lang)
        }
    }
}
