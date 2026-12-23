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

    #[test]
    fn test_parse_ansi_line() {
        let spans = parse_ansi_line("\x1b[31merror:\x1b[0m failed");
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].text, "error:");
        assert_eq!(spans[0].color, crate::theme::ansi_sgr_color("31"));
        assert_eq!(spans[1].text, " failed");
        assert_eq!(spans[1].color, None);
    }
}
