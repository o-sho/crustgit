//! Logs 画面のエクスポート処理（フォルダ選択・パス検証・Windows 長大パス対応・同期書き出し）。

use std::collections::HashSet;
use std::path::PathBuf;

use super::ExportSummary;

/// OS ネイティブのフォルダ選択ダイアログを開き、ユーザが選択したフォルダを返します。
pub(super) fn pick_export_folder(initial_dir: &std::path::Path, title: &str) -> Option<PathBuf> {
    #[cfg(not(target_os = "linux"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if initial_dir.exists() {
            dialog = dialog.set_directory(initial_dir);
        }
        dialog.pick_folder()
    }
    #[cfg(target_os = "linux")]
    {
        let initial_str = initial_dir.to_string_lossy();
        let zenity_arg = format!("{}/", initial_str.trim_end_matches('/'));
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title",
                title,
                "--filename",
                &zenity_arg,
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getexistingdirectory", &initial_str, "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        crate::logger::log_line(
            "ERROR",
            "Failed to open folder picker: neither zenity nor kdialog is available",
        );
        None
    }
}

/// Export 時の保存先ファイルパスを決定します。
///
/// 相対パスに `..` や絶対パス要素が含まれる場合はパストラバーサル防止のためエラーを返します。
/// 単一・複数選択にかかわらず、常に `working_dir` からの相対ディレクトリ構造を保持して保存します。
pub(super) fn resolve_export_target_path(
    dest_dir: &std::path::Path,
    rel_path: &str,
) -> Result<PathBuf, String> {
    let safe_rel = crate::temp_files::validate_safe_rel_path(rel_path)?;
    Ok(dest_dir.join(safe_rel))
}

/// Windows ファイルシステムにおける予約デバイス名・禁止文字・末尾空白/ドット・セグメント長を検証します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn validate_windows_rel_path(rel_path: &std::path::Path) -> Result<(), String> {
    const RESERVED_NAMES: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for comp in rel_path.components() {
        let std::path::Component::Normal(os_seg) = comp else {
            return Err(format!(
                "Invalid path component for Windows: {}",
                rel_path.display()
            ));
        };
        let seg = os_seg.to_string_lossy();
        if seg.encode_utf16().count() > 255 {
            return Err(format!(
                "Path segment exceeds Windows 255-character limit: {seg}"
            ));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "Path segment ends with trailing space or dot (invalid on Windows): '{seg}'"
            ));
        }
        if seg.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        }) {
            return Err(format!(
                "Path segment contains characters forbidden on Windows: '{seg}'"
            ));
        }
        let stem = seg.split('.').next().unwrap_or("");
        if RESERVED_NAMES.iter().any(|r| stem.eq_ignore_ascii_case(r)) {
            return Err(format!(
                "Path segment uses a Windows reserved device name: '{seg}'"
            ));
        }
    }
    Ok(())
}

/// 絶対パス文字列（`/` または `\` 区切り）を Windows 拡張長パス（`\\?\...` / `\\?\UNC\...`）形式へ変換します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn format_windows_long_path_str(abs_path: &str) -> String {
    let normalized = abs_path.replace('/', "\\");
    if normalized.starts_with(r"\\?\") {
        return normalized;
    }
    if let Some(unc_tail) = normalized.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc_tail}")
    } else {
        format!(r"\\?\{normalized}")
    }
}

/// Windows 上で `MAX_PATH` (260文字) 制限を回避するため、必要に応じて絶対化・`\\?\` プレフィックス付与を行います。
#[cfg(target_os = "windows")]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let clean = crate::git::command::strip_unc_prefix(&abs);
    PathBuf::from(format_windows_long_path_str(&clean.to_string_lossy()))
}

#[cfg(not(target_os = "windows"))]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    path.to_path_buf()
}

/// Export 時の I/O エラー（`MAX_PATH`・共有違反・アクセス拒否・容量不足など）を判別して詳細メッセージを整形します。
pub(super) fn format_export_io_error_detail(
    display_path: &std::path::Path,
    action: &str,
    raw_os_error: Option<i32>,
    kind: std::io::ErrorKind,
    err_display: &str,
) -> String {
    let path_str = display_path.display().to_string();
    let path_char_len = path_str.encode_utf16().count();
    match raw_os_error {
        Some(206) => format!(
            "Path exceeds Windows MAX_PATH (260 chars) or filename length limit (255 chars) while attempting to {action} {path_str}: {err_display}"
        ),
        Some(3) | Some(123) if path_char_len >= 248 => format!(
            "Path may exceed Windows MAX_PATH (260 chars) limit (length={path_char_len}) while attempting to {action} {path_str}; try choosing a shallower destination folder: {err_display}"
        ),
        Some(32) | Some(33) => {
            format!("File is in use or locked by another process ({path_str}): {err_display}")
        }
        Some(112) | Some(39) => format!("Insufficient disk space at {path_str}: {err_display}"),
        Some(19) => format!("Destination drive is write-protected ({path_str}): {err_display}"),
        Some(5) => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ if kind == std::io::ErrorKind::PermissionDenied => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ => format!("Failed to {action} {path_str}: {err_display}"),
    }
}

fn format_export_io_error(
    display_path: &std::path::Path,
    action: &str,
    err: &std::io::Error,
) -> String {
    format_export_io_error_detail(
        display_path,
        action,
        err.raw_os_error(),
        err.kind(),
        &err.to_string(),
    )
}

/// 指定コミットから選択ファイルをエクスポート先ディレクトリへ書き出します（バックグラウンド実行用）。
pub(super) fn export_commit_files_sync(
    working_dir: &std::path::Path,
    full_hash: &str,
    dest_dir: &std::path::Path,
    paths: &[String],
) -> Result<ExportSummary, String> {
    let mut exported_count = 0usize;
    let mut failed_count = 0usize;
    let mut first_error: Option<String> = None;
    let mut seen_paths_ci: HashSet<String> = HashSet::new();

    let mut record_error = |rel: &str, err: String| {
        failed_count += 1;
        if first_error.is_none() {
            first_error = Some(format!("{rel}: {err}"));
        }
    };

    let clean_dest_dir = crate::git::command::strip_unc_prefix(dest_dir);

    let mut batch: Option<(
        std::process::Child,
        std::process::ChildStdin,
        std::io::BufReader<std::process::ChildStdout>,
    )> = None;
    let mut header_line = String::new();

    for rel in paths {
        let target_path = match resolve_export_target_path(&clean_dest_dir, rel) {
            Ok(p) => p,
            Err(e) => {
                record_error(rel, e);
                continue;
            }
        };

        #[cfg(target_os = "windows")]
        {
            if let Ok(safe_rel) = crate::temp_files::validate_safe_rel_path(rel)
                && let Err(e) = validate_windows_rel_path(&safe_rel)
            {
                record_error(rel, e);
                continue;
            }
            let normalized_ci = rel.replace('\\', "/").to_lowercase();
            if !seen_paths_ci.insert(normalized_ci) {
                record_error(
                    rel,
                    format!(
                        "Case-insensitive path collision on Windows (would overwrite earlier exported file): {rel}"
                    ),
                );
                continue;
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = &mut seen_paths_ci;
        }

        use std::io::{BufRead, Read, Write};
        use std::process::Stdio;

        if batch.is_none() {
            let mut child = match crate::git::repo::GitRepo::new(working_dir)
                .command(false)
                .args(["cat-file", "--batch"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    record_error(rel, format!("Failed to run git cat-file --batch: {e}"));
                    break;
                }
            };
            let Some(stdin) = child.stdin.take() else {
                let _ = child.wait();
                record_error(
                    rel,
                    "Failed to open stdin for git cat-file --batch".to_string(),
                );
                break;
            };
            let Some(stdout) = child.stdout.take() else {
                drop(stdin);
                let _ = child.wait();
                record_error(
                    rel,
                    "Failed to open stdout for git cat-file --batch".to_string(),
                );
                break;
            };
            batch = Some((child, stdin, std::io::BufReader::new(stdout)));
        }

        if rel.contains(['\n', '\r']) {
            record_error(
                rel,
                format!("Invalid path containing newline characters: {rel:?}"),
            );
            continue;
        }

        let Some((_, stdin, reader)) = batch.as_mut() else {
            record_error(
                rel,
                "git cat-file --batch process is not initialized".to_string(),
            );
            break;
        };
        if let Err(e) = writeln!(stdin, "{full_hash}:{rel}").and_then(|()| stdin.flush()) {
            record_error(rel, format!("Failed to write to git cat-file --batch: {e}"));
            break;
        }

        header_line.clear();
        let bytes_read = match reader.read_line(&mut header_line) {
            Ok(n) => n,
            Err(e) => {
                record_error(
                    rel,
                    format!("Failed to read header from git cat-file --batch: {e}"),
                );
                break;
            }
        };
        if bytes_read == 0 {
            record_error(rel, "Unexpected EOF from git cat-file --batch".to_string());
            break;
        }

        let header = header_line.trim_end_matches(&['\r', '\n'][..]);
        if header.ends_with(" missing") {
            record_error(
                rel,
                format!("Object not found in commit: {full_hash}:{rel}"),
            );
            continue;
        }

        let mut parts = header.split(' ');
        let (Some(_oid), Some(obj_type), Some(size_str), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            record_error(
                rel,
                format!("Malformed git cat-file --batch header: {header}"),
            );
            break;
        };

        let size = match size_str.parse::<u64>() {
            Ok(s) => s,
            Err(e) => {
                record_error(
                    rel,
                    format!("Invalid object size '{size_str}' in git cat-file --batch header: {e}"),
                );
                break;
            }
        };

        let discard_body_and_terminator = |reader: &mut std::io::BufReader<
            std::process::ChildStdout,
        >,
                                           size: u64,
                                           rel: &str,
                                           record_error: &mut dyn FnMut(&str, String)|
         -> bool {
            if let Err(e) = std::io::copy(&mut reader.by_ref().take(size), &mut std::io::sink()) {
                record_error(
                    rel,
                    format!("Failed to read object body from git cat-file --batch: {e}"),
                );
                return false;
            }
            let mut terminator = [0u8; 1];
            if let Err(e) = reader.read_exact(&mut terminator) {
                record_error(
                    rel,
                    format!("Failed to read object terminator from git cat-file --batch: {e}"),
                );
                return false;
            }
            true
        };

        if obj_type != "blob" {
            if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                break;
            }
            record_error(
                rel,
                format!("Unexpected git object type '{obj_type}' for {rel}"),
            );
            continue;
        }

        let fs_target_path = to_windows_fs_path(&target_path);
        if let Some(parent) = target_path.parent() {
            let fs_parent = fs_target_path.parent().unwrap_or(parent);
            if let Err(e) = std::fs::create_dir_all(fs_parent) {
                record_error(rel, format_export_io_error(parent, "create directory", &e));
                if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                    break;
                }
                continue;
            }
        }

        let mut out_file = match std::fs::File::create(&fs_target_path) {
            Ok(f) => f,
            Err(e) => {
                record_error(rel, format_export_io_error(&target_path, "write", &e));
                if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                    break;
                }
                continue;
            }
        };

        match std::io::copy(&mut reader.by_ref().take(size), &mut out_file) {
            Ok(copied) if copied == size => {}
            Ok(copied) => {
                drop(out_file);
                let _ = std::fs::remove_file(&fs_target_path);
                record_error(
                    rel,
                    format!(
                        "Truncated object body from git cat-file --batch for {rel}: expected {size} bytes, got {copied}"
                    ),
                );
                break;
            }
            Err(e) => {
                drop(out_file);
                let _ = std::fs::remove_file(&fs_target_path);
                record_error(rel, format!("Failed to write object body for {rel}: {e}"));
                break;
            }
        }
        let mut terminator = [0u8; 1];
        if let Err(e) = reader.read_exact(&mut terminator) {
            record_error(
                rel,
                format!("Failed to read object terminator from git cat-file --batch: {e}"),
            );
            break;
        }

        exported_count += 1;
    }

    if let Some((mut child, stdin, _reader)) = batch {
        drop(stdin);
        let _ = child.wait();
    }

    if exported_count == 0 && failed_count > 0 {
        let detail = first_error.unwrap_or_else(|| "Unknown error".to_string());
        return Err(format!(
            "Failed to export {failed_count} file(s).\nFirst error: {detail}"
        ));
    }

    Ok(ExportSummary {
        dest_dir: clean_dest_dir,
        exported_count,
        failed_count,
        first_error,
    })
}
