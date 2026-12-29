//! 複数画面から共有される Git 状態クエリ・`git gui blame` 起動ヘルパーモジュール。

use std::path::Path;
use std::process::Stdio;

use super::command::{new_bare_git_command, new_git_command, strip_unc_prefix};
use super::validate::validate_revision_arg;
use crate::logger;

/// `working_dir` から `.git` ディレクトリ（`.git` ファイルの場合は `gitdir:` 先）を解決する。
pub fn resolve_git_dir(working_dir: &Path) -> Option<std::path::PathBuf> {
    let dot_git = working_dir.join(".git");
    let meta = std::fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    if meta.is_file() {
        let content = std::fs::read_to_string(&dot_git).ok()?;
        let content = content.strip_prefix('\u{feff}').unwrap_or(&content);
        for line in content.lines() {
            if let Some(rest) = line.trim().strip_prefix("gitdir:") {
                let raw = rest.trim();
                if raw.is_empty() {
                    return None;
                }
                let p = Path::new(raw);
                let resolved = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    working_dir.join(p)
                };
                return resolved.is_dir().then_some(resolved);
            }
        }
    }
    None
}

/// 作業ディレクトリに未コミットの変更が存在するかを返します。
pub fn has_uncommitted_changes(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["--no-optional-locks", "status", "--porcelain", "-z"])
        .stdin(Stdio::null());
    match cmd.output() {
        Ok(out) if out.status.success() => !out.stdout.is_empty(),
        _ => false,
    }
}

/// 現在の HEAD ブランチに追跡リモートブランチが設定されているかを判定します。
pub fn has_upstream_branch(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
        .stdin(Stdio::null());
    matches!(cmd.output(), Ok(out) if out.status.success())
}

/// 追跡リモートブランチに対する先行コミット数 (ahead count) を取得します。
pub fn ahead_commit_count(working_dir: &Path) -> usize {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["rev-list", "--count", "@{u}..HEAD"])
        .stdin(Stdio::null());
    match cmd.output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<usize>()
            .unwrap_or(0),
        _ => 0,
    }
}

/// 追跡リモートブランチに対する未プッシュ範囲 (`@{u}..HEAD`) にマージコミットが含まれるかを判定します。
pub fn has_unpushed_merge_commits(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["rev-list", "--merges", "-n", "1", "@{u}..HEAD"])
        .stdin(Stdio::null());
    match cmd.output() {
        Ok(out) if out.status.success() => !String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        _ => false,
    }
}

/// 既定リモート名を取得します（`origin` 優先、なければ先頭1件、0件なら `None`）。
pub fn resolve_default_remote(working_dir: &Path) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["remote"]).stdin(Stdio::null());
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

/// `git gui blame` 起動用のコマンド引数リストを構築します。
///
/// `commit_hash` 指定時は `git gui blame` のパーサ仕様（`--` をパスと誤認する不具合）を回避するため、
/// `--` を付与せず `<commit_hash> <rel_path>` の形式で渡します（`commit_hash` は事前に `validate_revision_arg` で検証します）。
pub fn build_git_gui_blame_args(
    rel_path: &str,
    commit_hash: Option<&str>,
    gui_encoding: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    if let Some(enc) = gui_encoding {
        args.push("-c".to_string());
        args.push(format!("gui.encoding={enc}"));
    }
    args.push("gui".to_string());
    args.push("blame".to_string());
    if let Some(rev) = commit_hash {
        let rev = rev.trim();
        validate_revision_arg(rev).map_err(|e| format!("Invalid revision '{rev}': {e}"))?;
        args.push(rev.to_string());
        // `git gui blame <rev> <file>` では `--` を付与しない（パーサ不具合回避）
        // `-` 始まりのファイルパスのみ `./` を前置してオプション誤認を防止する
        let safe_path = if rel_path.starts_with('-') {
            format!("./{rel_path}")
        } else {
            rel_path.to_string()
        };
        args.push(safe_path);
    } else {
        args.push("--".to_string());
        args.push(rel_path.to_string());
    }
    Ok(args)
}

/// 指定ファイル（任意で指定コミット時点）に対して `git gui blame` をバックグラウンドで起動します。
///
/// 文字コード（`gui.encoding`）を事前判定し、`commit_hash` 指定時は `git cat-file -p` で
/// 対象コミット時点のバイト列を取得してエンコードを判定します。
pub fn launch_git_gui_blame(
    working_dir: &Path,
    rel_path: &str,
    commit_hash: Option<&str>,
) -> Result<(), String> {
    let gui_encoding = if let Some(rev) = commit_hash {
        let rev = rev.trim();
        validate_revision_arg(rev).map_err(|e| format!("Invalid revision '{rev}': {e}"))?;
        let spec = format!("{rev}:{rel_path}");
        let mut cat_cmd = new_git_command(working_dir, false);
        cat_cmd
            .args(["cat-file", "-p", "--", &spec])
            .stdin(Stdio::null());
        cat_cmd
            .output()
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                crate::encoding::detect_and_decode(&out.stdout)
                    .format
                    .git_gui_encoding()
            })
    } else {
        use std::io::Read;

        let mut buf = Vec::new();
        std::fs::File::open(working_dir.join(rel_path))
            .ok()
            .and_then(|f| f.take(64 * 1024).read_to_end(&mut buf).ok())
            .and_then(|_| {
                crate::encoding::detect_and_decode(&buf)
                    .format
                    .git_gui_encoding()
            })
    };

    let args = build_git_gui_blame_args(rel_path, commit_hash, gui_encoding)?;
    let clean_dir = strip_unc_prefix(working_dir);

    logger::log_line(
        "BLAME",
        &format!("cwd={:?} cmd=`git {}`", working_dir, args.join(" ")),
    );

    // 解決済みの git 絶対パスと CREATE_NO_WINDOW を使用して起動する
    let mut cmd = new_bare_git_command();
    cmd.env_remove("CRUSTGIT_ASKPASS")
        .current_dir(&clean_dir)
        .args(&args)
        .stdin(Stdio::null());

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch 'git gui blame {rel_path}': {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_git_gui_blame_args_with_and_without_commit() {
        // コミット指定なし（shell 版）: `--` 付き
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", None, Some("utf-8")).unwrap(),
            vec![
                "-c",
                "gui.encoding=utf-8",
                "gui",
                "blame",
                "--",
                "src/main.rs"
            ]
        );
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", None, None).unwrap(),
            vec!["gui", "blame", "--", "src/main.rs"]
        );

        // コミット指定あり（Logs 画面）: パーサ不具合回避のため `--` なし
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", Some("abc1234"), Some("cp932")).unwrap(),
            vec![
                "-c",
                "gui.encoding=cp932",
                "gui",
                "blame",
                "abc1234",
                "src/main.rs"
            ]
        );
        // `-` 始まりのファイルパスには `./` を前置する
        assert_eq!(
            build_git_gui_blame_args("-weird.txt", Some("abc1234"), None).unwrap(),
            vec!["gui", "blame", "abc1234", "./-weird.txt"]
        );

        // 不正リビジョンは拒否する
        assert!(build_git_gui_blame_args("src/main.rs", Some("--help"), None).is_err());
        assert!(build_git_gui_blame_args("src/main.rs", Some(""), None).is_err());
        assert!(build_git_gui_blame_args("src/main.rs", Some("abc\ndef"), None).is_err());
    }

    #[test]
    fn test_resolve_git_dir_validation_and_bom() {
        let dir = crate::test_support::TestTempDir::new("crustgit_test_resolve_git_dir");

        // 1. 空の gitdir: は None を返す（working_dir 自身を返さない）
        std::fs::write(dir.join(".git"), "gitdir:\n").unwrap();
        assert_eq!(resolve_git_dir(dir.path()), None);

        std::fs::write(dir.join(".git"), "gitdir:   \r\n").unwrap();
        assert_eq!(resolve_git_dir(dir.path()), None);

        // 2. 存在しないリンク先（リンク切れ）は None を返す
        std::fs::write(dir.join(".git"), "gitdir: missing_git_dir\n").unwrap();
        assert_eq!(resolve_git_dir(dir.path()), None);

        // 3. UTF-8 BOM 付きで実在ディレクトリを指す gitdir: を正しく解決する
        let actual_git = dir.join("real_gitdir");
        std::fs::create_dir_all(&actual_git).unwrap();
        std::fs::write(dir.join(".git"), "\u{feff}gitdir: real_gitdir\n").unwrap();
        assert_eq!(resolve_git_dir(dir.path()), Some(actual_git));
    }
}
