//! Git コマンド列の非同期ストリーミング実行処理モジュール。

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use super::command::{new_git_command, new_git_command_with_askpass};
use super::output::decode_git_output;
use crate::logger;

/// ストリーミング実行中の Git コマンド列をキャンセルするための制御ハンドル。
#[derive(Debug, Clone, Default)]
pub struct StreamCancelHandle {
    cancelled: Arc<AtomicBool>,
    active_child: Arc<Mutex<Option<Child>>>,
}

impl StreamCancelHandle {
    /// 新しいキャンセル制御ハンドルを生成します。
    pub fn new() -> Self {
        Self::default()
    }

    /// キャンセル要求が既に発火しているかどうかを返します。
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// 実行中の子プロセスを即座に終了させ、後続コマンドの実行をキャンセルします。
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let child_opt = self.take_child();
        if let Some(mut child) = child_opt {
            thread::spawn(move || {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x08000000;
                    if let Some(root) = std::env::var_os("SystemRoot")
                        .filter(|r| !r.is_empty() && Path::new(r).is_absolute())
                    {
                        let taskkill_path = Path::new(&root).join("System32").join("taskkill.exe");
                        let pid = child.id();
                        let mut tk = std::process::Command::new(taskkill_path);
                        tk.args(["/F", "/T", "/PID", &pid.to_string()])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .creation_flags(CREATE_NO_WINDOW);
                        let _ = tk.status();
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            });
        }
    }

    fn set_child(&self, child: Child) {
        if let Ok(mut guard) = self.active_child.lock() {
            *guard = Some(child);
        }
    }

    fn take_child(&self) -> Option<Child> {
        self.active_child.lock().ok().and_then(|mut g| g.take())
    }
}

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
/// 返却される [`StreamCancelHandle`] から実行中の子プロセスを即座にキャンセルできます。
pub fn spawn_streaming_git_sequence_with_stdin<F>(
    working_dir: &Path,
    commands: Vec<Vec<String>>,
    stdin_data: Option<String>,
    use_askpass: bool,
    on_event: F,
) -> StreamCancelHandle
where
    F: FnMut(GitStreamEvent) + Send + 'static,
{
    let working_dir_owned = working_dir.to_path_buf();
    let emit = Arc::new(Mutex::new(on_event));
    let cancel_handle = StreamCancelHandle::new();
    let handle_for_thread = cancel_handle.clone();

    thread::spawn(move || {
        if commands.is_empty() {
            emit_event(
                &emit,
                GitStreamEvent::Finished {
                    exit_code: 0,
                    has_warning: false,
                },
            );
            return;
        }

        let mut any_warning = false;
        let total = commands.len();
        let mut stdin_opt = stdin_data;

        for (idx, args) in commands.into_iter().enumerate() {
            if handle_for_thread.is_cancelled() {
                logger::log_line("CANCEL", "stream cancelled before next command");
                emit_event(
                    &emit,
                    GitStreamEvent::Finished {
                        exit_code: -1,
                        has_warning: any_warning,
                    },
                );
                return;
            }

            let cmd_str = format!("git {}", args.join(" "));
            let masked_cmd = logger::mask_url_credentials(&cmd_str);
            logger::log_line(
                "EXEC",
                &format!("cwd={:?} cmd={masked_cmd}", working_dir_owned),
            );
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

            handle_for_thread.set_child(child);
            if handle_for_thread.is_cancelled() {
                handle_for_thread.cancel();
            }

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

            let exit_code = match handle_for_thread.take_child() {
                Some(mut child) => match child.wait() {
                    Ok(status) => status.code().unwrap_or(-1),
                    Err(_) => -1,
                },
                None => -1,
            };

            logger::log_line("DONE", &format!("cmd=`{masked_cmd}` exit_code={exit_code}"));

            if handle_for_thread.is_cancelled() || exit_code != 0 || idx + 1 == total {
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

    cancel_handle
}

const STREAM_READ_BUF_SIZE: usize = 4096;
const MAX_STREAM_LINE_BYTES: usize = 64 * 1024;

fn emit_stream_line<F: FnMut(GitStreamEvent) + Send>(
    buf: &[u8],
    pending_cr: bool,
    emit: &Arc<Mutex<F>>,
    has_warning: &mut bool,
) {
    let line = decode_stream_line(buf);
    let lower = line.to_ascii_lowercase();
    if lower.contains("warning:") || lower.contains("hint:") {
        *has_warning = true;
    }
    let ev = if pending_cr {
        GitStreamEvent::ReplaceLastLine(line)
    } else {
        GitStreamEvent::AppendLine(line)
    };
    emit_event(emit, ev);
}

fn pump_stream<R: Read, F: FnMut(GitStreamEvent) + Send>(
    mut reader: R,
    emit: Arc<Mutex<F>>,
) -> bool {
    let mut has_warning = false;
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; STREAM_READ_BUF_SIZE];
    let mut pending_cr = false;
    let mut discarding_long_line = false;

    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' || b == b'\r' {
                        if discarding_long_line {
                            discarding_long_line = false;
                            pending_cr = b == b'\r';
                            continue;
                        }
                        if b == b'\n' && pending_cr && buf.is_empty() {
                            pending_cr = false;
                            continue;
                        }
                        emit_stream_line(&buf, pending_cr, &emit, &mut has_warning);
                        buf.clear();
                        pending_cr = b == b'\r';
                    } else if discarding_long_line {
                        continue;
                    } else if buf.len() < MAX_STREAM_LINE_BYTES {
                        buf.push(b);
                    } else {
                        emit_stream_line(&buf, pending_cr, &emit, &mut has_warning);
                        buf.clear();
                        pending_cr = false;
                        discarding_long_line = true;
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }

    if !buf.is_empty() {
        emit_stream_line(&buf, pending_cr, &emit, &mut has_warning);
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

    struct ChunkedReader<'a> {
        data: &'a [u8],
        pos: usize,
        chunk_size: usize,
    }

    impl Read for ChunkedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let remaining = self.data.len() - self.pos;
            let n = remaining.min(self.chunk_size).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    fn collect_pump_events_chunked(input: &[u8], chunk_size: usize) -> Vec<GitStreamEvent> {
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_for_cb = Arc::clone(&events);
        let emit_cb = Arc::new(Mutex::new(move |ev: GitStreamEvent| {
            events_for_cb.lock().unwrap().push(ev);
        }));
        pump_stream(
            ChunkedReader {
                data: input,
                pos: 0,
                chunk_size,
            },
            emit_cb,
        );
        let guard = events.lock().unwrap();
        guard.clone()
    }

    #[test]
    fn test_pump_stream_crlf_across_chunk_boundary() {
        // "line1\r" と "\nline2\r" と "\n" がチャンク境界を跨ぐように chunk_size=6 を指定
        let events = collect_pump_events_chunked(b"line1\r\nline2\r\n", 6);
        assert_eq!(
            event_labels(&events),
            vec![("append", "line1"), ("append", "line2")]
        );
    }

    #[test]
    fn test_pump_stream_cr_progress_across_chunks() {
        let events = collect_pump_events_chunked(b"10%\r50%\r100%\r\ndone\n", 3);
        assert_eq!(
            event_labels(&events),
            vec![
                ("append", "10%"),
                ("replace", "50%"),
                ("replace", "100%"),
                ("append", "done"),
            ]
        );
    }

    #[test]
    fn test_pump_stream_truncates_oversized_line() {
        let mut input = vec![b'a'; MAX_STREAM_LINE_BYTES + 1024];
        input.extend_from_slice(b"\r\nafter\n");
        let events = collect_pump_events(&input);
        let labels = event_labels(&events);
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].0, "append");
        assert_eq!(labels[0].1.len(), MAX_STREAM_LINE_BYTES);
        assert_eq!(labels[1], ("append", "after"));
    }

    #[test]
    fn test_stream_cancel_handle_flag_and_clone() {
        let handle = StreamCancelHandle::new();
        let cloned = handle.clone();
        assert!(!handle.is_cancelled());
        assert!(!cloned.is_cancelled());

        cloned.cancel();
        assert!(handle.is_cancelled());
        assert!(cloned.is_cancelled());
    }

    #[test]
    fn test_spawn_streaming_git_sequence_empty_commands_emits_finished() {
        let (tx, rx) = std::sync::mpsc::channel();
        let _handle = spawn_streaming_git_sequence_with_stdin(
            Path::new("."),
            Vec::new(),
            None,
            false,
            move |ev| {
                let _ = tx.send(ev);
            },
        );

        let ev = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("expected Finished event for empty commands");
        assert!(matches!(
            ev,
            GitStreamEvent::Finished {
                exit_code: 0,
                has_warning: false
            }
        ));
    }

    struct InterruptedReader<'a> {
        data: &'a [u8],
        pos: usize,
        interrupt_next: bool,
    }

    impl Read for InterruptedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            if self.interrupt_next {
                self.interrupt_next = false;
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "interrupted",
                ));
            }
            self.interrupt_next = true;
            let n = (self.data.len() - self.pos).min(5).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn test_pump_stream_retries_on_interrupted() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let events_for_cb = Arc::clone(&events);
        let emit_cb = Arc::new(Mutex::new(move |ev: GitStreamEvent| {
            events_for_cb.lock().unwrap().push(ev);
        }));
        pump_stream(
            InterruptedReader {
                data: b"line1\nline2\n",
                pos: 0,
                interrupt_next: true,
            },
            emit_cb,
        );
        let guard = events.lock().unwrap();
        assert_eq!(
            event_labels(&guard),
            vec![("append", "line1"), ("append", "line2")]
        );
    }
}
