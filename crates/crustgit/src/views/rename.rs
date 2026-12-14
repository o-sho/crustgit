//! 単一ファイル/フォルダのリネームダイアログビュー。
//!
//! エクスプローラーの右クリックメニュー `Rename...` から起動され、
//! 追跡済みアイテムは `git mv -f`、未追跡アイテムは `std::fs::rename` でリネームします。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use iced::keyboard::{self, Key};
use iced::widget::{
    button, column, container, operation, row, rule, space, text, text_input, tooltip, Id,
};
use iced::{Alignment, Element, Length, Subscription, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git_runner::{new_git_command, strip_unc_prefix};
use crate::i18n::{tr, TextKey};
use crate::views::badge_container;

/// Rename ダイアログのデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 480.0;
/// Rename ダイアログのデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 180.0;
/// Rename ダイアログの最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 380.0;
/// Rename ダイアログの最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 180.0;
/// `From:` 表示で省略を開始する最大文字数。
const MAX_DISPLAY_PATH_CHARS: usize = 56;

/// リネームダイアログのメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// 新しいパスの入力変更。
    NewPathChanged(String),
    /// リネーム実行。
    Execute,
    /// 上書き確認ダイアログで上書きを確定。
    ConfirmOverwrite,
    /// 上書き確認ダイアログをキャンセル。
    CancelOverwrite,
    /// ダイアログをキャンセルして閉じる。
    Cancel,
}

/// リネームダイアログビュー構造体。
pub struct RenameView {
    /// リポジトリのルート作業ディレクトリ（`\\?\` プレフィックス除去済み）。
    working_dir: PathBuf,
    /// リネーム元のリポジトリ相対パス（スラッシュ区切り）。
    old_rel_path: String,
    /// ユーザーが編集中の新しい相対パス。
    new_path: String,
    /// テキストボックスの ID（起動時自動フォーカス用）。
    input_id: Id,
    /// リネーム失敗時のエラーメッセージ。
    error_msg: Option<String>,
    /// 移動先に既存ファイルが存在する場合の上書き確認対象パス。
    confirm_overwrite_target: Option<String>,
    /// UI 表示言語（`AppSettings` から読み込み）。
    lang: crate::i18n::Lang,
}

impl RenameView {
    /// 作業ディレクトリと対象パスから相対パスを解決し、新しい `RenameView` を生成します。
    pub fn new(working_dir: PathBuf, anchor_path: PathBuf) -> Self {
        // UNC 拡張プレフィックス（\\?\）を除去してから相対パスを算出する
        let clean_wd = strip_unc_prefix(&working_dir);
        let clean_anchor = strip_unc_prefix(&anchor_path);
        let rel = clean_anchor
            .strip_prefix(&clean_wd)
            .ok()
            .and_then(|p| p.to_str())
            .map(|s| s.replace('\\', "/"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                clean_anchor
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });

        Self {
            working_dir: clean_wd,
            new_path: rel.clone(),
            old_rel_path: rel,
            input_id: Id::unique(),
            error_msg: None,
            confirm_overwrite_target: None,
            lang: crate::settings::AppSettings::load().language,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::NewPathChanged(val) => {
                self.new_path = val;
                self.error_msg = None;
                self.confirm_overwrite_target = None;
                Task::none()
            }
            Message::Execute => self.execute_rename(false),
            Message::ConfirmOverwrite => self.execute_rename(true),
            Message::CancelOverwrite => {
                self.confirm_overwrite_target = None;
                Task::none()
            }
            Message::Cancel => {
                if self.confirm_overwrite_target.is_some() {
                    self.confirm_overwrite_target = None;
                    Task::none()
                } else {
                    iced::window::latest().and_then(iced::window::close)
                }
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

    /// 入力された新しいパスへリネームを実行し、成功時はウィンドウを閉じます。
    fn execute_rename(&mut self, confirmed_overwrite: bool) -> Task<Message> {
        let target = self.new_path.trim().replace('\\', "/");
        if target.is_empty() || target == self.old_rel_path {
            return iced::window::latest().and_then(iced::window::close);
        }

        if Path::new(&target).is_absolute()
            || Path::new(&target)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            self.error_msg = Some(tr(self.lang, TextKey::RenameTargetOutsideRepo).to_string());
            return Task::none();
        }

        let dest_abs = self.working_dir.join(&target);
        let is_case_rename = target.to_lowercase() == self.old_rel_path.to_lowercase();
        if !is_case_rename && dest_abs.is_dir() {
            self.error_msg = Some(crate::i18n::tr_rename_dest_is_dir(self.lang, &target));
            return Task::none();
        }
        if !confirmed_overwrite && !is_case_rename && dest_abs.exists() {
            self.confirm_overwrite_target = Some(target);
            return Task::none();
        }
        self.confirm_overwrite_target = None;

        if let Some(parent) = dest_abs.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                self.error_msg = Some(format!("Failed to create parent directory: {e}"));
                return Task::none();
            }
        }

        let is_tracked = is_path_tracked(&self.working_dir, &self.old_rel_path);
        let res = if is_tracked {
            let mut cmd = new_git_command(&self.working_dir, false);
            cmd.args(["mv", "-f", "--", &self.old_rel_path, &target])
                .stdin(Stdio::null());
            match cmd.output() {
                Ok(out) if out.status.success() => Ok(()),
                Ok(out) => {
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    Err(if err.is_empty() {
                        format!("git mv failed (exit {:?})", out.status.code())
                    } else {
                        err
                    })
                }
                Err(e) => Err(format!("Failed to run git mv: {e}")),
            }
        } else {
            let src_abs = self.working_dir.join(&self.old_rel_path);
            if is_case_rename {
                let tmp_abs = src_abs.with_file_name(format!(
                    ".crustgit_tmp_rename_{}",
                    std::process::id()
                ));
                match std::fs::rename(&src_abs, &tmp_abs) {
                    Ok(()) => match std::fs::rename(&tmp_abs, &dest_abs) {
                        Ok(()) => Ok(()),
                        Err(e) => {
                            let _ = std::fs::rename(&tmp_abs, &src_abs);
                            Err(format!("Failed to rename: {e}"))
                        }
                    },
                    Err(e) => Err(format!("Failed to rename: {e}")),
                }
            } else {
                std::fs::rename(&src_abs, &dest_abs).map_err(|e| format!("Failed to rename: {e}"))
            }
        };

        match res {
            Ok(()) => iced::window::latest().and_then(iced::window::close),
            Err(e) => {
                self.error_msg = Some(e);
                Task::none()
            }
        }
    }
    fn view(&self) -> Element<'_, Message> {
        let display_old_path = truncate_middle(&self.old_rel_path, MAX_DISPLAY_PATH_CHARS);
        let mut content = column![
            text(format!("From: {display_old_path}")).size(13),
            row![
                text("To:").size(13),
                tooltip(
                    text(icons::HELP.to_string())
                        .font(ICON_FONT)
                        .size(14)
                        .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextMuted)),
                    container(text(tr(self.lang, TextKey::RenamePathTooltip)).size(12))
                        .padding([6, 8])
                        .style(container::rounded_box),
                    tooltip::Position::Bottom,
                ),
                text_input("", &self.new_path)
                    .id(self.input_id.clone())
                    .on_input(Message::NewPathChanged)
                    .on_submit(Message::Execute)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10);

        if let Some(err) = &self.error_msg {
            let t = crate::theme::current_resolved_theme();
            content = content.push(
                badge_container(
                    text(err).size(12).color(crate::theme::color(t, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(t, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }

        if let Some(target_path) = &self.confirm_overwrite_target {
            let t = crate::theme::current_resolved_theme();
            let prompt = tr(self.lang, TextKey::ConfirmOverwritePrompt)
                .replace("{path}", target_path);
            content = content.push(
                badge_container(
                    text(prompt).size(12).color(crate::theme::color(t, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(t, crate::theme::ColorKey::BadgeWarningBg),
                )
                .width(Length::Fill),
            );
        }

        let footer = if self.confirm_overwrite_target.is_some() {
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::OverwriteButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::ConfirmOverwrite),
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::CancelOverwrite),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        } else {
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::RenameButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::Execute),
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::Cancel),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        };

        container(
            column![
                content,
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

/// 長いパス文字列の中央を `...` で省略します。
fn truncate_middle(s: &str, max_chars: usize) -> String {
    let char_count = s.chars().count();
    if char_count <= max_chars || max_chars <= 5 {
        return s.to_string();
    }
    let head_len = (max_chars - 3) / 2;
    let tail_len = max_chars - 3 - head_len;
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

/// 指定パスが Git のインデックスで追跡されているかを `git ls-files --error-unmatch` で判定します。
fn is_path_tracked(working_dir: &Path, rel_path: &str) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["ls-files", "--error-unmatch", "--", rel_path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// リネームダイアログを `iced` アプリケーションとして起動します。
pub fn run_rename_view(working_dir: PathBuf, anchor_path: PathBuf) {
    let _ = iced::application(
        move || {
            let view = RenameView::new(working_dir.clone(), anchor_path.clone());
            let focus_task = operation::focus(view.input_id.clone());
            (view, focus_task)
        },
        RenameView::update,
        RenameView::view,
    )
    .title("CrustGit - Rename / Move")
    .subscription(RenameView::subscription)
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
        min_size: Some(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        ..Default::default()
    })
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &RenameView| t.clone()
    })
    .run();
}
