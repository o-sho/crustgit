//! 一時ファイルのパス検証・サニタイズ・クリーンアップ管理モジュール。
//!
//! `%TEMP%\crustgit\diff_tmp\`、`%TEMP%\crustgit\merge_tmp\`、`%TEMP%\crustgit_export\`、
//! Reword 用 `edit_msg_*.txt`、Sparse Checkout 用 `crustgit_sparse_paths_*.txt` を安全に管理します。
//! 注意: `%TEMP%\crustgit\crustgit.log` は運用ログのため削除対象から除外します。

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

/// 外部 Diff 用の一時ディレクトリ (`%TEMP%\crustgit\diff_tmp`) を返します。
pub fn diff_tmp_dir() -> PathBuf {
    std::env::temp_dir().join("crustgit").join("diff_tmp")
}

/// 外部 Merge 用の一時ディレクトリ (`%TEMP%\crustgit\merge_tmp`) を返します。
pub fn merge_tmp_dir() -> PathBuf {
    std::env::temp_dir().join("crustgit").join("merge_tmp")
}

/// Logs Export 用のルートディレクトリ (`%TEMP%\crustgit_export`) を返します。
pub fn export_root_dir() -> PathBuf {
    std::env::temp_dir().join("crustgit_export")
}

/// Reword（コミットメッセージ編集）用の一時ファイルパスを返します。
pub fn edit_msg_temp_path(pid: u32, seq: usize) -> PathBuf {
    std::env::temp_dir()
        .join("crustgit")
        .join(format!("edit_msg_{pid}_{seq}.txt"))
}

/// Sparse Checkout パス一覧受け渡し用の一時ファイルパスを返します。
pub fn sparse_paths_temp_path(pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("crustgit_sparse_paths_{pid}.txt"))
}

/// リポジトリ相対パスにパストラバーサル（`..`）や絶対パス要素が含まれていないか検証します。
///
/// 安全な相対パスであれば正規化済み `PathBuf` を返し、不正な場合はエラーを返します。
pub fn validate_safe_rel_path(rel_path: &str) -> Result<PathBuf, String> {
    if rel_path.is_empty() {
        return Err("Relative path must not be empty".to_string());
    }
    if rel_path.contains('\0') {
        return Err("Relative path must not contain NUL bytes".to_string());
    }
    if rel_path.starts_with('/') || rel_path.starts_with('\\') {
        return Err(format!("Absolute path is not allowed: {rel_path}"));
    }
    let bytes = rel_path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Drive prefix is not allowed: {rel_path}"));
    }

    let mut clean = PathBuf::new();
    for seg in rel_path.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("Invalid path segment '{seg}' in: {rel_path}"));
        }
        clean.push(seg);
    }

    for comp in clean.components() {
        match comp {
            Component::Normal(_) => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir | Component::CurDir => {
                return Err(format!("Unsafe path component in: {rel_path}"));
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err("Relative path resolved to empty".to_string());
    }
    Ok(clean)
}

/// 一時ファイル名向けにファイル名部分を抽出し、危険文字やパストラバーサル要素を無害化します。
pub fn sanitize_temp_file_name(raw_path: &str, fallback: &str) -> String {
    let base = raw_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(fallback);
    let sanitized: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = sanitized.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// 指定ディレクトリ内の古い通常ファイル（`max_age` 以上経過）をベストエフォートで削除します。
pub fn cleanup_old_files_in_dir(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                if let Ok(elapsed) = now.duration_since(modified) {
                    if elapsed >= max_age {
                        let _ = fs::remove_file(&path);
                    }
                }
            }
        }
    }
}

/// CrustGit が `%TEMP%` 配下に作成した一時ファイルを一括削除します。
///
/// `%TEMP%\crustgit\crustgit.log` 等の運用ログは削除対象から除外します。
/// 戻り値は削除に成功したファイル数です。
pub fn clear_all_temp_files() -> Result<usize, String> {
    clear_all_temp_files_in(&std::env::temp_dir())
}

/// 指定した一時ルートディレクトリ配下の CrustGit 一時ファイルを一括削除します（テスト用に分離）。
fn clear_all_temp_files_in(base_temp_dir: &Path) -> Result<usize, String> {
    let mut removed_count = 0usize;

    let crustgit_dir = base_temp_dir.join("crustgit");
    for sub in ["diff_tmp", "merge_tmp"] {
        let dir = crustgit_dir.join(sub);
        removed_count += remove_dir_contents_best_effort(&dir, false);
    }

    let export_dir = base_temp_dir.join("crustgit_export");
    removed_count += remove_dir_contents_best_effort(&export_dir, true);

    // %TEMP%\crustgit\edit_msg_*.txt の残留ファイルのみ削除（crustgit.log は保護）
    if let Ok(entries) = fs::read_dir(&crustgit_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("edit_msg_") && name.ends_with(".txt") && fs::remove_file(&path).is_ok() {
                    removed_count += 1;
                }
            }
        }
    }

    // %TEMP%\crustgit_sparse_paths_*.txt の残留ファイルのみ削除
    if let Ok(entries) = fs::read_dir(base_temp_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("crustgit_sparse_paths_")
                    && name.ends_with(".txt")
                    && fs::remove_file(&path).is_ok()
                {
                    removed_count += 1;
                }
            }
        }
    }

    Ok(removed_count)
}

/// ディレクトリ配下のファイルを再帰的に削除し、削除したファイル数を返します。
fn remove_dir_contents_best_effort(dir: &Path, remove_self: bool) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            count += remove_dir_contents_best_effort(&path, true);
        } else if path.is_file() && fs::remove_file(&path).is_ok() {
            count += 1;
        }
    }
    if remove_self {
        let _ = fs::remove_dir(dir);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn test_validate_safe_rel_path_accepts_normal_paths() {
        assert_eq!(
            validate_safe_rel_path("src/views/logs.rs").unwrap(),
            PathBuf::from("src").join("views").join("logs.rs")
        );
        assert_eq!(
            validate_safe_rel_path("README.md").unwrap(),
            PathBuf::from("README.md")
        );
    }

    #[test]
    fn test_validate_safe_rel_path_rejects_traversal_and_absolute() {
        for bad in [
            "",
            ".",
            "..",
            "../secret.txt",
            "src/../../secret.txt",
            "..\\secret.txt",
            "/etc/passwd",
            "\\Windows\\System32",
            "C:\\Users\\test.txt",
            "D:file.txt",
            "src//file.txt",
            "src/./file.txt",
            "src/file.txt\0.png",
        ] {
            assert!(
                validate_safe_rel_path(bad).is_err(),
                "expected error for unsafe path: {bad:?}"
            );
        }
    }

    #[test]
    fn test_sanitize_temp_file_name() {
        assert_eq!(sanitize_temp_file_name("src/views/logs.rs", "fallback.txt"), "logs.rs");
        assert_eq!(
            sanitize_temp_file_name("..\\..\\evil:name?.txt", "fallback.txt"),
            "evil_name_.txt"
        );
        assert_eq!(sanitize_temp_file_name("..", "fallback.txt"), "fallback.txt");
        assert_eq!(sanitize_temp_file_name("", "fallback.txt"), "fallback.txt");
    }

    #[test]
    fn test_clear_all_temp_files_preserves_log_and_clears_temps() {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "crustgit_temp_files_test_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&root);

        let crustgit_dir = root.join("crustgit");
        let diff_tmp = crustgit_dir.join("diff_tmp");
        let merge_tmp = crustgit_dir.join("merge_tmp");
        let export_dir = root.join("crustgit_export").join("abc1234");
        fs::create_dir_all(&diff_tmp).unwrap();
        fs::create_dir_all(&merge_tmp).unwrap();
        fs::create_dir_all(&export_dir).unwrap();

        let log_file = crustgit_dir.join("crustgit.log");
        let edit_msg_name = edit_msg_temp_path(123, 0)
            .file_name()
            .unwrap()
            .to_os_string();
        let sparse_name = sparse_paths_temp_path(123)
            .file_name()
            .unwrap()
            .to_os_string();
        let edit_msg_file = crustgit_dir.join(edit_msg_name);
        let sparse_file = root.join(sparse_name);
        let diff_file = diff_tmp.join("left_1_0_a.rs");
        let merge_file = merge_tmp.join("base_1_0_b.rs");
        let export_file = export_dir.join("secret.txt");

        fs::write(&log_file, b"keep log").unwrap();
        fs::write(&edit_msg_file, b"temp msg").unwrap();
        fs::write(&sparse_file, b"src/").unwrap();
        fs::write(&diff_file, b"diff").unwrap();
        fs::write(&merge_file, b"merge").unwrap();
        fs::write(&export_file, b"export").unwrap();

        let removed = clear_all_temp_files_in(&root).unwrap();
        assert_eq!(removed, 5);
        assert!(log_file.exists(), "crustgit.log must be preserved");
        assert!(!edit_msg_file.exists());
        assert!(!sparse_file.exists());
        assert!(!diff_file.exists());
        assert!(!merge_file.exists());
        assert!(!export_file.exists());

        let _ = fs::remove_dir_all(&root);
    }
}

