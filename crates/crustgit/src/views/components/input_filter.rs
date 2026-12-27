//! テキスト入力用の ASCII / Ref 名フィルタ関数群。

/// ブランチ名・タグ名用の ASCII フィルタ。
///
/// ASCII 印字可能文字（`0x21..=0x7E`、空白除く）のみを許可し、Git Ref 名で禁止されている文字
/// （`'~' | '^' | ':' | '?' | '*' | '[' | '\\'`）を除外します。
pub fn filter_ascii_ref(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c.is_ascii_graphic() && !matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
        .collect()
}

/// 汎用 ASCII 用フィルタ（空白を除く ASCII 印字可能文字のみ許可）。
pub fn filter_ascii(input: &str) -> String {
    input.chars().filter(|c| c.is_ascii_graphic()).collect()
}

/// 数値専用フィルタ（ASCII 数字のみ許可）。
pub fn filter_ascii_digits(input: &str) -> String {
    input.chars().filter(|c| c.is_ascii_digit()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_filter_ascii_ref() {
        let input = "feature/my_branch-1.0 全角 空白\t\n\x07~^:?*[\\end";
        assert_eq!(filter_ascii_ref(input), "feature/my_branch-1.0end");
    }

    #[test]
    fn test_filter_ascii() {
        let input = "abc123!@#~$%^&*() 空白\t\r\n\x1b全角あいう";
        assert_eq!(filter_ascii(input), "abc123!@#~$%^&*()");
    }

    #[test]
    fn test_filter_ascii_digits() {
        let input = "0123456789０１２３abc-+. \t\n";
        assert_eq!(filter_ascii_digits(input), "0123456789");
    }
}
