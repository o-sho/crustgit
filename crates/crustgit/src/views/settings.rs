//! Settings 画面 UI モジュール。
//!
//! Diff / Merge ツールの選択（Built-in, VS Code, WinMerge）および言語設定・保存を UI 上で処理します。

use iced::widget::{button, column, container, radio, row, rule, space, text};
use iced::{Alignment, Element, Length, Task};

use crate::i18n::{Lang, TextKey, tr};
use crate::logger;
use crate::settings::{
    AppSettings, BlameToolKind, DetectedTools, DiffMergeToolKind, detect_external_tools,
};
use crate::theme::{ColorKey, ResolvedTheme, ThemePreference, color};
use crate::views::components::table_utils::ellipsized_text;
use crate::views::info_tooltip;

/// Settings 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 500.0;
/// Settings 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 390.0;

/// Settings 画面のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// 表示言語を変更する。
    LanguageSelected(Lang),
    /// テーマを変更する。
    ThemeSelected(ThemePreference),
    /// Diff / Merge ツールを変更する。
    ToolKindSelected(DiffMergeToolKind),
    /// Blame ツールを変更する。
    BlameToolKindSelected(BlameToolKind),
    /// `%TEMP%` 配下の一時ファイルを削除する。
    ClearTempFiles,
    /// 設定を保存してウィンドウを閉じる。
    Save,
    /// 保存せずにウィンドウを閉じる。
    Cancel,
}

/// Settings 画面ビュー構造体。
pub struct SettingsView {
    /// 編集中のアプリケーション設定。
    settings: AppSettings,
    /// 解決済みテーマのキャッシュ（`view()` / `.theme()` での毎フレーム `resolve()` 呼び出しを回避）。
    resolved_theme: ResolvedTheme,
    /// システム上から自動検出された外部ツール（VS Code / WinMerge）のパス。
    detected: DetectedTools,
    /// 設定保存失敗時や一時ファイル削除結果のステータスメッセージ `(文言, エラーか)`。
    status_message: Option<(String, bool)>,
}

impl SettingsView {
    /// `SettingsView` インスタンスを生成し、外部ツールの検出状態に応じて設定を初期化します。
    pub fn new() -> Self {
        let mut settings = AppSettings::load();
        let detected = detect_external_tools();

        // 選択中の外部ツールがアンインストール等で未検出になっていた場合は Built-in へフォールバックする
        if settings.tool_kind == DiffMergeToolKind::VsCode && detected.vscode.is_none() {
            settings.tool_kind = DiffMergeToolKind::BuiltIn;
        }
        if settings.tool_kind == DiffMergeToolKind::WinMerge && detected.winmerge.is_none() {
            settings.tool_kind = DiffMergeToolKind::BuiltIn;
        }

        let resolved_theme = settings.theme.resolve();

        Self {
            settings,
            resolved_theme,
            detected,
            status_message: None,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::LanguageSelected(lang) => {
                self.settings.language = lang;
                Task::none()
            }
            Message::ThemeSelected(theme) => {
                self.settings.theme = theme;
                self.resolved_theme = theme.resolve();
                Task::none()
            }
            Message::ToolKindSelected(kind) => {
                match kind {
                    DiffMergeToolKind::VsCode if self.detected.vscode.is_none() => {}
                    DiffMergeToolKind::WinMerge if self.detected.winmerge.is_none() => {}
                    _ => {
                        self.settings.tool_kind = kind;
                    }
                }
                Task::none()
            }
            Message::BlameToolKindSelected(kind) => {
                self.settings.blame_tool = kind;
                Task::none()
            }
            Message::ClearTempFiles => {
                match crate::temp_files::clear_all_temp_files() {
                    Ok(0) => {
                        self.status_message = Some((
                            tr(self.settings.language, TextKey::SettingsTempFilesNone).to_string(),
                            false,
                        ));
                    }
                    Ok(count) => {
                        logger::log_line("SETTINGS", &format!("Cleared {count} temp file(s)"));
                        self.status_message = Some((
                            crate::i18n::tr_temp_files_cleared(self.settings.language, count),
                            false,
                        ));
                    }
                    Err(e) => {
                        logger::log_line("ERROR", &format!("Failed to clear temp files: {e}"));
                        self.status_message = Some((e, true));
                    }
                }
                Task::none()
            }
            Message::Save => {
                let mut latest = AppSettings::load();
                latest.language = self.settings.language;
                latest.theme = self.settings.theme;
                latest.tool_kind = self.settings.tool_kind;
                latest.blame_tool = self.settings.blame_tool;
                match latest.save() {
                    Ok(()) => {
                        self.settings = latest;
                        logger::log_line(
                            "SETTINGS",
                            &format!(
                                "Saved tool_kind={:?}, blame_tool={:?}",
                                self.settings.tool_kind, self.settings.blame_tool
                            ),
                        );
                        iced::window::latest().and_then(iced::window::close)
                    }
                    Err(e) => {
                        logger::log_line("ERROR", &e);
                        self.status_message = Some((e, true));
                        Task::none()
                    }
                }
            }
            Message::Cancel => iced::window::latest().and_then(iced::window::close),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let resolved_theme = self.resolved_theme;

        let lang_row = row![
            text(tr(self.settings.language, TextKey::SettingsLanguageLabel))
                .size(13)
                .width(Length::Fixed(120.0)),
            radio(
                "日本語",
                Lang::Ja,
                Some(self.settings.language),
                Message::LanguageSelected
            )
            .size(15)
            .text_size(13),
            radio(
                "English",
                Lang::En,
                Some(self.settings.language),
                Message::LanguageSelected
            )
            .size(15)
            .text_size(13),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let theme_row = row![
            text(tr(self.settings.language, TextKey::SettingsThemeLabel))
                .size(13)
                .width(Length::Fixed(120.0)),
            radio(
                tr(self.settings.language, TextKey::SettingsThemeSystem),
                ThemePreference::System,
                Some(self.settings.theme),
                Message::ThemeSelected,
            )
            .size(15)
            .text_size(13),
            radio(
                tr(self.settings.language, TextKey::SettingsThemeDark),
                ThemePreference::Dark,
                Some(self.settings.theme),
                Message::ThemeSelected,
            )
            .size(15)
            .text_size(13),
            radio(
                tr(self.settings.language, TextKey::SettingsThemeLight),
                ThemePreference::Light,
                Some(self.settings.theme),
                Message::ThemeSelected,
            )
            .size(15)
            .text_size(13),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let vscode_status: Element<'_, Message> = match &self.detected.vscode {
            Some(p) => {
                let full_path = p.display().to_string();
                let label = ellipsized_text(format!("[Detected: {full_path}]"))
                    .size(12)
                    .width(Length::Fill)
                    .color(color(resolved_theme, ColorKey::TextSecondary));
                info_tooltip(label, full_path)
            }
            None => text(tr(self.settings.language, TextKey::SettingsNotDetected))
                .size(12)
                .color(color(resolved_theme, ColorKey::TextMuted))
                .into(),
        };

        let winmerge_status: Element<'_, Message> = match &self.detected.winmerge {
            Some(p) => {
                let full_path = p.display().to_string();
                let label = ellipsized_text(format!("[Detected: {full_path}]"))
                    .size(12)
                    .width(Length::Fill)
                    .color(color(resolved_theme, ColorKey::TextSecondary));
                info_tooltip(label, full_path)
            }
            None => text(tr(self.settings.language, TextKey::SettingsNotDetected))
                .size(12)
                .color(color(resolved_theme, ColorKey::TextMuted))
                .into(),
        };

        let tools_col = column![
            text(tr(
                self.settings.language,
                TextKey::SettingsDiffMergeToolLabel
            ))
            .size(13),
            radio(
                tr(self.settings.language, TextKey::SettingsBuiltInViewer),
                DiffMergeToolKind::BuiltIn,
                Some(self.settings.tool_kind),
                Message::ToolKindSelected,
            )
            .size(15)
            .text_size(13),
            row![
                radio(
                    "VS Code",
                    DiffMergeToolKind::VsCode,
                    Some(self.settings.tool_kind),
                    Message::ToolKindSelected,
                )
                .size(15)
                .text_size(13)
                .width(Length::Fixed(96.0)),
                vscode_status,
            ]
            .spacing(8)
            .width(Length::Fill)
            .align_y(Alignment::Center),
            row![
                radio(
                    "WinMerge",
                    DiffMergeToolKind::WinMerge,
                    Some(self.settings.tool_kind),
                    Message::ToolKindSelected,
                )
                .size(15)
                .text_size(13)
                .width(Length::Fixed(96.0)),
                winmerge_status,
            ]
            .spacing(8)
            .width(Length::Fill)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        let blame_tools_col = column![
            text(tr(self.settings.language, TextKey::SettingsBlameToolLabel)).size(13),
            radio(
                tr(self.settings.language, TextKey::SettingsBuiltInViewer),
                BlameToolKind::BuiltIn,
                Some(self.settings.blame_tool),
                Message::BlameToolKindSelected,
            )
            .size(15)
            .text_size(13),
            radio(
                tr(self.settings.language, TextKey::SettingsBlameGitGui),
                BlameToolKind::GitGui,
                Some(self.settings.blame_tool),
                Message::BlameToolKindSelected,
            )
            .size(15)
            .text_size(13),
        ]
        .spacing(8);

        let temp_files_col = column![
            row![
                text(tr(self.settings.language, TextKey::SettingsTempFilesLabel))
                    .size(13)
                    .width(Length::Fixed(120.0)),
                button(
                    text(tr(
                        self.settings.language,
                        TextKey::SettingsClearTempFilesButton
                    ))
                    .size(13),
                )
                .padding([5, 12])
                .on_press(Message::ClearTempFiles),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
            text(tr(
                self.settings.language,
                TextKey::SettingsClearTempFilesNote
            ))
            .size(11)
            .color(color(resolved_theme, ColorKey::TextMuted)),
        ]
        .spacing(4);

        let status_elem: Element<'_, Message> = if let Some((msg, is_error)) = &self.status_message
        {
            let key = if *is_error {
                ColorKey::TextError
            } else {
                ColorKey::TextSecondary
            };
            text(msg).size(12).color(color(resolved_theme, key)).into()
        } else {
            space::horizontal().into()
        };

        let footer = row![
            status_elem,
            space::horizontal(),
            button(text(tr(self.settings.language, TextKey::SaveButton)).size(13))
                .padding([6, 14])
                .on_press(Message::Save),
            button(text(tr(self.settings.language, TextKey::CancelButton)).size(13))
                .padding([6, 14])
                .on_press(Message::Cancel),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let content = column![
            lang_row,
            theme_row,
            rule::horizontal(1),
            tools_col,
            blame_tools_col,
            rule::horizontal(1),
            temp_files_col,
            space::vertical(),
            rule::horizontal(1),
            footer,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// Settings 画面を起動します。
pub fn run_settings_view() {
    crate::app_runner::run_app_with_theme(
        "CrustGit - Settings",
        crate::app_runner::WindowConfig::new(iced::Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        )),
        || (SettingsView::new(), iced::Task::none()),
        SettingsView::update,
        SettingsView::view,
        |s: &SettingsView| s.resolved_theme.iced_theme(),
    );
}
