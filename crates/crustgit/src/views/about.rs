//! About 画面 UI モジュール。
//!
//! アプリケーション情報、バージョン表記、システム Git のバージョン、
//! および `crustgit.log` フォルダを開く機能を提供します。

#[cfg(target_os = "windows")]
use std::process::Command;

use iced::widget::{button, column, container, image, row, rule, space, text, Space};
use iced::{Alignment, Element, Length, Task};

use crate::fonts::load_app_fonts_with_default;
use crate::git_runner;
use crate::i18n::{tr, Lang, TextKey};
use crate::logger;

/// About 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 460.0;
/// About 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 260.0;

/// About 画面のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// ログフォルダを開く。
    OpenLogFolder,
    /// ウィンドウを閉じる。
    Close,
}

/// About 画面ビュー構造体。
pub struct AboutView {
    /// 起動時に取得したシステム Git のバージョン文字列。
    git_version: String,
    /// 左上に表示するアプリアイコンのハンドル。
    icon_handle: Option<image::Handle>,
    /// UI 表示言語。
    lang: Lang,
}

impl AboutView {
    /// 新しい `AboutView` インスタンスを生成し、システム Git のバージョンを取得します。
    pub fn new() -> Self {
        let icon_handle = crate::load_app_icon_rgba()
            .map(|(rgba, width, height)| image::Handle::from_rgba(width, height, rgba));
        Self {
            git_version: git_runner::get_git_version(),
            icon_handle,
            lang: crate::settings::AppSettings::load().language,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenLogFolder => {
                let dir = logger::log_dir();
                logger::log_line("ABOUT", &format!("Open log dir: {}", dir.display()));
                #[cfg(target_os = "windows")]
                {
                    if let Err(e) = Command::new("explorer.exe").arg(&dir).spawn() {
                        logger::log_line(
                            "ERROR",
                            &format!("Failed to open log folder ({}): {e}", dir.display()),
                        );
                    }
                }
                Task::none()
            }
            Message::Close => iced::window::latest().and_then(iced::window::close),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let icon_elem: Element<'_, Message> = if let Some(handle) = &self.icon_handle {
            image(handle.clone()).width(64).height(64).into()
        } else {
            Space::new().width(64).height(64).into()
        };

        let header = row![
            icon_elem,
            column![
                text(format!("CrustGit v{}", env!("CARGO_PKG_VERSION"))).size(20),
                text("Lightweight Windows Shell Extension Git Wrapper")
                    .size(13)
                    .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextSecondary)),
            ]
            .spacing(4),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let info = column![
            text(format!("System Git: {}", self.git_version)).size(13),
            text(format!("Log File: {}", logger::log_file_path().display()))
                .size(12)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextMuted)),
            text("Icons: Microsoft Codicons (CC-BY-4.0 License)")
                .size(12)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextMuted)),
        ]
        .spacing(6);

        let footer = row![
            space::horizontal(),
            button(text(tr(self.lang, TextKey::OpenLogFolderButton)).size(13))
                .padding([6, 12])
                .on_press(Message::OpenLogFolder),
            button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                .padding([6, 16])
                .on_press(Message::Close),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        container(
            column![
                header,
                rule::horizontal(1),
                info,
                space::vertical(),
                rule::horizontal(1),
                footer,
            ]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

/// About 画面を `iced` アプリケーションとして起動します。
pub fn run_about_view() {
    let (app_fonts, default_font) = load_app_fonts_with_default();
    let _ = iced::application(
        || (AboutView::new(), iced::Task::none()),
        AboutView::update,
        AboutView::view,
    )
    .title("CrustGit - About")
    .settings(iced::Settings {
        fonts: app_fonts,
        default_font,
        default_text_size: iced::Pixels(13.0),
        ..Default::default()
    })
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        resizable: false,
        ..Default::default()
    })
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &AboutView| t.clone()
    })
    .run();
}
