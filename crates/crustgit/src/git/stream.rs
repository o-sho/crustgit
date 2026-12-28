//! Git コマンド列の非同期ストリーミング実行処理モジュール。

use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::thread;

use super::command::{new_git_command, new_git_command_with_askpass};
use super::output::decode_git_output;
use crate::logger;

#[derive(Debug, Clone)]
pub enum GitStreamEvent {
    AppendLine(String),
    ReplaceLastLine(String),
    Finished { exit_code: i32, has_warning: bool },
    SpawnError(String),
}

fn emit_event<F: FnMut(GitStreamEvent) + Send>(emit: &Arc<Mutex<F>>, event: GitStreamEvent) {
    if let Ok(mut cb) = emit.lock() {
        cb(event);
    }
}

/// 複数の Git コマンドを順番に非同期実行し（先頭コマンドへ `stdin_data` を供給可能）、出力をストリーミング配信します。
pub fn spawn_streaming_git_sequence_with_stdin<F>(
    working_dir: &Path,
    commands: Vec<Vec<String>>,
    stdin_data: Option<String>,
    use_askpass: bool,
    on_event: F,
) where
    F: FnMut(GitStreamEvent) + Send + 'static,
{
    let working_dir_owned = working_dir.to_path_buf();
    let emit = Arc::new(Mutex::new(on_event));

    thread::spawn(move || {
        let mut any_warning = false;
        let total = commands.len();
        let mut stdin_opt = stdin_data;

        for (idx, args) in commands.into_iter().enumerate() {
            let cmd_str = format!("git {}", args.join(" "));
            let masked_cmd = logger::mask_url_credentials(&cmd_str);
            logger::log_line("EXEC", &format!("cwd={:?} cmd={masked_cmd}", working_dir_owned));
            emit_event(&emit, GitStreamEvent::AppendLine(format!("> {masked_cmd}")));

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
                    emit_event(&emit, GitStreamEvent::SpawnError(msg));
                    return;
                }
            };

            if let Some(data) = current_stdin
                && let Some(mut child_stdin) = child.stdin.take()
            {
                thread::spawn(move || {
                    use std::io::Write;
                    let _ = child_stdin.write_all(data.as_bytes());
                });
            }

            let stdout = child.stdout.take();
            let stderr = child.stderr.take();

            let emit_out = Arc::clone(&emit);
            let h_out = stdout.map(|r| thread::spawn(move || pump_stream(r, emit_out)));

            let emit_err = Arc::clone(&emit);
            let h_err = stderr.map(|r| thread::spawn(move || pump_stream(r, emit_err)));

            if let Some(h) = h_out
                && let Ok(w) = h.join()
            {
                any_warning |= w;
            }
            if let Some(h) = h_err
                && let Ok(w) = h.join()
            {
                any_warning |= w;
            }

            let exit_code = match child.wait() {
                Ok(status) => status.code().unwrap_or(-1),
                Err(_) => -1,
            };

            logger::log_line("DONE", &format!("cmd=`{masked_cmd}` exit_code={exit_code}"));

            if exit_code != 0 || idx + 1 == total {
                emit_event(
                    &emit,
                    GitStreamEvent::Finished {
                        exit_code,
                        has_warning: any_warning,
                    },
                );
                return;
            }
        }
    });
}

fn pump_stream<R: Read, F: FnMut(GitStreamEvent) + Send>(
    mut reader: R,
    emit: Arc<Mutex<F>>,
) -> bool {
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
                    if b == b'\n' && pending_cr && buf.is_empty() {
                        pending_cr = false;
                        continue;
                    }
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
                    emit_event(&emit, ev);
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
        emit_event(&emit, ev);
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

#[cfg(test)]
mod tests {
    use super::super::output::format_git_output_error;
    use super::*;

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

    fn collect_pump_events(input: &[u8]) -> Vec<GitStreamEvent> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_for_cb = Arc::clone(&events);
        let emit_cb = Arc::new(Mutex::new(move |ev: GitStreamEvent| {
            events_for_cb.lock().unwrap().push(ev);
        }));
        pump_stream(std::io::Cursor::new(input), emit_cb);
        let guard = events.lock().unwrap();
        guard.clone()
    }

    fn event_labels(events: &[GitStreamEvent]) -> Vec<(&'static str, &str)> {
        events
            .iter()
            .map(|ev| match ev {
                GitStreamEvent::AppendLine(s) => ("append", s.as_str()),
                GitStreamEvent::ReplaceLastLine(s) => ("replace", s.as_str()),
                GitStreamEvent::Finished { .. } => ("finished", ""),
                GitStreamEvent::SpawnError(s) => ("error", s.as_str()),
            })
            .collect()
    }

    #[test]
    fn test_pump_stream_lf_lines() {
        let events = collect_pump_events(b"line1\nline2\n");
        assert_eq!(
            event_labels(&events),
            vec![("append", "line1"), ("append", "line2")]
        );
    }

    #[test]
    fn test_pump_stream_crlf_lines() {
        let events = collect_pump_events(b"line1\r\nline2\r\n");
        assert_eq!(
            event_labels(&events),
            vec![("append", "line1"), ("append", "line2")]
        );
    }

    #[test]
    fn test_pump_stream_cr_overwrite_followed_by_crlf() {
        let events = collect_pump_events(b"10%\r50%\r100%\r\nnext\n");
        assert_eq!(
            event_labels(&events),
            vec![
                ("append", "10%"),
                ("replace", "50%"),
                ("replace", "100%"),
                ("append", "next"),
            ]
        );
    }

    #[test]
    fn test_pump_stream_consecutive_crlf_empty_lines() {
        let events = collect_pump_events(b"a\r\n\r\nb\r\n");
        assert_eq!(
            event_labels(&events),
            vec![("append", "a"), ("append", ""), ("append", "b")]
        );
    }
}
