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
