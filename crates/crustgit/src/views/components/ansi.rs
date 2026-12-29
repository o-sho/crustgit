//! ANSI エスケープシーケンスの解析および行キーワード色推論モジュール（UI 層）。

use iced::Color;

#[derive(Debug, Clone, PartialEq)]
pub struct AnsiSpan {
    pub text: String,
    pub color: Option<Color>,
    pub bold: bool,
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
            rest = &rest[idx..];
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 基本的な ANSI SGR カラーエスケープシーケンスが色付き span と通常 span に分割されることを検証する。
    #[test]
    fn test_parse_ansi_line() {
        let spans = parse_ansi_line("\x1b[31merror:\x1b[0m failed");
        assert_eq!(spans.len(), 2);
        // 赤色部分
        assert_eq!(spans[0].text, "error:");
        assert_eq!(spans[0].color, crate::theme::ansi_sgr_color("31"));
        // リセット後の通常部分
        assert_eq!(spans[1].text, " failed");
        assert_eq!(spans[1].color, None);
    }

    /// 複数パラメータ（太字＋色）の解析と、不完全なエスケープシーケンスへの耐性を検証する。
    #[test]
    fn test_parse_ansi_line_multi_param_and_incomplete_escape() {
        // 太字・赤の開始と、通常スタイルへのリセット
        let spans = parse_ansi_line("\x1b[1;31mbold red\x1b[22;0mnormal");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].text, "bold red");
        assert!(spans[0].bold);
        assert_eq!(spans[0].color, crate::theme::ansi_sgr_color("31"));
        assert_eq!(spans[1].text, "normal");
        assert!(!spans[1].bold);
        assert_eq!(spans[1].color, None);

        // 終端 'm' がない不完全なエスケープシーケンスでパニックせず、残りがそのまま保持されること
        let incomplete = parse_ansi_line("before\x1b[1;31");
        assert_eq!(incomplete.len(), 2);
        assert_eq!(incomplete[0].text, "before");
        assert_eq!(incomplete[0].color, None);
        assert!(!incomplete[0].bold);
        assert_eq!(incomplete[1].text, "\x1b[1;31");
        assert_eq!(incomplete[1].color, None);
        assert!(!incomplete[1].bold);
    }

    /// ANSI コードを含まない行に対し、先頭キーワード（fatal/error/warning/hint）からフォールバック色が推論されることを検証する。
    #[test]
    fn test_infer_line_fallback_color() {
        let err = Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextError,
        ));
        let warn = Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextWarning,
        ));
        let info = Some(crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::TextInfo,
        ));

        // エラー系（大文字小文字・先頭空白を許容）
        assert_eq!(
            infer_line_fallback_color("fatal: not a git repository"),
            err
        );
        assert_eq!(infer_line_fallback_color("  FATAL: uppercase"), err);
        assert_eq!(infer_line_fallback_color("error: something failed"), err);
        assert_eq!(infer_line_fallback_color("\tError: mixed case"), err);
        // 警告系
        assert_eq!(
            infer_line_fallback_color("warning: LF will be replaced"),
            warn
        );
        assert_eq!(infer_line_fallback_color("  WaRnInG: mixed"), warn);
        // ヒント（情報）系
        assert_eq!(infer_line_fallback_color("hint: use git add"), info);
        assert_eq!(infer_line_fallback_color("   HINT: uppercase"), info);
        // 通常行・空行はフォールバック色なし
        assert_eq!(infer_line_fallback_color("normal output line"), None);
        assert_eq!(infer_line_fallback_color(""), None);
    }
}
