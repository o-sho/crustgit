//! Git コマンド実行およびストリーミング出力処理モジュール。
//!
//! `std::process::Command` による `git.exe` 実行、文字化け防止の環境変数設定、
//! `mpsc` チャネル経由のリアルタイム標準出力/標準エラー出力ストリーミング、および ANSI エスケープシーケンスの解析を行います。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::thread;

use iced::futures::channel::mpsc::UnboundedSender;
use iced::Color;

use crate::logger;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(target_os = "windows")]
const GIT_EXE_NAME: &str = "git.exe";
#[cfg(not(target_os = "windows"))]
const GIT_EXE_NAME: &str = "git";

static GIT_EXECUTABLE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Windows 標準インストール先や OS 既定パスから `git` 実行ファイルの候補パス一覧を生成します。
fn default_git_install_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(env_key) {
                let base = PathBuf::from(pf);
                candidates.push(base.join(r"Git\cmd\git.exe"));
                candidates.push(base.join(r"Git\bin\git.exe"));
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local);
            candidates.push(base.join(r"Programs\Git\cmd\git.exe"));
            candidates.push(base.join(r"Programs\Git\bin\git.exe"));
        }
        candidates
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            PathBuf::from("/usr/bin/git"),
            PathBuf::from("/usr/local/bin/git"),
        ]
    }
}

/// 指定した `PATH` 文字列と標準インストール先候補から、安全な `git` 実行ファイルの絶対パスを解決します。
///
/// Binary Planting / Untrusted Search Path 対策として、`PATH` 内の空要素・`.`・`..`・相対パスは除外します。
fn resolve_git_executable_from(
    path_var: Option<&std::ffi::OsStr>,
    standard_candidates: &[PathBuf],
    exe_name: &str,
) -> Option<PathBuf> {
    if let Some(pv) = path_var {
        for dir in std::env::split_paths(pv) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for candidate in standard_candidates {
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate.clone());
        }
    }

    None
}

/// 正規の `git` 実行ファイル絶対パスを解決してキャッシュし、参照を返します。
///
/// 初回呼び出し時に `PATH`（`.` や相対パスを除外）および標準インストール先から探索し、
/// 以降の呼び出しでは起動中のカレントディレクトリ変更に影響されない固定パスを返します。
pub fn resolve_git_executable() -> Option<&'static Path> {
    GIT_EXECUTABLE
        .get_or_init(|| {
            let path_var = std::env::var_os("PATH");
            let std_candidates = default_git_install_candidates();
            resolve_git_executable_from(path_var.as_deref(), &std_candidates, GIT_EXE_NAME)
        })
        .as_deref()
}

/// 解決済みの `git` 実行ファイル絶対パスで `Command` を生成します（Windows では `CREATE_NO_WINDOW` 付与）。
///
/// 解決に失敗した場合でも `"git"` へのフォールバック（カレントディレクトリや未検証パスの探索）は行いません。
pub fn new_bare_git_command() -> Command {
    let program = resolve_git_executable()
        .map(|p| p.as_os_str())
        .unwrap_or_default();
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[derive(Debug, Clone)]
pub enum GitStreamEvent {
    AppendLine(String),
    ReplaceLastLine(String),
    Finished { exit_code: i32, has_warning: bool },
    SpawnError(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnsiSpan {
    pub text: String,
    pub color: Option<Color>,
    pub bold: bool,
}

/// `\\?\` プレフィックスを除去したパスを返します（MSYS2ベースのGitが解釈できないため）。
pub fn strip_unc_prefix(path: &Path) -> std::path::PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// 指定した作業ディレクトリで構成済みの Git コマンドを生成します。
pub fn new_git_command(working_dir: &Path, force_color: bool) -> Command {
    let clean_dir = strip_unc_prefix(working_dir);
    let mut cmd = new_bare_git_command();
    cmd.current_dir(&clean_dir);
    cmd.arg("-c").arg("core.quotepath=false");
    if force_color {
        cmd.arg("-c").arg("color.ui=always");
    } else {
        cmd.arg("-c").arg("color.ui=false");
    }
    apply_common_git_env(&mut cmd, force_color);
    cmd
}

/// 共通の Git 環境変数（`CREATE_NO_WINDOW`, `LC_ALL=C.UTF-8`, `GIT_ASKPASS`等）を適用します。
pub fn apply_common_git_env(cmd: &mut Command, _force_color: bool) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.env("LC_ALL", "C.UTF-8");
    cmd.env("GIT_EDITOR", ":");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env("SSH_ASKPASS_REQUIRE", "force");
    cmd.env("CRUSTGIT_ASKPASS", "1");

    if let Ok(exe) = std::env::current_exe() {
        cmd.env("GIT_ASKPASS", &exe);
        cmd.env("SSH_ASKPASS", &exe);
    }
}

/// `git --version` を実行してシステム Git のバージョン文字列を取得します。
pub fn get_git_version() -> String {
    let Some(git_exe) = resolve_git_executable() else {
        return "git not found (git executable not found in trusted paths)".to_string();
    };
    let mut cmd = Command::new(git_exe);
    cmd.arg("--version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
        Ok(out) => format!(
            "git error ({}): {}",
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("git not found ({e})"),
    }
}

/// 複数の Git コマンドを順番に非同期実行し（先頭コマンドへ `stdin_data` を供給可能）、出力をストリーミング配信します。
pub fn spawn_streaming_git_sequence_with_stdin(
    working_dir: &Path,
    commands: Vec<Vec<String>>,
    stdin_data: Option<String>,
    tx: UnboundedSender<GitStreamEvent>,
) {
    let working_dir_owned = working_dir.to_path_buf();

    thread::spawn(move || {
        let mut any_warning = false;
        let total = commands.len();
        let mut stdin_opt = stdin_data;

        for (idx, args) in commands.into_iter().enumerate() {
            let cmd_str = format!("git {}", args.join(" "));
            let masked_cmd = logger::mask_url_credentials(&cmd_str);
            logger::log_line("EXEC", &format!("cwd={:?} cmd={masked_cmd}", working_dir_owned));
            let _ = tx.unbounded_send(GitStreamEvent::AppendLine(format!("> {masked_cmd}")));

            let current_stdin = stdin_opt.take();
            let mut cmd = new_git_command(&working_dir_owned, true);
            cmd.args(&args)
                .stdin(if current_stdin.is_some() {
                    Stdio::piped()
                } else {
                    Stdio::null()
                })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let msg = logger::mask_url_credentials(&format!(
                        "Failed to execute git in {}: {e}",
                        working_dir_owned.display()
                    ));
                    logger::log_line("ERROR", &msg);
                    let _ = tx.unbounded_send(GitStreamEvent::SpawnError(msg));
                    return;
                }
            };

            if let Some(data) = current_stdin {
                if let Some(mut child_stdin) = child.stdin.take() {
                    thread::spawn(move || {
                        use std::io::Write;
                        let _ = child_stdin.write_all(data.as_bytes());
                    });
                }
            }

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            let tx_out = tx.clone();
            let h_out = stdout.map(|r| thread::spawn(move || pump_stream(r, tx_out)));

            let tx_err = tx.clone();
            let h_err = stderr.map(|r| thread::spawn(move || pump_stream(r, tx_err)));

            if let Some(h) = h_out {
                if let Ok(w) = h.join() {
                    any_warning |= w;
                }
            }
            if let Some(h) = h_err {
                if let Ok(w) = h.join() {
                    any_warning |= w;
                }
            }

            let exit_code = match child.wait() {
                Ok(status) => status.code().unwrap_or(-1),
                Err(_) => -1,
            };

            logger::log_line("DONE", &format!("cmd=`{masked_cmd}` exit_code={exit_code}"));

            if exit_code != 0 || idx + 1 == total {
                let _ = tx.unbounded_send(GitStreamEvent::Finished {
                    exit_code,
                    has_warning: any_warning,
                });
                return;
            }
        }
    });
}

/// `working_dir` から `.git` ディレクトリ（`.git` ファイルの場合は `gitdir:` 先）を解決する。
pub fn resolve_git_dir(working_dir: &Path) -> Option<std::path::PathBuf> {
    let dot_git = working_dir.join(".git");
    let meta = std::fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    if meta.is_file() {
        let content = std::fs::read_to_string(&dot_git).ok()?;
        for line in content.lines() {
            if let Some(rest) = line.trim().strip_prefix("gitdir:") {
                let p = Path::new(rest.trim());
                return Some(if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    working_dir.join(p)
                });
            }
        }
    }
    None
}

/// `index.lock` ファイルが存在する場合、そのパスを返します。
pub fn index_lock_path(working_dir: &Path) -> Option<std::path::PathBuf> {
    let lock = resolve_git_dir(working_dir)?.join("index.lock");
    if lock.exists() {
        Some(lock)
    } else {
        None
    }
}

/// 作業ディレクトリに未コミットの変更が存在するかを返します。
pub fn has_uncommitted_changes(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["status", "--porcelain", "-z"])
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

fn pump_stream<R: Read>(mut reader: R, tx: UnboundedSender<GitStreamEvent>) -> bool {
    let mut has_warning = false;
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    let mut pending_cr = false;

    loop {
        match reader.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                let b = byte[0];
                if b == b'\n' || b == b'\r' {
                    let line = decode_stream_line(&buf);
                    let lower = line.to_ascii_lowercase();
                    if lower.contains("warning:") || lower.contains("hint:") {
                        has_warning = true;
                    }
                    let ev = if pending_cr {
                        GitStreamEvent::ReplaceLastLine(line)
                    } else {
                        GitStreamEvent::AppendLine(line)
                    };
                    let _ = tx.unbounded_send(ev);
                    buf.clear();
                    pending_cr = b == b'\r';
                } else {
                    buf.push(b);
                }
            }
            Err(_) => break,
        }
    }

    if !buf.is_empty() {
        let line = decode_stream_line(&buf);
        let ev = if pending_cr {
            GitStreamEvent::ReplaceLastLine(line)
        } else {
            GitStreamEvent::AppendLine(line)
        };
        let _ = tx.unbounded_send(ev);
    }

    has_warning
}

/// ストリームから受信した1行分のバイト列をデコードします。
/// まず UTF-8 として検証し、無効なバイト列が含まれる場合のみ CP932 (`SHIFT_JIS`) でデコードします。
/// ANSI エスケープシーケンス（`\x1b`）は保持したまま、`\t` を半角スペース 4 つに展開し、
/// `\x1b` 以外の制御文字を除去します。
fn decode_stream_line(bytes: &[u8]) -> String {
    let decoded = decode_git_output(bytes);
    let mut out = String::with_capacity(decoded.len());
    for ch in decoded.chars() {
        if ch == '\t' {
            out.push_str("    ");
        } else if ch.is_control() && ch != '\x1b' {
            continue;
        } else {
            out.push(ch);
        }
    }
    logger::mask_url_credentials(&out)
}

/// Git のコマンド出力（`stdout` / `stderr`）バイト列をデコードします。
/// まず UTF-8 として検証し、無効なバイト列が含まれる場合のみ CP932 (`SHIFT_JIS`) でフォールバックデコードします。
pub fn decode_git_output(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::SHIFT_JIS.decode(bytes).0.into_owned(),
    }
}

/// Git コマンドが非 0 終了した際のエラーメッセージを整形します。
///
/// `stderr` が空であれば `stdout` へフォールバックし、それも空であれば
/// 終了コード付きの汎用エラー文言を返します。
pub fn format_git_command_error(output: &std::process::Output, context: &str) -> String {
    format_git_output_error(&output.stderr, &output.stdout, output.status.code(), context)
}

/// UI 表示用テキストをサニタイズします。
///
/// - ANSI エスケープシーケンスを除去
/// - `\r\n` および単独の `\r` を `\n` に正規化
/// - `\t` を半角スペース 4 つ（`"    "`）に展開
/// - `\n` 以外の制御文字（`ch.is_control() && ch != '\n'`）を除去
pub fn sanitize_display_text(input: &str) -> String {
    let no_ansi = strip_ansi(input);
    let normalized_nl = no_ansi.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized_nl.len());
    for ch in normalized_nl.chars() {
        if ch == '\t' {
            out.push_str("    ");
        } else if ch.is_control() && ch != '\n' {
            continue;
        } else {
            out.push(ch);
        }
    }
    logger::mask_url_credentials(&out)
}

/// `stderr` / `stdout` バイト列と終了コードから Git コマンド失敗時のエラーメッセージを整形します。
pub fn format_git_output_error(
    stderr: &[u8],
    stdout: &[u8],
    exit_code: Option<i32>,
    context: &str,
) -> String {
    let err = sanitize_display_text(&decode_git_output(stderr));
    let err_trimmed = err.trim();
    if !err_trimmed.is_empty() {
        return err_trimmed.to_string();
    }
    let out = sanitize_display_text(&decode_git_output(stdout));
    let out_trimmed = out.trim();
    if !out_trimmed.is_empty() {
        return out_trimmed.to_string();
    }
    let fallback = match exit_code {
        Some(code) => format!("{context} failed with exit code {code}"),
        None => format!("{context} failed (terminated by signal)"),
    };
    sanitize_display_text(&fallback)
}


/// ANSI エスケープシーケンスを含む 1 行の文字列をパースし、カラー・スタイル情報付きの `AnsiSpan` リストに分割します。
pub fn parse_ansi_line(input: &str) -> Vec<AnsiSpan> {
    let mut spans = Vec::new();
    let mut current_color: Option<Color> = None;
    let mut bold = false;
    let mut rest = input;

    while let Some(idx) = rest.find("\x1b[") {
        if idx > 0 {
            spans.push(AnsiSpan {
                text: rest[..idx].to_string(),
                color: current_color,
                bold,
            });
        }
        let after_esc = &rest[idx + 2..];
        if let Some(m_idx) = after_esc.find('m') {
            let codes = &after_esc[..m_idx];
            if codes.is_empty() {
                current_color = None;
                bold = false;
            } else {
                for code_str in codes.split(';') {
                    match code_str {
                        "0" | "" => {
                            current_color = None;
                            bold = false;
                        }
                        "1" => bold = true,
                        "22" => bold = false,
                        code => {
                            if let Some(c) = crate::theme::ansi_sgr_color(code) {
                                current_color = Some(c);
                            }
                        }
                    }
                }
            }
            rest = &after_esc[m_idx + 1..];
        } else {
            break;
        }
    }

    if !rest.is_empty() {
        spans.push(AnsiSpan {
            text: rest.to_string(),
            color: current_color,
            bold,
        });
    }

    spans
}

/// 文字列から ANSI エスケープシーケンスを取り除き、プレーンテキストのみを取得します。
pub fn strip_ansi(input: &str) -> String {
    parse_ansi_line(input)
        .into_iter()
        .map(|s| s.text)
        .collect()
}

/// ANSI エスケープが含まれない行に対して、先頭キーワードからフォールバック色を推論します。
pub fn infer_line_fallback_color(line: &str) -> Option<Color> {
    let trimmed = line.trim_start().to_ascii_lowercase();
    if trimmed.starts_with("fatal:") || trimmed.starts_with("error:") {
        Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextError,
        ))
    } else if trimmed.starts_with("warning:") {
        Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextWarning,
        ))
    } else if trimmed.starts_with("hint:") {
        Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextInfo,
        ))
    } else {
        None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ansi_line() {
        let spans = parse_ansi_line("\x1b[31merror:\x1b[0m failed");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].text, "error:");
        assert_eq!(spans[0].color, crate::theme::ansi_sgr_color("31"));
        assert_eq!(spans[1].text, " failed");
        assert_eq!(spans[1].color, None);
    }

    #[test]
    fn test_strip_ansi() {
        assert_eq!(strip_ansi("\x1b[1;32m✔ Success\x1b[m"), "✔ Success");
    }

    #[test]
    fn test_decode_git_output_utf8_and_cp932() {
        assert_eq!(decode_git_output("日本語テスト".as_bytes()), "日本語テスト");
        // "テスト" in Shift-JIS: 83 65 83 58 83 67
        assert_eq!(
            decode_git_output(&[0x83, 0x65, 0x83, 0x58, 0x83, 0x67]),
            "テスト"
        );
    }

    #[test]
    fn test_format_git_output_error_fallback() {
        assert_eq!(
            format_git_output_error(b"fatal: bad revision\n", b"ignored stdout", Some(128), "git log"),
            "fatal: bad revision"
        );
        assert_eq!(
            format_git_output_error(b"   \n", b"CONFLICT (content): Merge conflict\n", Some(1), "git revert"),
            "CONFLICT (content): Merge conflict"
        );
        assert_eq!(
            format_git_output_error(b"", b"  \r\n", Some(128), "git diff-tree"),
            "git diff-tree failed with exit code 128"
        );
        assert_eq!(
            format_git_output_error(b"", b"", None, "git reset"),
            "git reset failed (terminated by signal)"
        );
    }

    #[test]
    fn test_sanitize_display_text_and_conflict_error() {
        let raw = "\x1b[31mCONFLICT\x1b[0m\r\n\tfile.txt\rprogress\x07line\n";
        assert_eq!(
            sanitize_display_text(raw),
            "CONFLICT\n    file.txt\nprogressline\n"
        );

        let conflict_stderr =
            b"\x1b[1;31merror:\x1b[m could not apply abc1234\r\n\thint: Resolve\x08 conflicts\r\n";
        assert_eq!(
            format_git_output_error(conflict_stderr, b"", Some(1), "git cherry-pick"),
            "error: could not apply abc1234\n    hint: Resolve conflicts"
        );
    }

    #[test]
    fn test_decode_stream_line_expands_tab_and_preserves_ansi() {
        let raw = b"\x1b[31merror:\x1b[0m\thint: check\x07\tfile";
        assert_eq!(
            decode_stream_line(raw),
            "\x1b[31merror:\x1b[0m    hint: check    file"
        );
    }

    #[test]
    fn test_stream_and_error_output_mask_url_credentials() {
        let stream_raw = b"\x1b[31mfatal:\x1b[0m repository 'https://user:secret@github.com/org/repo.git/' not found";
        assert_eq!(
            decode_stream_line(stream_raw),
            "\x1b[31mfatal:\x1b[0m repository 'https://***@github.com/org/repo.git/' not found"
        );

        let err = format_git_output_error(
            b"fatal: unable to access 'https://token123@example.com/org/repo.git/': Failed\n",
            b"",
            Some(128),
            "git clone https://token123@example.com/org/repo.git",
        );
        assert_eq!(
            err,
            "fatal: unable to access 'https://***@example.com/org/repo.git/': Failed"
        );

        let ssh = decode_stream_line(b"Cloning from git@github.com:org/repo.git");
        assert_eq!(ssh, "Cloning from git@github.com:org/repo.git");
    }

    #[test]
    fn test_resolve_git_executable_skips_dot_and_relative_paths() {
        let base = std::env::temp_dir().join(format!(
            "crustgit_test_git_resolve_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let rel_dir = base.join("rel_fake");
        let safe_dir = base.join("safe_bin");
        let fallback_dir = base.join("fallback_bin");
        std::fs::create_dir_all(&rel_dir).unwrap();
        std::fs::create_dir_all(&safe_dir).unwrap();
        std::fs::create_dir_all(&fallback_dir).unwrap();

        let exe_name = "fake_git_test";
        let fake_in_rel = rel_dir.join(exe_name);
        let safe_exe = safe_dir.join(exe_name);
        let fallback_exe = fallback_dir.join(exe_name);
        std::fs::write(&fake_in_rel, b"").unwrap();
        std::fs::write(&safe_exe, b"").unwrap();
        std::fs::write(&fallback_exe, b"").unwrap();

        // `.` や相対パスが PATH 先頭にあってもスキップされ、安全な絶対パスが選択されること
        let path_entries = [
            PathBuf::from("."),
            PathBuf::from(""),
            PathBuf::from("rel_fake"),
            safe_dir.clone(),
        ];
        let joined_path = std::env::join_paths(path_entries).unwrap();
        let resolved = resolve_git_executable_from(
            Some(joined_path.as_os_str()),
            std::slice::from_ref(&fallback_exe),
            exe_name,
        );
        assert_eq!(resolved.as_deref(), Some(safe_exe.as_path()));

        // PATH に存在しない場合は標準インストール先候補へフォールバックすること
        let empty_dir = base.join("empty_bin");
        std::fs::create_dir_all(&empty_dir).unwrap();
        let only_empty = std::env::join_paths([PathBuf::from("."), empty_dir]).unwrap();
        let resolved_fallback = resolve_git_executable_from(
            Some(only_empty.as_os_str()),
            std::slice::from_ref(&fallback_exe),
            exe_name,
        );
        assert_eq!(resolved_fallback.as_deref(), Some(fallback_exe.as_path()));

        // どこにも存在しない場合は None を返すこと（"." フォールバックしない）
        let missing = resolve_git_executable_from(
            Some(std::ffi::OsStr::new(".")),
            &[base.join("nonexistent_git")],
            exe_name,
        );
        assert_eq!(missing, None);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_resolve_git_executable_returns_absolute_path_and_version() {
        let exe = resolve_git_executable().expect("git executable should be resolved");
        assert!(exe.is_absolute());
        let ver = get_git_version();
        assert!(ver.starts_with("git version "), "unexpected version: {ver}");
    }
}
