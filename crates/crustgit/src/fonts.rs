//! フォントおよび Codicons アイコン定義モジュール。
//!
//! Microsoft Codicons フォント（`codicon.ttf`）の登録と、
//! `crustgit-common` のアイコン文字定数の再エクスポート・描画ヘルパーを提供します。

use std::sync::OnceLock;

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

static UI_FONT: OnceLock<Font> = OnceLock::new();
static MONO_FONT_CACHE: OnceLock<Font> = OnceLock::new();

#[cfg(target_os = "windows")]
fn resolve_windows_ui_font() -> Font {
    if std::path::Path::new(r"C:\Windows\Fonts\meiryo.ttc").exists() {
        return Font::with_name("Meiryo");
    }
    if std::path::Path::new(r"C:\Windows\Fonts\YuGothM.ttc").exists() {
        return Font::with_name("Yu Gothic UI");
    }
    for (path_str, font_name) in [
        (r"C:\Windows\Fonts\YuGothR.ttc", "Yu Gothic"),
        (r"C:\Windows\Fonts\msgothic.ttc", "MS Gothic"),
    ] {
        if std::path::Path::new(path_str).exists() {
            return Font::with_name(font_name);
        }
    }
    Font::DEFAULT
}

#[cfg(target_os = "windows")]
fn resolve_windows_mono_font() -> Font {
    if std::path::Path::new(r"C:\Windows\Fonts\CascadiaMono.ttf").exists() {
        return Font::with_name("Cascadia Mono");
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        let user_cascadia = std::path::PathBuf::from(local_app_data)
            .join(r"Microsoft\Windows\Fonts\CascadiaMono.ttf");
        if user_cascadia.exists() {
            return Font::with_name("Cascadia Mono");
        }
    }
    if std::path::Path::new(r"C:\Windows\Fonts\consola.ttf").exists() {
        return Font::with_name("Consolas");
    }
    Font::MONOSPACE
}

/// アプリケーションの UI フォントを返します（プロセス内キャッシュ）。
pub fn ui_font() -> Font {
    *UI_FONT.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            resolve_windows_ui_font()
        }
        #[cfg(not(target_os = "windows"))]
        {
            Font::DEFAULT
        }
    })
}

/// アプリケーションの太字 UI フォントを返します。
pub fn ui_bold_font() -> Font {
    let mut f = ui_font();
    f.weight = iced::font::Weight::Bold;
    f
}

/// ハッシュ・Diff・コンソール等の等幅テキスト表示用フォントを返します（プロセス内キャッシュ）。
/// Windows では `Cascadia Mono`（未導入時は `Consolas`）、その他はシステム等幅フォントを返します。
pub fn mono_font() -> Font {
    *MONO_FONT_CACHE.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            resolve_windows_mono_font()
        }
        #[cfg(not(target_os = "windows"))]
        {
            Font::MONOSPACE
        }
    })
}

/// `iced::application::font` へ登録するフォント一覧（埋め込み Codicons + OS システムフォント）と、
/// 実際に読み込んだシステムフォントに対応する `default_font` を返します。
pub fn load_app_fonts_with_default() -> (Vec<std::borrow::Cow<'static, [u8]>>, Font) {
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut list: Vec<std::borrow::Cow<'static, [u8]>> =
        vec![std::borrow::Cow::Borrowed(crustgit_common::CODICON_FONT_BYTES)];

    #[cfg(target_os = "windows")]
    let default_font = {
        let mut resolved_ui = Font::DEFAULT;
        if let Ok(meiryo_bytes) = std::fs::read(r"C:\Windows\Fonts\meiryo.ttc") {
            list.push(std::borrow::Cow::Owned(meiryo_bytes));
            resolved_ui = Font::with_name("Meiryo");
        } else if let Ok(medium_bytes) = std::fs::read(r"C:\Windows\Fonts\YuGothM.ttc") {
            list.push(std::borrow::Cow::Owned(medium_bytes));
            if let Ok(bold_bytes) = std::fs::read(r"C:\Windows\Fonts\YuGothB.ttc") {
                list.push(std::borrow::Cow::Owned(bold_bytes));
            }
            resolved_ui = Font::with_name("Yu Gothic UI");
        } else {
            let jp_candidates = [
                (r"C:\Windows\Fonts\YuGothR.ttc", "Yu Gothic"),
                (r"C:\Windows\Fonts\msgothic.ttc", "MS Gothic"),
            ];
            for (path_str, font_name) in jp_candidates {
                if let Ok(bytes) = std::fs::read(path_str) {
                    list.push(std::borrow::Cow::Owned(bytes));
                    resolved_ui = Font::with_name(font_name);
                    break;
                }
            }
        }
        let ui = *UI_FONT.get_or_init(|| resolved_ui);

        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguiemj.ttf") {
            list.push(std::borrow::Cow::Owned(bytes));
        }

        let mut resolved_mono = Font::MONOSPACE;
        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\CascadiaMono.ttf") {
            list.push(std::borrow::Cow::Owned(bytes));
            resolved_mono = Font::with_name("Cascadia Mono");
        } else if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            let user_cascadia = std::path::PathBuf::from(local_app_data)
                .join(r"Microsoft\Windows\Fonts\CascadiaMono.ttf");
            if let Ok(bytes) = std::fs::read(user_cascadia) {
                list.push(std::borrow::Cow::Owned(bytes));
                resolved_mono = Font::with_name("Cascadia Mono");
            } else if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
                list.push(std::borrow::Cow::Owned(bytes));
                resolved_mono = Font::with_name("Consolas");
            }
        } else if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
            list.push(std::borrow::Cow::Owned(bytes));
            resolved_mono = Font::with_name("Consolas");
        }
        let _ = MONO_FONT_CACHE.get_or_init(|| resolved_mono);

        ui
    };

    #[cfg(not(target_os = "windows"))]
    let default_font = {
        let ui = ui_font();
        let _ = mono_font();
        ui
    };

    (list, default_font)
}

