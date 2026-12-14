//! CrustGit 共通アセットおよびアイコン定義クレート。
//!
//! `crustgit` (Iced EXE) と `crustgit-shell` (COM DLL) の双方から参照される
//! 単一ソース（Single Source of Truth）として機能します。

pub mod icons;

/// Microsoft Codicons フォントファミリ名。
pub const CODICON_FONT_NAME: &str = "codicon";

/// 埋め込み Microsoft Codicons フォントバイト列（`crates/common/assets/codicon.ttf`）。
pub const CODICON_FONT_BYTES: &[u8] = include_bytes!("../assets/codicon.ttf");
