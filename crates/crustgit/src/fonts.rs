//! フォントおよび Codicons アイコン定義モジュール。
//!
//! Microsoft Codicons フォント（`codicon.ttf`）の登録と、
//! `crustgit-common` のアイコン文字定数の再エクスポート・描画ヘルパーを提供します。

use iced::Font;

pub use crustgit_common::icons;

/// Microsoft Codicons 専用フォント。
pub const ICON_FONT: Font = Font::with_name(crustgit_common::CODICON_FONT_NAME);

/// 16px グリッド基準の標準アイコンサイズ定数。
#[allow(dead_code)]
pub const ICON_SM: f32 = 12.0;
#[allow(dead_code)]
pub const ICON_MD: f32 = 14.0;
#[allow(dead_code)]
pub const ICON_LG: f32 = 16.0;

/// Codicons アイコン用の `iced::widget::Text` ヘルパー。
#[allow(dead_code)]
pub fn icon_text<'a>(icon: char, size: f32) -> iced::widget::Text<'a> {
    iced::widget::text(icon.to_string()).font(ICON_FONT).size(size)
}

/// ハッシュ等の等幅テキスト表示用フォント（Windows では Consolas、その他はシステム等幅フォント）。
#[cfg(target_os = "windows")]
pub const MONO_FONT: Font = Font::with_name("Consolas");
#[cfg(not(target_os = "windows"))]
pub const MONO_FONT: Font = Font::MONOSPACE;

/// `iced::application::font` へ登録するフォント一覧（埋め込み Codicons + OS システムフォント）と、
/// 実際に読み込んだシステムフォントに対応する `default_font` を返します。
pub fn load_app_fonts_with_default() -> (Vec<std::borrow::Cow<'static, [u8]>>, Font) {
    let mut list: Vec<std::borrow::Cow<'static, [u8]>> = Vec::new();
    list.push(std::borrow::Cow::Borrowed(crustgit_common::CODICON_FONT_BYTES));

    #[cfg(target_os = "windows")]
    let mut default_font = Font::DEFAULT;
    #[cfg(not(target_os = "windows"))]
    let default_font = Font::DEFAULT;

    #[cfg(target_os = "windows")]
    {
        let jp_candidates = [
            (r"C:\Windows\Fonts\meiryo.ttc", "Meiryo"),
            (r"C:\Windows\Fonts\YuGothR.ttc", "Yu Gothic"),
            (r"C:\Windows\Fonts\msgothic.ttc", "MS Gothic"),
        ];
        for (path_str, font_name) in jp_candidates {
            if let Ok(bytes) = std::fs::read(path_str) {
                list.push(std::borrow::Cow::Owned(bytes));
                default_font = Font::with_name(font_name);
                break;
            }
        }

        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguiemj.ttf") {
            list.push(std::borrow::Cow::Owned(bytes));
        }
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
            list.push(std::borrow::Cow::Owned(bytes));
        }
    }

    (list, default_font)
}

