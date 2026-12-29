//! Git コマンド出力のデコード・サニタイズ・エラーメッセージ整形モジュール。

use crate::logger;

/// 文字列から ANSI SGR エスケープシーケンス（`\x1b[...m`）を取り除き、プレーンテキストのみを返します。
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(idx) = rest.find("\x1b[") {
        if idx > 0 {
            out.push_str(&rest[..idx]);
        }
        let after_esc = &rest[idx + 2..];
        if let Some(m_idx) = after_esc.find('m') {
            rest = &after_esc[m_idx + 1..];
        } else {
            break;
        }
    }

    if !rest.is_empty() {
        out.push_str(rest);
    }

    out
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
    format_git_output_error(
        &output.stderr,
        &output.stdout,
        output.status.code(),
        context,
    )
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

#[cfg(test)]
mod tests {
    use super::*;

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
            format_git_output_error(
                b"fatal: bad revision\n",
                b"ignored stdout",
                Some(128),
                "git log"
            ),
            "fatal: bad revision"
        );
        assert_eq!(
            format_git_output_error(
                b"   \n",
                b"CONFLICT (content): Merge conflict\n",
                Some(1),
                "git revert"
            ),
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
    fn test_strip_ansi() {
        assert_eq!(strip_ansi("\x1b[1;32m✔ Success\x1b[m"), "✔ Success");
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
}
