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
            Component::Prefix(_)
            | Component::RootDir
            | Component::ParentDir
            | Component::CurDir => {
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
    let base = raw_path.rsplit(['/', '\\']).next().unwrap_or(fallback);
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

/// Windows `MAX_PATH` (260) に対して余裕を持たせた安全な一時ファイルフルパス上限（UTF-16 コード単位）。
pub const MAX_SAFE_TEMP_PATH_UNITS: usize = 240;

/// 文字列の UTF-16 コード単位数を返します（Windows `MAX_PATH` 計測基準）。
fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// UTF-8 文字列を UTF-16 コード単位数 `max_units` 以下に収まる最大の文字境界で切り詰めます。
fn truncate_to_utf16_units(s: &str, max_units: usize) -> &str {
    let mut units = 0usize;
    let mut end_byte = 0usize;
    for (idx, ch) in s.char_indices() {
        let ch_units = ch.len_utf16();
        if units + ch_units > max_units {
            break;
        }
        units += ch_units;
        end_byte = idx + ch.len_utf8();
    }
    &s[..end_byte]
}

/// サニタイズ済みファイル名を `(stem, ext)` に分割します。
fn split_sanitized_stem_and_ext(raw_path: &str, fallback_stem: &str) -> (String, Option<String>) {
    let sanitized = sanitize_temp_file_name(raw_path, fallback_stem);
    let p = Path::new(&sanitized);
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_stem)
        .to_string();
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .map(ToString::to_string);
    (stem, ext)
}

/// 外部 Diff 用の一時ファイルパスを、ファイル名先頭配置かつ `MAX_PATH` 安全上限内で構築します。
///
/// 形式: `{stem}_{side}_{pid}_{seq}[.{ext}]`
/// `tmp_dir` を含むフルパスが `MAX_SAFE_TEMP_PATH_UNITS` (240) を超えないよう `stem` を切り詰めます。
pub fn build_bounded_diff_temp_path(
    tmp_dir: &Path,
    raw_path: &str,
    side: &str,
    pid: u32,
    seq: usize,
    fallback_stem: &str,
) -> PathBuf {
    let (stem, ext) = split_sanitized_stem_and_ext(raw_path, fallback_stem);
    let dir_units = utf16_len(&tmp_dir.to_string_lossy()) + 1;
    let side_suffix = format!("_{side}_{pid}_{seq}");
    let side_suffix_units = utf16_len(&side_suffix);
    let remaining = MAX_SAFE_TEMP_PATH_UNITS.saturating_sub(dir_units + side_suffix_units);

    if remaining == 0 {
        return fallback_diff_temp_path(tmp_dir, side, pid, seq);
    }

    if let Some(ref e) = ext {
        let dot_ext_units = 1 + utf16_len(e);
        if dot_ext_units < remaining && utf16_len(e) <= 32 {
            let stem_budget = remaining - dot_ext_units;
            let truncated_stem = truncate_to_utf16_units(&stem, stem_budget).trim_end_matches('.');
            let final_stem = if truncated_stem.is_empty() {
                truncate_to_utf16_units(fallback_stem, stem_budget)
            } else {
                truncated_stem
            };
            if !final_stem.is_empty() {
                return tmp_dir.join(format!("{final_stem}{side_suffix}.{e}"));
            }
            return tmp_dir.join(format!("{side}_{pid}_{seq}.{e}"));
        }
    }

    let truncated_stem = truncate_to_utf16_units(&stem, remaining).trim_end_matches('.');
    if truncated_stem.is_empty() {
        tmp_dir.join(format!("{side}_{pid}_{seq}"))
    } else {
        tmp_dir.join(format!("{truncated_stem}{side_suffix}"))
    }
}

/// Primary の一時ファイル書き込みが失敗した際に使用する最短のフォールバックパスを返します。
pub fn fallback_diff_temp_path(tmp_dir: &Path, side: &str, pid: u32, seq: usize) -> PathBuf {
    tmp_dir.join(format!("{side}_{pid}_{seq}.tmp"))
}

/// 外部 Diff / Merge 用の一時ファイルを書き込み、読み取り専用属性を付与します。
///
/// Primary パス（ファイル名先頭 + `MAX_PATH` 制限内）で失敗した場合は最短フォールバック名で1回リトライします。
pub fn write_bounded_readonly_temp_file(
    tmp_dir: &Path,
    raw_rel_path: &str,
    side: &str,
    pid: u32,
    seq: usize,
    fallback_stem: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let primary =
        build_bounded_diff_temp_path(tmp_dir, raw_rel_path, side, pid, seq, fallback_stem);
    let written = match fs::write(&primary, bytes) {
        Ok(()) => primary,
        Err(primary_err) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Primary temp file write failed ({}): {primary_err}; retrying with fallback name",
                    primary.display()
                ),
            );
            let fallback = fallback_diff_temp_path(tmp_dir, side, pid, seq);
            fs::write(&fallback, bytes)
                .map(|()| fallback.clone())
                .map_err(|fallback_err| {
                    format!(
                        "Failed to write temp file ({}) and fallback ({}): {primary_err} / {fallback_err}",
                        primary.display(),
                        fallback.display()
                    )
                })?
        }
    };

    match fs::metadata(&written) {
        Ok(meta) => {
            let mut perms = meta.permissions();
            perms.set_readonly(true);
            if let Err(e) = fs::set_permissions(&written, perms) {
                crate::logger::log_line(
                    "WARN",
                    &format!(
                        "Failed to set readonly on temp file ({}): {e}",
                        written.display()
                    ),
                );
            }
        }
        Err(e) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Failed to read metadata for temp file ({}): {e}",
                    written.display()
                ),
            );
        }
    }

    Ok(written)
}

/// 指定ファイルを削除します。Windows 等で読み取り専用属性により削除に失敗した場合は、
/// `readonly` を解除してから1回リトライします。
pub fn remove_file_force(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if let Ok(meta) = fs::symlink_metadata(path) {
                if meta.file_type().is_symlink() {
                    return Err(first_err);
                }
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    if fs::set_permissions(path, perms).is_ok() {
                        return fs::remove_file(path);
                    }
                }
            }
            Err(first_err)
        }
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
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        if let Ok(modified) = meta.modified()
            && let Ok(elapsed) = now.duration_since(modified)
            && elapsed >= max_age
        {
            let _ = remove_file_force(&path);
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
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.starts_with("edit_msg_")
                && name.ends_with(".txt")
                && fs::remove_file(&path).is_ok()
            {
                removed_count += 1;
            }
        }
    }

    // %TEMP%\crustgit_sparse_paths_*.txt の残留ファイルのみ削除
    if let Ok(entries) = fs::read_dir(base_temp_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && name.starts_with("crustgit_sparse_paths_")
                && name.ends_with(".txt")
                && fs::remove_file(&path).is_ok()
            {
                removed_count += 1;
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
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            // シンボリックリンク／Windows ジャンクションは追跡せずリンク自体のみ削除する。
            if fs::remove_file(&path).is_ok() || fs::remove_dir(&path).is_ok() {
                count += 1;
            }
        } else if file_type.is_dir() {
            count += remove_dir_contents_best_effort(&path, true);
        } else if file_type.is_file() && remove_file_force(&path).is_ok() {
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
    use crate::test_support::TestTempDir;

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
        assert_eq!(
            sanitize_temp_file_name("src/views/logs.rs", "fallback.txt"),
            "logs.rs"
        );
        assert_eq!(
            sanitize_temp_file_name("..\\..\\evil:name?.txt", "fallback.txt"),
            "evil_name_.txt"
        );
        assert_eq!(
            sanitize_temp_file_name("..", "fallback.txt"),
            "fallback.txt"
        );
        assert_eq!(sanitize_temp_file_name("", "fallback.txt"), "fallback.txt");
    }

    #[test]
    fn test_clear_all_temp_files_preserves_log_and_clears_temps() {
        let root = TestTempDir::new("crustgit_temp_files_test");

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
    }

    #[test]
    fn test_build_bounded_diff_temp_path_normal_and_dotfiles() {
        let dir = Path::new("/tmp/crustgit/diff_tmp");
        assert_eq!(
            build_bounded_diff_temp_path(dir, "src/views/diff_view.rs", "left", 123, 0, "left"),
            dir.join("diff_view_left_123_0.rs")
        );
        assert_eq!(
            build_bounded_diff_temp_path(dir, ".gitignore", "right", 123, 1, "right"),
            dir.join(".gitignore_right_123_1")
        );
        assert_eq!(
            build_bounded_diff_temp_path(dir, "archive.tar.gz", "left", 123, 2, "left"),
            dir.join("archive.tar_left_123_2.gz")
        );
    }

    #[test]
    fn test_build_bounded_diff_temp_path_respects_max_path_and_utf8_boundaries() {
        let dir = Path::new("C:\\Users\\example\\AppData\\Local\\Temp\\crustgit\\diff_tmp");
        let long_ascii = format!("dir/{}.rs", "a".repeat(300));
        let p_ascii = build_bounded_diff_temp_path(dir, &long_ascii, "left", 99999, 42, "left");
        let p_ascii_units = utf16_len(&p_ascii.to_string_lossy());
        assert!(
            p_ascii_units <= MAX_SAFE_TEMP_PATH_UNITS,
            "expected <= {MAX_SAFE_TEMP_PATH_UNITS}, got {p_ascii_units}: {}",
            p_ascii.display()
        );
        assert_eq!(p_ascii.extension().and_then(|e| e.to_str()), Some("rs"));

        let long_jp = format!("フォルダ/{}.txt", "あ".repeat(200));
        let p_jp = build_bounded_diff_temp_path(dir, &long_jp, "right", 99999, 43, "right");
        let p_jp_units = utf16_len(&p_jp.to_string_lossy());
        assert!(
            p_jp_units <= MAX_SAFE_TEMP_PATH_UNITS,
            "expected <= {MAX_SAFE_TEMP_PATH_UNITS}, got {p_jp_units}: {}",
            p_jp.display()
        );
        assert_eq!(p_jp.extension().and_then(|e| e.to_str()), Some("txt"));
    }

    #[test]
    fn test_build_bounded_diff_temp_path_extreme_dir_falls_back_safely() {
        let huge_dir = PathBuf::from("C:\\").join("x".repeat(250));
        let p = build_bounded_diff_temp_path(&huge_dir, "file.rs", "left", 1, 0, "left");
        assert_eq!(p, huge_dir.join("left_1_0.tmp"));
    }

    #[test]
    fn test_clear_all_temp_files_removes_readonly_files() {
        let root = TestTempDir::new("crustgit_temp_files_ro_clear");

        let diff_tmp = root.join("crustgit").join("diff_tmp");
        fs::create_dir_all(&diff_tmp).unwrap();
        let ro_file = diff_tmp.join("left_1_0_ro.rs");
        fs::write(&ro_file, b"readonly diff").unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        let removed = clear_all_temp_files_in(&root).unwrap();
        assert_eq!(removed, 1);
        assert!(!ro_file.exists());
    }

    #[test]
    fn test_cleanup_old_files_in_dir_removes_readonly_files() {
        let dir = TestTempDir::new("crustgit_temp_files_ro_old");

        let ro_file = dir.join("old_ro.rs");
        fs::write(&ro_file, b"old readonly").unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        cleanup_old_files_in_dir(&dir, Duration::ZERO);
        assert!(!ro_file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn test_symlinks_are_not_followed_or_targets_modified() {
        use std::os::unix::fs::symlink;

        let root = TestTempDir::new("crustgit_temp_files_symlink_root");
        let outside = TestTempDir::new("crustgit_temp_files_symlink_outside");

        // 外部ファイル（readonly）と外部ディレクトリを作成
        let outside_file = outside.join("secret.txt");
        fs::write(&outside_file, b"do not touch").unwrap();
        let mut perms = fs::metadata(&outside_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&outside_file, perms).unwrap();

        let outside_dir = outside.join("secret_dir");
        fs::create_dir_all(&outside_dir).unwrap();
        let outside_dir_file = outside_dir.join("inner.txt");
        fs::write(&outside_dir_file, b"do not delete").unwrap();

        // 1. remove_file_force: リンク削除時に外部ファイルの readonly を変更しない
        let direct_link = root.join("direct_link.txt");
        symlink(&outside_file, &direct_link).unwrap();
        remove_file_force(&direct_link).unwrap();
        assert!(!fs::symlink_metadata(&direct_link).is_ok());
        assert!(outside_file.exists());
        assert!(
            fs::metadata(&outside_file)
                .unwrap()
                .permissions()
                .readonly()
        );

        // 2. cleanup_old_files_in_dir: シンボリックリンクはスキップし、リンク先も保持
        let old_dir = root.join("old_dir");
        fs::create_dir_all(&old_dir).unwrap();
        let old_link = old_dir.join("link_to_secret.txt");
        symlink(&outside_file, &old_link).unwrap();
        cleanup_old_files_in_dir(&old_dir, Duration::ZERO);
        assert!(fs::symlink_metadata(&old_link).is_ok());
        assert!(outside_file.exists());
        assert!(
            fs::metadata(&outside_file)
                .unwrap()
                .permissions()
                .readonly()
        );

        // 3. clear_all_temp_files_in: ファイル/ディレクトリ symlink を追跡しない
        let crustgit_dir = root.join("crustgit");
        let diff_tmp = crustgit_dir.join("diff_tmp");
        fs::create_dir_all(&diff_tmp).unwrap();

        let diff_file_link = diff_tmp.join("left_1_0_link.txt");
        let diff_dir_link = diff_tmp.join("linked_dir");
        let edit_msg_link = crustgit_dir.join("edit_msg_999_0.txt");
        let sparse_link = root.join("crustgit_sparse_paths_999.txt");
        symlink(&outside_file, &diff_file_link).unwrap();
        symlink(&outside_dir, &diff_dir_link).unwrap();
        symlink(&outside_file, &edit_msg_link).unwrap();
        symlink(&outside_file, &sparse_link).unwrap();

        let removed = clear_all_temp_files_in(&root).unwrap();
        // diff_tmp 内の2リンクのみ削除され、edit_msg / sparse のリンクはスキップされる
        assert_eq!(removed, 2);
        assert!(fs::symlink_metadata(&diff_file_link).is_err());
        assert!(fs::symlink_metadata(&diff_dir_link).is_err());
        assert!(fs::symlink_metadata(&edit_msg_link).is_ok());
        assert!(fs::symlink_metadata(&sparse_link).is_ok());

        // 外部ファイル・ディレクトリおよび readonly 属性がすべて保持されていること
        assert!(outside_file.exists());
        assert!(
            fs::metadata(&outside_file)
                .unwrap()
                .permissions()
                .readonly()
        );
        assert!(outside_dir.exists());
        assert!(outside_dir_file.exists());
    }
}
