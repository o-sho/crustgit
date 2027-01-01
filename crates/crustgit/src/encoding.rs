//! ファイルエンコード判定・デコードおよび改行コード・BOM メタデータ保持モジュール。
//!
//! UTF-8 (BOMあり/なし), UTF-16LE, UTF-16BE, Shift-JIS (CP932) の自動判定パイプライン、
//! バイナリ検出 (`\0` バイト)、改行コード (CRLF/LF) および末尾改行の保持を行います。

use encoding_rs::{Encoding, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};

/// 内蔵ビューアで表示を許可する最大ファイルサイズ（5MB）。
pub const MAX_VIEWER_FILE_BYTES: usize = 5 * 1024 * 1024;

/// 内蔵ビューアで表示を許可する 1 行あたりの最大文字数（10,000 文字）。
pub const MAX_VIEWER_LINE_CHARS: usize = 10_000;

/// 1 行の文字数が `MAX_VIEWER_LINE_CHARS` (10,000 文字) を超える行が存在するかを判定します。
pub fn has_oversized_line(text: &str) -> bool {
    text.lines()
        .any(|l| l.chars().count() > MAX_VIEWER_LINE_CHARS)
}

/// 改行コード種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    CrLf,
    Lf,
    /// CRLF と LF が混在している状態。
    Mixed,
    None,
}

impl LineEnding {
    /// ヘッダーバッジ等に表示する改行コード名を返します。
    pub fn display_label(self) -> &'static str {
        match self {
            LineEnding::CrLf => "CRLF",
            LineEnding::Lf => "LF",
            LineEnding::Mixed => "Mixed",
            LineEnding::None => "-",
        }
    }
}

/// ファイルのフォーマット情報（エンコーディング、BOM有無、改行コード、バイナリ判定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFormat {
    pub encoding: &'static Encoding,
    pub has_bom: bool,
    pub line_ending: LineEnding,
    /// `Mixed` 時の書き戻しに使う多数派の改行コード（同数または単一時は `Lf` / 該当値）。
    pub dominant_line_ending: LineEnding,
    pub has_trailing_newline: bool,
    pub is_binary: bool,
    pub is_lossy: bool,
}

impl FileFormat {
    /// ヘッダーバッジ等に表示するエンコード名を返します。
    pub fn encoding_display_name(&self) -> &'static str {
        if self.encoding == UTF_8 {
            if self.has_bom { "UTF-8(BOM)" } else { "UTF-8" }
        } else if self.encoding == SHIFT_JIS {
            "Shift_JIS"
        } else if self.encoding == UTF_16LE {
            "UTF-16LE"
        } else if self.encoding == UTF_16BE {
            "UTF-16BE"
        } else {
            self.encoding.name()
        }
    }

    /// Git GUI (`gui.encoding`) で使用可能なエンコード名を取得します。
    pub fn git_gui_encoding(&self) -> Option<&'static str> {
        if self.is_binary {
            return None;
        }
        if self.encoding == UTF_8 {
            Some("utf-8")
        } else if self.encoding == SHIFT_JIS {
            Some("cp932")
        } else if self.encoding == UTF_16LE {
            Some("utf-16le")
        } else if self.encoding == UTF_16BE {
            Some("utf-16be")
        } else {
            None
        }
    }
}

/// デコード済み文字列とフォーマット情報のペア構造体。
#[derive(Debug, Clone)]
pub struct DecodedFile {
    pub text: String,
    pub format: FileFormat,
}

/// バイト列からエンコード・BOM・バイナリ・改行コードを判定してデコードする。
/// 判定順序:
/// 1. BOMチェック (UTF-8 / UTF-16LE / UTF-16BE)
/// 2. UTF-8検証 (`std::str::from_utf8`)
/// 3. BOMなしUTF-16LE判定 (偶数長 & 先頭4KBの奇数バイト目 0x00 比率)
/// 4. バイナリ判定 (`\0` 存在チェック)
/// 5. Shift-JIS フォールバック (`encoding_rs::SHIFT_JIS`)
pub fn detect_and_decode(bytes: &[u8]) -> DecodedFile {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return decode_with(UTF_8, &bytes[3..], true);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_with(UTF_16LE, &bytes[2..], true);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_with(UTF_16BE, &bytes[2..], true);
    }

    if !bytes.contains(&0)
        && let Ok(s) = std::str::from_utf8(bytes)
    {
        let text = s.to_string();
        let (line_ending, dominant_line_ending, has_trailing_newline) = detect_line_ending(&text);
        return DecodedFile {
            text,
            format: FileFormat {
                encoding: UTF_8,
                has_bom: false,
                line_ending,
                dominant_line_ending,
                has_trailing_newline,
                is_binary: false,
                is_lossy: false,
            },
        };
    }

    if bytes.len() >= 2 && bytes.len().is_multiple_of(2) {
        let (cow, had_errors) = UTF_16LE.decode_without_bom_handling(bytes);
        if !had_errors {
            let text = cow.into_owned();
            let total_chars = text.chars().count();
            let ctrl_count = text
                .chars()
                .filter(|&c| (c as u32) <= 0x1F && c != '\r' && c != '\n' && c != '\t')
                .count();
            if is_likely_utf16le_no_bom(bytes)
                || (bytes.contains(&0) && total_chars > 0 && ctrl_count * 100 <= total_chars)
            {
                let (line_ending, dominant_line_ending, has_trailing_newline) =
                    detect_line_ending(&text);
                return DecodedFile {
                    text,
                    format: FileFormat {
                        encoding: UTF_16LE,
                        has_bom: false,
                        line_ending,
                        dominant_line_ending,
                        has_trailing_newline,
                        is_binary: false,
                        is_lossy: false,
                    },
                };
            }
        }
    }

    if bytes.contains(&0) {
        return DecodedFile {
            text: String::new(),
            format: FileFormat {
                encoding: UTF_8,
                has_bom: false,
                line_ending: LineEnding::None,
                dominant_line_ending: LineEnding::None,
                has_trailing_newline: false,
                is_binary: true,
                is_lossy: true,
            },
        };
    }

    decode_with(SHIFT_JIS, bytes, false)
}

/// 指定された Encoding を使用してバイト配列をデコードします。
fn decode_with(encoding: &'static Encoding, bytes: &[u8], has_bom: bool) -> DecodedFile {
    let (cow, had_errors) = encoding.decode_without_bom_handling(bytes);
    let text = cow.into_owned();
    let (line_ending, dominant_line_ending, has_trailing_newline) = detect_line_ending(&text);
    DecodedFile {
        text,
        format: FileFormat {
            encoding,
            has_bom,
            line_ending,
            dominant_line_ending,
            has_trailing_newline,
            is_binary: false,
            is_lossy: had_errors,
        },
    }
}

/// BOM なしのバイト配列が UTF-16LE である可能性が高いかを判定します。
fn is_likely_utf16le_no_bom(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || !bytes.len().is_multiple_of(2) {
        return false;
    }
    let sample_len = bytes.len().min(4096);
    let pairs = sample_len / 2;
    let odd_zeros = bytes[..sample_len]
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| c[1] == 0x00)
        .count();
    let even_zeros = bytes[..sample_len]
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|c| c[0] == 0x00)
        .count();
    odd_zeros * 10 >= pairs * 3 && even_zeros < pairs
}

/// テキストの改行コード種別（CRLF / LF / Mixed）および末尾改行の有無を判定します。
///
/// `\r\n` と直前が `\r` でない単独 `\n` の両方が1回以上出現する場合は `LineEnding::Mixed` とし、
/// 書き戻し用の多数派改行コード（同数時は `LineEnding::Lf`）を `dominant_line_ending` として返します。
fn detect_line_ending(text: &str) -> (LineEnding, LineEnding, bool) {
    let has_trailing = text.ends_with('\n');
    let bytes = text.as_bytes();
    let mut crlf_count = 0usize;
    let mut lf_count = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' {
                crlf_count += 1;
            } else {
                lf_count += 1;
            }
        }
    }
    match (crlf_count > 0, lf_count > 0) {
        (true, true) => {
            let dominant = if crlf_count > lf_count {
                LineEnding::CrLf
            } else {
                LineEnding::Lf
            };
            (LineEnding::Mixed, dominant, has_trailing)
        }
        (true, false) => (LineEnding::CrLf, LineEnding::CrLf, has_trailing),
        (false, true) => (LineEnding::Lf, LineEnding::Lf, has_trailing),
        (false, false) => (LineEnding::None, LineEnding::None, has_trailing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mixed_line_endings() {
        let mixed_lf_dom = detect_and_decode(b"a\nb\r\nc\n");
        assert_eq!(mixed_lf_dom.format.line_ending, LineEnding::Mixed);
        assert_eq!(mixed_lf_dom.format.dominant_line_ending, LineEnding::Lf);

        let mixed_crlf_dom = detect_and_decode(b"a\r\nb\r\nc\n");
        assert_eq!(mixed_crlf_dom.format.line_ending, LineEnding::Mixed);
        assert_eq!(mixed_crlf_dom.format.dominant_line_ending, LineEnding::CrLf);

        let mixed_tie = detect_and_decode(b"a\r\nb\n");
        assert_eq!(mixed_tie.format.line_ending, LineEnding::Mixed);
        assert_eq!(mixed_tie.format.dominant_line_ending, LineEnding::Lf);
    }

    #[test]
    fn test_utf8_bom_and_no_bom() {
        let no_bom = detect_and_decode("こんにちは\n".as_bytes());
        assert_eq!(no_bom.format.encoding, UTF_8);
        assert!(!no_bom.format.has_bom);
        assert_eq!(no_bom.format.git_gui_encoding(), Some("utf-8"));

        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice("あいう\r\n".as_bytes());
        let decoded = detect_and_decode(&with_bom);
        assert_eq!(decoded.format.encoding, UTF_8);
        assert!(decoded.format.has_bom);
        assert_eq!(decoded.format.line_ending, LineEnding::CrLf);
        assert_eq!(decoded.text, "あいう\r\n");
    }

    #[test]
    fn test_utf16le_bom_and_no_bom() {
        let bom_le = vec![0xFF, 0xFE, b'A', 0x00, b'B', 0x00];
        let decoded = detect_and_decode(&bom_le);
        assert_eq!(decoded.format.encoding, UTF_16LE);
        assert!(decoded.format.has_bom);
        assert_eq!(decoded.format.git_gui_encoding(), Some("utf-16le"));

        let no_bom_le = vec![b'H', 0x00, b'i', 0x00, b'\n', 0x00];
        let decoded2 = detect_and_decode(&no_bom_le);
        assert_eq!(decoded2.format.encoding, UTF_16LE);
        assert!(!decoded2.format.has_bom);
        assert_eq!(decoded2.text, "Hi\n");
    }

    #[test]
    fn test_binary_and_shift_jis() {
        let bin = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00];
        let dec_bin = detect_and_decode(&bin);
        assert!(dec_bin.format.is_binary);
        assert_eq!(dec_bin.format.git_gui_encoding(), None);

        // "テスト" in Shift-JIS: 83 65 83 58 83 67
        let sjis = vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67];
        let dec_sjis = detect_and_decode(&sjis);
        assert_eq!(dec_sjis.format.encoding, SHIFT_JIS);
        assert!(!dec_sjis.format.is_binary);
        assert_eq!(dec_sjis.text, "テスト");
        assert_eq!(dec_sjis.format.git_gui_encoding(), Some("cp932"));
    }

    #[test]
    fn test_utf16be_bom() {
        let bom_be = vec![0xFE, 0xFF, 0x00, b'A', 0x00, b'B'];
        let decoded = detect_and_decode(&bom_be);
        assert_eq!(decoded.format.encoding, UTF_16BE);
        assert!(decoded.format.has_bom);
        assert_eq!(decoded.text, "AB");
        assert_eq!(decoded.format.git_gui_encoding(), Some("utf-16be"));
    }

    #[test]
    fn test_invalid_shift_jis_is_lossy() {
        // UTF-8 として不正、0x00 を含まない、かつ Shift-JIS としても不正なバイト列
        let invalid_sjis = vec![0x81, 0xFF, 0x82];
        let decoded = detect_and_decode(&invalid_sjis);
        assert_eq!(decoded.format.encoding, SHIFT_JIS);
        assert!(!decoded.format.is_binary);
        assert!(decoded.format.is_lossy);
    }
}
