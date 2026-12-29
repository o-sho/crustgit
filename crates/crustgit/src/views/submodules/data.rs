//! Submodules 画面のデータ取得・パースロジック。

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;

use crate::git::repo::GitRepo;

use super::{SubmoduleEntry, SubmoduleStatus, TOOLTIP_MSG_MAX_CHARS};

/// `git submodule status` および `.gitmodules` からサブモジュール一覧を取得します。
pub(super) fn load_submodules(working_dir: &Path) -> Result<Vec<SubmoduleEntry>, String> {
    // `git submodule status` を実行して全サブモジュールの状態・ハッシュ・パスを取得
    let out = GitRepo::new(working_dir)
        .command(false)
        .args(["submodule", "status"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run git submodule status: {e}"))?;

    if !out.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &out,
            "git submodule status",
        ));
    }

    // `.gitmodules` から各サブモジュールの追従ブランチ設定を事前に読み込む
    let branch_map = load_gitmodules_branches(working_dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();

    for (status, path, full_hash) in parse_submodule_status_lines(&stdout) {
        let short_hash = full_hash.chars().take(7).collect::<String>();
        let branch = branch_map.get(&path).cloned();
        // 初期化済みの場合のみ、サブモジュール内の git log からコミット詳細ツールチップを取得
        let commit_tooltip = if status != SubmoduleStatus::Uninitialized {
            load_submodule_commit_tooltip(&working_dir.join(&path), &full_hash)
        } else {
            None
        };

        entries.push(SubmoduleEntry {
            status,
            path,
            short_hash,
            branch,
            commit_tooltip,
        });
    }

    Ok(entries)
}

/// `git submodule status` の標準出力をパースし、`(状態, パス, フルハッシュ)` の一覧を返します。
pub(super) fn parse_submodule_status_lines(stdout: &str) -> Vec<(SubmoduleStatus, String, String)> {
    let mut result = Vec::new();

    // 各行をパース（フォーマット例: ` 1234abcd... path/to/sub (v1.0)` / `-1234abcd... path/to/sub`）
    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut chars = line.chars();
        let Some(prefix) = chars.next() else {
            continue;
        };
        // 先頭1文字でサブモジュールの状態を判定
        let status = match prefix {
            '-' => SubmoduleStatus::Uninitialized,
            '+' => SubmoduleStatus::Modified,
            'U' => SubmoduleStatus::Conflict,
            _ => SubmoduleStatus::Synced,
        };
        let rest = chars.as_str().trim_start();
        let Some((full_hash, after_hash)) = rest.split_once(' ') else {
            continue;
        };
        // 末尾のブランチ/タグ表記 ` (...)` があれば取り除いてパスを抽出
        let path = if let Some(idx) = after_hash.rfind(" (") {
            if after_hash.ends_with(')') {
                after_hash[..idx].to_string()
            } else {
                after_hash.to_string()
            }
        } else {
            after_hash.to_string()
        };

        result.push((status, path, full_hash.to_string()));
    }

    result
}

/// `.gitmodules` から各サブモジュールパスに対応する追従ブランチ（`submodule.<name>.branch`）を取得します。
fn load_gitmodules_branches(working_dir: &Path) -> HashMap<String, String> {
    let gitmodules = working_dir.join(".gitmodules");
    if !gitmodules.is_file() {
        return HashMap::new();
    }
    // `git config --file .gitmodules --get-regexp` で path と branch を一括取得
    let Ok(out) = GitRepo::new(working_dir)
        .command(false)
        .args([
            "config",
            "--file",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.(path|branch)$",
        ])
        .stdin(Stdio::null())
        .output()
    else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_gitmodules_branches(&stdout)
}

/// `git config --file .gitmodules --get-regexp` の標準出力をパースし、`path -> branch` のマップを返します。
pub(super) fn parse_gitmodules_branches(stdout: &str) -> HashMap<String, String> {
    // サブモジュール名（`<name>`）をキーにして path と branch をそれぞれ収集
    let mut paths: HashMap<String, String> = HashMap::new();
    let mut branches: HashMap<String, String> = HashMap::new();
    for line in stdout.lines() {
        let Some((key, val)) = line.split_once(' ') else {
            continue;
        };
        if let Some(name) = key
            .strip_prefix("submodule.")
            .and_then(|s| s.strip_suffix(".path"))
        {
            paths.insert(name.to_string(), val.to_string());
        } else if let Some(name) = key
            .strip_prefix("submodule.")
            .and_then(|s| s.strip_suffix(".branch"))
        {
            branches.insert(name.to_string(), val.to_string());
        }
    }

    // path -> branch のマップに変換して返す
    let mut result = HashMap::new();
    for (name, path) in paths {
        if let Some(br) = branches.get(&name) {
            result.insert(path, br.clone());
        }
    }
    result
}

/// 初期化済みサブモジュールの指定コミットからホバー用ツールチップ文字列を生成します。
fn load_submodule_commit_tooltip(sub_dir: &Path, hash: &str) -> Option<String> {
    // ユニットセパレータ（`\x1f`）区切りで Author / Full Hash / Date / Subject を取得
    let out = GitRepo::new(sub_dir)
        .command(false)
        .args([
            "log",
            "-1",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
            "--format=%an%x1f%H%x1f%cd%x1f%s",
            hash,
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    format_submodule_commit_tooltip(&line)
}

/// `git log -1 --format=%an%x1f%H%x1f%cd%x1f%s` の標準出力からツールチップ文字列を整形します。
pub(super) fn format_submodule_commit_tooltip(stdout: &str) -> Option<String> {
    let mut parts = stdout.trim_end().split('\x1f');
    let author = crate::git::output::sanitize_display_text(parts.next()?).replace('\n', " ");
    let full_hash = parts.next()?;
    let date = parts.next()?;
    let subject =
        crate::git::output::sanitize_display_text(parts.next().unwrap_or("")).replace('\n', " ");
    // コミットメッセージが長すぎる場合は最大文字数で切り詰める
    let truncated_subject: String = if subject.chars().count() > TOOLTIP_MSG_MAX_CHARS {
        let s: String = subject.chars().take(TOOLTIP_MSG_MAX_CHARS).collect();
        format!("{s}...")
    } else {
        subject
    };
    Some(format!(
        "Author: {author}\nHash: {full_hash}\nDate: {date}\nMessage: {truncated_subject}"
    ))
}
