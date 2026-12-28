//! `GIT_ASKPASS` / `SSH_ASKPASS` 認証プロンプトダイアログビュー。
//!
//! Git コマンド実行時に認証（ユーザー名・パスワード・パスフレーズ等）が要求された際、
//! セキュアな一括入力 GUI ダイアログを表示して入力を標準出力経由で返します。

use std::sync::{Arc, Mutex};

use iced::keyboard::{self, Key};
use iced::widget::{button, column, container, operation, row, rule, space, text, text_input, Id};
use iced::{Alignment, Element, Length, Subscription, Task};

use crate::fonts::load_app_fonts_with_default;
use crate::i18n::{tr, Lang, TextKey};

/// ASKPASS 認証ダイアログのデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 440.0;
/// ASKPASS 認証ダイアログのデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 160.0;

/// ASKPASS 認証ダイアログのメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// 入力欄の変更。
    InputChanged(String),
    /// 入力確定（Enter または Authenticate ボタン）。
    Submit,
    /// キャンセル（Escape または Cancel ボタン）。
    Cancel,
}

/// ASKPASS 認証ダイアログ構造体。
pub struct AskpassView {
    /// Git / SSH から渡されたプロンプト文字列。
    prompt: String,
    /// ユーザーが入力した認証情報（ユーザー名またはパスワード）。
    input: String,
    /// ユーザー名入力（マスクなし）かどうか。
    is_username: bool,
    /// テキストボックスの ID（起動時自動フォーカス用）。
    input_id: Id,
    /// 確定結果（`Some`）またはキャンセル（`None`）を呼び出し元へ返す共有スロット。
    result: Arc<Mutex<Option<String>>>,
    /// UI 表示言語。
    lang: Lang,
}

impl AskpassView {
    /// 新しい `AskpassView` を生成し、プロンプト内容から入力マスク有無を判定します。
    pub fn new(prompt: String, result: Arc<Mutex<Option<String>>>) -> Self {
        let is_username = is_username_prompt(&prompt);
        Self {
            prompt,
            input: String::new(),
            is_username,
            input_id: Id::unique(),
            result,
            lang: crate::settings::AppSettings::load().language,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::InputChanged(val) => {
                self.input = val;
                Task::none()
            }
            Message::Submit => {
                if let Ok(mut guard) = self.result.lock() {
                    *guard = Some(self.input.clone());
                }
                iced::window::latest().and_then(iced::window::close)
            }
            Message::Cancel => {
                if let Ok(mut guard) = self.result.lock() {
                    *guard = None;
                }
                iced::window::latest().and_then(iced::window::close)
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: Key::Named(keyboard::key::Named::Escape),
                ..
            } => Some(Message::Cancel),
            _ => None,
        })
    }

    fn view(&self) -> Element<'_, Message> {
        let input_box = text_input("", &self.input)
            .id(self.input_id.clone())
            .size(13)
            .secure(!self.is_username)
            .on_input(Message::InputChanged)
            .on_submit(Message::Submit)
            .width(Length::Fill);

        let footer = row![
            space::horizontal(),
            button(text(tr(self.lang, TextKey::AuthenticateButton)).size(13))
                .padding([6, 14])
                .on_press(Message::Submit),
            button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                .padding([6, 14])
                .on_press(Message::Cancel),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        container(
            column![
                text(&self.prompt).size(13),
                input_box,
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

/// ASKPASS 認証ダイアログを起動し、入力結果（キャンセル時は `None`）を返します。
pub fn run_askpass_view(prompt: String) -> Option<String> {
    let result = Arc::new(Mutex::new(None));
    let result_clone = Arc::clone(&result);

    let _ = iced::application(
        move || {
            let view = AskpassView::new(prompt.clone(), Arc::clone(&result_clone));
            let focus_task = operation::focus(view.input_id.clone());
            (view, focus_task)
        },
        AskpassView::update,
        AskpassView::view,
    )
    .title("Authentication Required")
    .subscription(AskpassView::subscription)
    .settings({
        let (app_fonts, default_font) = load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        resizable: false,
        ..Default::default()
    })
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &AskpassView| t.clone()
    })
    .run();

    result.lock().ok().and_then(|g| g.clone())
}

/// プロンプト文字列がユーザー名要求かを判定します（パスワードマスク表示の判定に使用）。
pub fn is_username_prompt(prompt: &str) -> bool {
    let lower = prompt.to_ascii_lowercase();
    lower.contains("username") || lower.contains("user name")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// askpass のプロンプト文字列がユーザー名入力要求かどうかを判定できることを検証する。
    #[test]
    fn test_is_username_prompt() {
        // ユーザー名プロンプトは true
        assert!(is_username_prompt("Username for 'https://github.com':"));
        // パスワード / SSH パスフレーズプロンプトは false
        assert!(!is_username_prompt("Password for 'https://user@github.com':"));
        assert!(!is_username_prompt("Enter passphrase for key '/c/Users/foo/.ssh/id_ed25519':"));
    }
}
