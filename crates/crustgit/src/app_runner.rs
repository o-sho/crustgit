//! `iced::application` 起動ボイラープレートを共通化するランチャーモジュール。
//!
//! 全ウィンドウでフォント・テキストサイズ・テーマ・ウィンドウアイコン・配置設定を一貫させます。

use iced::Size;

/// 共通ウィンドウ設定ビルダーの入力パラメータ。
#[derive(Debug, Clone, Copy)]
pub struct WindowConfig {
    /// ウィンドウの初期サイズ。
    pub size: Size,
    /// ウィンドウの最小サイズ（`None` の場合は制限なし）。
    pub min_size: Option<Size>,
    /// ウィンドウのリサイズを許可するか（既定: `true`）。
    pub resizable: bool,
    /// クローズ要求時に即終了するか（既定: `true`）。
    pub exit_on_close_request: bool,
}

impl WindowConfig {
    /// 既定値（`min_size: None`, `resizable: true`, `exit_on_close_request: true`）で生成します。
    pub const fn new(size: Size) -> Self {
        Self {
            size,
            min_size: None,
            resizable: true,
            exit_on_close_request: true,
        }
    }

    /// 最小サイズを指定します。
    pub const fn min_size(mut self, min_size: Size) -> Self {
        self.min_size = Some(min_size);
        self
    }

    /// リサイズ可否を指定します。
    pub const fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// クローズ要求時の即終了可否を指定します。
    pub const fn exit_on_close_request(mut self, exit_on_close_request: bool) -> Self {
        self.exit_on_close_request = exit_on_close_request;
        self
    }
}

/// 共通の `iced::window::Settings` を構築します。
///
/// `position: Position::Centered` および `icon: crate::load_app_icon()` を自動設定します。
pub fn build_window_settings(config: WindowConfig) -> iced::window::Settings {
    iced::window::Settings {
        size: config.size,
        position: iced::window::Position::Centered,
        min_size: config.min_size,
        resizable: config.resizable,
        exit_on_close_request: config.exit_on_close_request,
        icon: crate::load_app_icon(),
        ..Default::default()
    }
}

/// 共通の `iced::Settings`（システムフォント + Codicons + 既定フォントサイズ 13.0）を構築します。
pub fn build_iced_settings() -> iced::Settings {
    let (app_fonts, default_font) = crate::fonts::load_app_fonts_with_default();
    iced::Settings {
        fonts: app_fonts,
        default_font,
        default_text_size: iced::Pixels(13.0),
        ..Default::default()
    }
}

/// 固定テーマ（起動時の `current_resolved_theme()`）でアプリケーションを起動します（Subscription なし）。
pub fn run_app<State, Message, Boot, Update, View, Title>(
    title: Title,
    window: WindowConfig,
    boot: Boot,
    update: Update,
    view: View,
) where
    State: 'static,
    Message: Send + 'static,
    Boot: iced::application::BootFn<State, Message> + 'static,
    Update: iced::application::UpdateFn<State, Message> + 'static,
    View: for<'a> iced::application::ViewFn<'a, State, Message, iced::Theme, iced::Renderer>
        + 'static,
    Title: iced::application::TitleFn<State> + 'static,
{
    let t = crate::theme::current_resolved_theme().iced_theme();
    let _ = iced::application(boot, update, view)
        .title(title)
        .settings(build_iced_settings())
        .window(build_window_settings(window))
        .theme(move |_: &State| t.clone())
        .run();
}

/// 固定テーマ（起動時の `current_resolved_theme()`）でアプリケーションを起動します（Subscription あり）。
pub fn run_app_with_subscription<State, Message, Boot, Update, View, Title, Sub>(
    title: Title,
    window: WindowConfig,
    boot: Boot,
    update: Update,
    view: View,
    subscription: Sub,
) where
    State: 'static,
    Message: Send + 'static,
    Boot: iced::application::BootFn<State, Message> + 'static,
    Update: iced::application::UpdateFn<State, Message> + 'static,
    View: for<'a> iced::application::ViewFn<'a, State, Message, iced::Theme, iced::Renderer>
        + 'static,
    Title: iced::application::TitleFn<State> + 'static,
    Sub: Fn(&State) -> iced::Subscription<Message> + 'static,
{
    let t = crate::theme::current_resolved_theme().iced_theme();
    let _ = iced::application(boot, update, view)
        .title(title)
        .subscription(subscription)
        .settings(build_iced_settings())
        .window(build_window_settings(window))
        .theme(move |_: &State| t.clone())
        .run();
}

/// 動的テーマ（状態からテーマを返す関数）でアプリケーションを起動します（Subscription なし）。
pub fn run_app_with_theme<State, Message, Boot, Update, View, Title, ThemeFn>(
    title: Title,
    window: WindowConfig,
    boot: Boot,
    update: Update,
    view: View,
    theme: ThemeFn,
) where
    State: 'static,
    Message: Send + 'static,
    Boot: iced::application::BootFn<State, Message> + 'static,
    Update: iced::application::UpdateFn<State, Message> + 'static,
    View: for<'a> iced::application::ViewFn<'a, State, Message, iced::Theme, iced::Renderer>
        + 'static,
    Title: iced::application::TitleFn<State> + 'static,
    ThemeFn: iced::application::ThemeFn<State, iced::Theme> + 'static,
{
    let _ = iced::application(boot, update, view)
        .title(title)
        .settings(build_iced_settings())
        .window(build_window_settings(window))
        .theme(theme)
        .run();
}
