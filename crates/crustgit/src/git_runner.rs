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

/// 共通の Git 環境変数（`CREATE_NO_WINDOW`, `LC_ALL=C.UTF-8`, `GIT_TERMINAL_PROMPT=0`）を適用します。
///
/// 最小権限の原則に基づき、通常コマンドには Askpass 関連環境変数を付与しません。
/// 親プロセスから継承された `CRUSTGIT_ASKPASS` による誤起動を防ぐため明示的に除去します。
pub fn apply_common_git_env(cmd: &mut Command, _force_color: bool) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.env("LC_ALL", "C.UTF-8");
    cmd.env("GIT_EDITOR", ":");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env_remove("CRUSTGIT_ASKPASS");
}

/// 認証プロンプトを自アプリの Askpass ダイアログへ委譲するための環境変数を適用します。
///
/// `Clone`, `Fetch`, `Pull`, `Push`, `DeleteRemoteBranch`, `SubmoduleUpdate`, `SparseCheckout` 等、
/// リモート通信に伴い認証が必要となり得るコマンドにのみ使用します。
pub fn apply_askpass_git_env(cmd: &mut Command) {
    cmd.env("SSH_ASKPASS_REQUIRE", "force");
    cmd.env("CRUSTGIT_ASKPASS", "1");

    if let Ok(exe) = std::env::current_exe() {
        cmd.env("GIT_ASKPASS", &exe);
        cmd.env("SSH_ASKPASS", &exe);
    }
}

/// 親プロセス環境から継承した Askpass 関連環境変数をすべて除去し、サイレント実行（`GIT_TERMINAL_PROMPT=0`）を強制します。
pub fn suppress_askpass_git_env(cmd: &mut Command) {
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env_remove("GIT_ASKPASS");
    cmd.env_remove("SSH_ASKPASS");
    cmd.env_remove("SSH_ASKPASS_REQUIRE");
    cmd.env_remove("CRUSTGIT_ASKPASS");
}

/// 指定した作業ディレクトリで構成済みの Git コマンド（Askpass 認証委譲付き）を生成します。
pub fn new_git_command_with_askpass(working_dir: &Path, force_color: bool) -> Command {
    let mut cmd = new_git_command(working_dir, force_color);
    apply_askpass_git_env(&mut cmd);
    cmd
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
    use_askpass: bool,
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
            let mut cmd = if use_askpass {
                new_git_command_with_askpass(&working_dir_owned, true)
            } else {
                new_git_command(&working_dir_owned, true)
            };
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

            if let Some(data) = current_stdin
                && let Some(mut child_stdin) = child.stdin.take() {
                    thread::spawn(move || {
                        use std::io::Write;
                        let _ = child_stdin.write_all(data.as_bytes());
                    });
                }

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            let tx_out = tx.clone();
            let h_out = stdout.map(|r| thread::spawn(move || pump_stream(r, tx_out)));

            let tx_err = tx.clone();
            let h_err = stderr.map(|r| thread::spawn(move || pump_stream(r, tx_err)));

            if let Some(h) = h_out
                && let Ok(w) = h.join() {
                    any_warning |= w;
                }
            if let Some(h) = h_err
                && let Ok(w) = h.join() {
                    any_warning |= w;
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

/// URL 入力文字列から制御文字を除去してサニタイズします。
pub fn sanitize_url_input(input: &str) -> String {
    input.chars().filter(|c| !c.is_control()).collect()
}

/// Clone 先ディレクトリ名入力から制御文字を除去してサニタイズします。
pub fn sanitize_dir_name_input(input: &str) -> String {
    input.chars().filter(|c| !c.is_control()).collect()
}

/// Git URL（`http://`, `https://`, `ssh://`, `git://`, または SCP 形式 `user@host:path`）を検証します。
///
/// オプションインジェクションやコマンドインジェクションを防ぐため、以下を拒否します：
/// - 空文字列
/// - `-` で始まる文字列
/// - 制御文字や空白文字を含む文字列
/// - `ext::` / `fd::` / `file://` など許可スキーム以外の形式
pub fn validate_git_url(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("URL contains invalid control characters");
    }
    let url = raw.trim();
    if url.is_empty() {
        return Err("URL is empty");
    }
    if url.starts_with('-') {
        return Err("URL must not start with '-'");
    }
    if url.chars().any(|c| c.is_whitespace()) {
        return Err("URL contains whitespace characters");
    }

    for scheme in ["http://", "https://", "ssh://", "git://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            let host_part = authority.rsplit('@').next().unwrap_or("");
            let host = host_part.split(':').next().unwrap_or("");
            if host.is_empty() || host.starts_with('-') {
                return Err("URL host is missing or invalid");
            }
            return Ok(());
        }
    }

    // 他のスキーム（file://, ext::, fd::, javascript: 等）を拒否し、SCP 形式 user@host:path のみ許可する
    if url.contains("://") {
        return Err("Unsupported URL scheme");
    }
    if let Some((user_host, path)) = url.split_once(':')
        && let Some((user, host)) = user_host.split_once('@')
            && !user.is_empty()
                && !user.starts_with('-')
                && !user.contains('/')
                && !user.contains('\\')
                && !host.is_empty()
                && !host.starts_with('-')
                && !host.contains('/')
                && !host.contains('\\')
                && !path.is_empty()
            {
                return Ok(());
            }

    Err("Invalid Git URL format or unsupported scheme")
}

/// `git clone` の出力先ディレクトリ名を検証します。
///
/// `-` 始まり、制御文字、パス区切り文字（`/` / `\`）、`.` / `..` を拒否します。
pub fn validate_clone_dir_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Directory name contains control characters");
    }
    let d = raw.trim();
    if d.is_empty() {
        return Err("Directory name is empty");
    }
    if d.starts_with('-') {
        return Err("Directory name must not start with '-'");
    }
    if d.contains('/') || d.contains('\\') || d == "." || d == ".." {
        return Err("Directory name must be a single folder name");
    }
    Ok(())
}

/// ブランチ名・タグ名等の Git Ref 名を検証します。
///
/// `-` 始まり、制御文字・空白、`git check-ref-format` 相当の禁止パターンを拒否します。
pub fn validate_git_ref_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Ref name contains control characters");
    }
    let name = raw.trim();
    if name.is_empty() {
        return Err("Ref name is empty");
    }
    if name.starts_with('-') {
        return Err("Ref name must not start with '-'");
    }
    if name.chars().any(|c| c.is_whitespace()) {
        return Err("Ref name contains whitespace characters");
    }
    if name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@"
    {
        return Err("Invalid Git ref format");
    }
    if name
        .chars()
        .any(|c| matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
    {
        return Err("Ref name contains forbidden Git characters");
    }
    if name
        .split('/')
        .any(|seg| seg.is_empty() || seg.starts_with('.') || seg.ends_with(".lock"))
    {
        return Err("Invalid Git ref segment");
    }
    Ok(())
}

/// リモート名（`origin` 等）を検証します。
pub fn validate_remote_name(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Remote name contains control characters");
    }
    let name = raw.trim();
    if name.is_empty() {
        return Err("Remote name is empty");
    }
    if name.starts_with('-') {
        return Err("Remote name must not start with '-'");
    }
    if name.chars().any(|c| c.is_whitespace()) {
        return Err("Remote name contains whitespace characters");
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Invalid remote name");
    }
    Ok(())
}

/// `--` を前置できないサブコマンド（`reset`, `rev-parse` 等）に渡すリビジョン引数を検証します。
pub fn validate_revision_arg(raw: &str) -> Result<(), &'static str> {
    if raw.chars().any(|c| c.is_control()) {
        return Err("Revision contains control characters");
    }
    let rev = raw.trim();
    if rev.is_empty() {
        return Err("Revision is empty");
    }
    if rev.starts_with('-') {
        return Err("Revision must not start with '-'");
    }
    if rev.chars().any(|c| c.is_whitespace()) {
        return Err("Revision contains whitespace characters");
    }
    Ok(())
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
        std::fs::read(working_dir.join(rel_path))
            .ok()
            .and_then(|bytes| {
                crate::encoding::detect_and_decode(&bytes)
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
    cmd.current_dir(&clean_dir)
        .args(&args)
        .stdin(Stdio::null());

    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch 'git gui blame {rel_path}': {e}"))
}

/// 作成・リネーム対象の参照種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefTargetKind {
    Branch,
    Tag,
}

/// 既存のローカルブランチ・タグとの参照名衝突種別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefConflictKind {
    /// 既存のローカルブランチと衝突（完全一致・大文字小文字違い・階層衝突）。
    ExistingBranch(String),
    /// 既存のタグと衝突（完全一致・大文字小文字違い・階層衝突）。
    ExistingTag(String),
}

/// 大文字・小文字非区別（ASCII）で `/` 境界の階層衝突があるかを判定します。
fn has_ref_hierarchy_conflict_ci(cand: &str, existing: &str) -> bool {
    let cand_lower = cand.to_ascii_lowercase();
    let existing_lower = existing.to_ascii_lowercase();
    cand_lower
        .strip_prefix(&existing_lower)
        .is_some_and(|rest| rest.starts_with('/'))
        || existing_lower
            .strip_prefix(&cand_lower)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `git for-each-ref --format=%(refname) refs/heads refs/tags` の出力から、
/// 候補名が既存のローカルブランチ・タグと衝突しないか検査します。
pub fn find_ref_name_conflict(
    for_each_ref_output: &str,
    candidate: &str,
    target_kind: RefTargetKind,
    ignore_local_branch: Option<&str>,
) -> Result<(), RefConflictKind> {
    let cand = candidate.trim();
    if cand.is_empty() {
        return Ok(());
    }

    // 1. 既存ローカルブランチとの衝突検査（優先）
    for line in for_each_ref_output.lines() {
        let Some(existing) = line.trim().strip_prefix("refs/heads/") else {
            continue;
        };
        if ignore_local_branch == Some(existing) {
            continue;
        }
        if existing.eq_ignore_ascii_case(cand)
            || (target_kind == RefTargetKind::Branch
                && has_ref_hierarchy_conflict_ci(cand, existing))
        {
            return Err(RefConflictKind::ExistingBranch(existing.to_string()));
        }
    }

    // 2. 既存タグとの衝突検査
    for line in for_each_ref_output.lines() {
        let Some(existing) = line.trim().strip_prefix("refs/tags/") else {
            continue;
        };
        if existing.eq_ignore_ascii_case(cand)
            || (target_kind == RefTargetKind::Tag && has_ref_hierarchy_conflict_ci(cand, existing))
        {
            return Err(RefConflictKind::ExistingTag(existing.to_string()));
        }
    }

    Ok(())
}

/// リポジトリ内の既存ローカルブランチ・タグと候補名の衝突を検査します。
///
/// `git for-each-ref` の実行自体が失敗した場合は `Ok(())` を返し、Git 本体のエラー処理に委ねます。
pub fn check_ref_name_conflict(
    working_dir: &Path,
    candidate: &str,
    target_kind: RefTargetKind,
    ignore_local_branch: Option<&str>,
) -> Result<(), RefConflictKind> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "for-each-ref",
        "--format=%(refname)",
        "refs/heads",
        "refs/tags",
    ]);
    let Ok(output) = cmd.output() else {
        return Ok(());
    };
    if !output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    find_ref_name_conflict(&stdout, candidate, target_kind, ignore_local_branch)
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

    #[test]
    fn test_validate_git_url_accepts_safe_urls_and_rejects_injection() {
        assert!(validate_git_url("https://github.com/user/repo.git").is_ok());
        assert!(validate_git_url("http://localhost:8080/org/repo.git").is_ok());
        assert!(validate_git_url("ssh://git@example.com:2222/org/repo.git").is_ok());
        assert!(validate_git_url("git://example.com/repo.git").is_ok());
        assert!(validate_git_url("git@github.com:user/repo.git").is_ok());

        // 引数インジェクション（先頭 '-'）・制御文字・空白・不正スキームを拒否
        assert!(validate_git_url("").is_err());
        assert!(validate_git_url("--upload-pack=evil").is_err());
        assert!(validate_git_url("-oProxyCommand=evil").is_err());
        assert!(validate_git_url("https://github.com/user/repo.git\n--upload-pack=evil").is_err());
        assert!(validate_git_url("https://github.com/user/repo.git\x07").is_err());
        assert!(validate_git_url("https://github.com/user/repo with spaces.git").is_err());
        assert!(validate_git_url("ext::sh -c evil").is_err());
        assert!(validate_git_url("fd::17/repo").is_err());
        assert!(validate_git_url("file:///etc/passwd").is_err());
        assert!(validate_git_url("https://").is_err());
        assert!(validate_git_url("git@-evil.com:repo.git").is_err());
        assert!(validate_git_url("-user@github.com:repo.git").is_err());
    }

    #[test]
    fn test_validate_clone_dir_name() {
        assert!(validate_clone_dir_name("crustgit").is_ok());
        assert!(validate_clone_dir_name("my repo").is_ok());
        assert!(validate_clone_dir_name("").is_err());
        assert!(validate_clone_dir_name("-evil").is_err());
        assert!(validate_clone_dir_name("--upload-pack=evil").is_err());
        assert!(validate_clone_dir_name(".").is_err());
        assert!(validate_clone_dir_name("..").is_err());
        assert!(validate_clone_dir_name("a/b").is_err());
        assert!(validate_clone_dir_name(r"a\b").is_err());
        assert!(validate_clone_dir_name("dir\x00name").is_err());
    }

    #[test]
    fn test_validate_git_ref_name_and_remote_name() {
        assert!(validate_git_ref_name("main").is_ok());
        assert!(validate_git_ref_name("feature/my-branch_1").is_ok());
        assert!(validate_git_ref_name("v1.0.0").is_ok());

        assert!(validate_git_ref_name("").is_err());
        assert!(validate_git_ref_name("-bad").is_err());
        assert!(validate_git_ref_name("--delete").is_err());
        assert!(validate_git_ref_name("feat..main").is_err());
        assert!(validate_git_ref_name("feat@{0}").is_err());
        assert!(validate_git_ref_name("feat~1").is_err());
        assert!(validate_git_ref_name("feat name").is_err());
        assert!(validate_git_ref_name("feat\n").is_err());
        assert!(validate_git_ref_name("feat.lock").is_err());

        assert!(validate_remote_name("origin").is_ok());
        assert!(validate_remote_name("upstream-2").is_ok());
        assert!(validate_remote_name("").is_err());
        assert!(validate_remote_name("-origin").is_err());
        assert!(validate_remote_name("origin/main").is_err());
        assert!(validate_remote_name("origin\x00").is_err());
    }

    #[test]
    fn test_sanitize_url_and_dir_name_input() {
        assert_eq!(
            sanitize_url_input("https://example.com/repo.git\r\n\x07"),
            "https://example.com/repo.git"
        );
        assert_eq!(
            sanitize_dir_name_input("my-repo\t\n\x1b"),
            "my-repo"
        );
    }

    #[test]
    fn test_git_command_askpass_env_scoping() {
        use std::collections::HashMap;
        use std::ffi::OsStr;

        let collect_envs = |cmd: &Command| -> HashMap<String, Option<String>> {
            cmd.get_envs()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.map(|val| val.to_string_lossy().into_owned()),
                    )
                })
                .collect()
        };

        // 通常コマンド: GIT_TERMINAL_PROMPT=0 のみ設定し、Askpass 系環境変数は付与しない
        let normal_cmd = new_git_command(Path::new("."), false);
        let normal_envs = collect_envs(&normal_cmd);
        assert_eq!(
            normal_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        assert_eq!(normal_envs.get("LC_ALL"), Some(&Some("C.UTF-8".to_string())));
        assert_eq!(normal_envs.get("GIT_EDITOR"), Some(&Some(":".to_string())));
        assert_eq!(normal_envs.get("CRUSTGIT_ASKPASS"), Some(&None));
        assert!(!normal_envs.contains_key("GIT_ASKPASS"));
        assert!(!normal_envs.contains_key("SSH_ASKPASS"));
        assert!(!normal_envs.contains_key("SSH_ASKPASS_REQUIRE"));

        // Askpass 付きコマンド: 必要な Askpass 関連環境変数がすべて付与される
        let mut askpass_cmd = new_git_command_with_askpass(Path::new("."), false);
        let askpass_envs = collect_envs(&askpass_cmd);
        assert_eq!(
            askpass_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        assert_eq!(
            askpass_envs.get("SSH_ASKPASS_REQUIRE"),
            Some(&Some("force".to_string()))
        );
        assert_eq!(
            askpass_envs.get("CRUSTGIT_ASKPASS"),
            Some(&Some("1".to_string()))
        );
        assert!(matches!(askpass_envs.get("GIT_ASKPASS"), Some(Some(_))));
        assert!(matches!(askpass_envs.get("SSH_ASKPASS"), Some(Some(_))));

        // サイレント実行抑止: Askpass 関連環境変数がすべて除去される
        suppress_askpass_git_env(&mut askpass_cmd);
        let suppressed_envs = collect_envs(&askpass_cmd);
        assert_eq!(
            suppressed_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        for key in ["GIT_ASKPASS", "SSH_ASKPASS", "SSH_ASKPASS_REQUIRE", "CRUSTGIT_ASKPASS"] {
            assert_eq!(
                suppressed_envs.get(key),
                Some(&None),
                "{key} should be removed"
            );
        }
        let _ = OsStr::new("");
    }

    #[test]
    fn test_build_git_gui_blame_args_with_and_without_commit() {
        // コミット指定なし（shell 版）: `--` 付き
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", None, Some("utf-8")).unwrap(),
            vec!["-c", "gui.encoding=utf-8", "gui", "blame", "--", "src/main.rs"]
        );
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", None, None).unwrap(),
            vec!["gui", "blame", "--", "src/main.rs"]
        );

        // コミット指定あり（Logs 画面）: パーサ不具合回避のため `--` なし
        assert_eq!(
            build_git_gui_blame_args("src/main.rs", Some("abc1234"), Some("cp932")).unwrap(),
            vec!["-c", "gui.encoding=cp932", "gui", "blame", "abc1234", "src/main.rs"]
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
    fn test_find_ref_name_conflict() {
        let refs = concat!(
            "refs/heads/main\n",
            "refs/heads/feature/foo\n",
            "refs/heads/release\n",
            "refs/tags/v1.0.0\n",
            "refs/tags/release/v1\n",
        );

        // 完全一致・大文字小文字違い（ローカルブランチ）
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foo", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Feature/Foo", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );

        // 完全一致・大文字小文字違い（ブランチ⇔タグ間）
        assert_eq!(
            find_ref_name_conflict(refs, "V1.0.0", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingTag("v1.0.0".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Main", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingBranch("main".to_string()))
        );

        // 同一名前空間内の階層衝突（子→親・親→子・大文字小文字違い）
        assert_eq!(
            find_ref_name_conflict(refs, "feature", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Feature/foo/sub", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("feature/foo".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "Release", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "RELEASE/V1/hotfix", RefTargetKind::Tag, None),
            Err(RefConflictKind::ExistingTag("release/v1".to_string()))
        );

        // ブランチ⇔タグ間の階層重複は衝突扱いにならない
        assert_eq!(
            find_ref_name_conflict(refs, "release/v2", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foo/sub", RefTargetKind::Tag, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "release/v1", RefTargetKind::Branch, None),
            Err(RefConflictKind::ExistingBranch("release".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/tags/release/v1\n",
                "release/v1",
                RefTargetKind::Branch,
                None
            ),
            Err(RefConflictKind::ExistingTag("release/v1".to_string()))
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/heads/release\n",
                "release/v1",
                RefTargetKind::Tag,
                None
            ),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(
                "refs/tags/release/v1\n",
                "release",
                RefTargetKind::Branch,
                None
            ),
            Ok(())
        );

        // ignore_local_branch 指定時は自身のケース変更リネームを許可する
        assert_eq!(
            find_ref_name_conflict(
                refs,
                "feature/Foo",
                RefTargetKind::Branch,
                Some("feature/foo")
            ),
            Ok(())
        );
        // 他のブランチ・タグとの衝突は引き続き検出する
        assert_eq!(
            find_ref_name_conflict(refs, "Main", RefTargetKind::Branch, Some("feature/foo")),
            Err(RefConflictKind::ExistingBranch("main".to_string()))
        );

        // 非衝突時は Ok(()) を返す
        assert_eq!(
            find_ref_name_conflict(refs, "feature/bar", RefTargetKind::Branch, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "feature/foobar", RefTargetKind::Branch, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "v2.0.0", RefTargetKind::Tag, None),
            Ok(())
        );
        assert_eq!(
            find_ref_name_conflict(refs, "   ", RefTargetKind::Branch, None),
            Ok(())
        );
    }
}
