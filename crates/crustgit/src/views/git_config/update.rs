//! Git Config 閲覧画面の状態遷移・イベント処理。

use std::collections::HashMap;
use std::path::PathBuf;

use iced::keyboard::{self, key::Named};
use iced::mouse;
use iced::{Pixels, Point, Size, Subscription, Task, event};

use crate::i18n::{TextKey, tr};
use crate::process::open_in_explorer;
use crate::views::components::table_utils::{app_default_font, measure_text_width};
use crate::views::{load_last_cursor, store_last_cursor};

use super::data::load_git_config;
use super::{
    ConfigColTarget, ConfigTab, ConfigTableColumns, ContextMenuState, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, GitConfigView, Message,
};

impl GitConfigView {
    /// ビュー状態を初期化し、バックグラウンドで `git config` の読み込みを開始します。
    pub fn new(working_dir: PathBuf) -> (Self, Task<Message>) {
        let view = Self {
            lang: crate::settings::AppSettings::load().language,
            working_dir: working_dir.clone(),
            is_git_repo: false,
            is_loading: true,
            request_id: 1,
            active_tab: ConfigTab::Active,
            filter_text: String::new(),
            snapshot: None,
            all_active: Vec::new(),
            all_local: Vec::new(),
            all_global: Vec::new(),
            all_system: Vec::new(),
            filtered_active: Vec::new(),
            filtered_local: Vec::new(),
            filtered_global: Vec::new(),
            filtered_system: Vec::new(),
            selected_index: None,
            context_menu: None,
            error_message: None,
            table_cols: ConfigTableColumns::new(DEFAULT_WINDOW_WIDTH - 16.0),
            body_scroll_id: iced::widget::Id::unique(),
            scroll_offsets_y: HashMap::new(),
            viewport_height: (DEFAULT_WINDOW_HEIGHT - 140.0).max(120.0),
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        };
        let request_id = view.request_id;
        let task = Task::perform(
            async move { load_git_config(&working_dir) },
            move |result| Message::Loaded { request_id, result },
        );
        (view, task)
    }

    /// メッセージに応じて状態を更新し、必要な非同期タスクを返します。
    pub fn update(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::Loaded { request_id, result } => {
                if request_id != self.request_id {
                    return Task::none();
                }
                self.is_loading = false;
                match result {
                    Ok(snapshot) => {
                        self.is_git_repo = snapshot.is_git_repo;
                        self.working_dir = snapshot.working_dir.clone();
                        self.snapshot = Some(snapshot);
                        if !self.is_git_repo && self.active_tab == ConfigTab::Local {
                            self.active_tab = ConfigTab::Active;
                        }
                        self.rebuild_sorted_indices();
                        self.rebuild_filtered();
                        self.error_message = None;
                    }
                    Err(err) => {
                        self.error_message = Some(err);
                    }
                }
                Task::none()
            }
            Message::Refresh => {
                if self.is_loading {
                    return Task::none();
                }
                self.is_loading = true;
                self.request_id += 1;
                let request_id = self.request_id;
                self.context_menu = None;
                self.error_message = None;
                let dir = self.working_dir.clone();
                Task::perform(async move { load_git_config(&dir) }, move |result| {
                    Message::Loaded { request_id, result }
                })
            }
            Message::FilterChanged(text) => {
                self.filter_text = text;
                self.apply_filter_reset()
            }
            Message::ClearFilter => {
                self.filter_text.clear();
                self.apply_filter_reset()
            }
            Message::SelectTab(tab) => {
                if !self.is_git_repo && tab == ConfigTab::Local {
                    return Task::none();
                }
                if self.active_tab != tab {
                    self.active_tab = tab;
                }
                self.selected_index = None;
                self.context_menu = None;
                let target_y = *self.scroll_offsets_y.get(&tab).unwrap_or(&0.0);
                let reset_x = self.table_cols.reset_scroll_x();
                let scroll_y = iced::widget::operation::scroll_to(
                    self.body_scroll_id.clone(),
                    iced::widget::operation::AbsoluteOffset {
                        x: 0.0,
                        y: target_y,
                    },
                );
                Task::batch([reset_x, scroll_y])
            }
            other => self.update_secondary(other),
        }
    }

    /// フィルタ更新・クリア時の共通処理（選択・メニュー解除、再フィルタ、縦スクロール位置リセット）を行います。
    fn apply_filter_reset(&mut self) -> Task<Message> {
        self.selected_index = None;
        self.context_menu = None;
        self.rebuild_filtered();
        self.scroll_offsets_y.insert(self.active_tab, 0.0);
        iced::widget::operation::scroll_to(
            self.body_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset {
                x: self.table_cols.scroll_offset_x,
                y: 0.0,
            },
        )
    }

    /// 行選択・コンテキストメニュー・コピー・スクロール・カラムリサイズ等の副次メッセージを処理します。
    fn update_secondary(&mut self, msg: Message) -> Task<Message> {
        match msg {
            Message::RowSelected(index) => {
                self.selected_index = Some(index);
                self.context_menu = None;
                Task::none()
            }
            Message::RowRightClicked(index) => {
                if index < self.current_entries().len() {
                    self.selected_index = Some(index);
                    let pos = load_last_cursor().unwrap_or(Point::new(100.0, 100.0));
                    self.context_menu = Some(ContextMenuState {
                        row_index: index,
                        position: pos,
                    });
                }
                Task::none()
            }
            Message::ClearSelection => {
                self.selected_index = None;
                self.context_menu = None;
                Task::none()
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::CopyKey(t) | Message::CopyValue(t) | Message::CopyKeyValue(t) => {
                self.context_menu = None;
                iced::clipboard::write(t)
            }
            Message::OpenOriginInExplorer(origin_path) => {
                self.context_menu = None;
                match origin_path {
                    Some(path) if path.exists() => {
                        if let Err(err) = open_in_explorer(&path, true) {
                            self.error_message = Some(format!(
                                "Failed to open config file in Explorer ({}): {err}",
                                path.display()
                            ));
                        }
                    }
                    Some(path) => {
                        self.error_message = Some(format!(
                            "{}\n{}",
                            tr(self.lang, TextKey::GitConfigFileNotFound),
                            path.display()
                        ));
                    }
                    None => {
                        self.error_message =
                            Some(tr(self.lang, TextKey::GitConfigFileNotFound).to_string());
                    }
                }
                Task::none()
            }
            Message::DismissError => {
                self.error_message = None;
                Task::none()
            }
            Message::CopyError(t) => iced::clipboard::write(t),
            Message::TableScrolled(vp) => {
                let offset = vp.absolute_offset();
                let bounds = vp.bounds();
                let prev_y = *self.scroll_offsets_y.get(&self.active_tab).unwrap_or(&0.0);
                let y_changed = (offset.y - prev_y).abs() >= 0.5;
                let height_changed =
                    bounds.height > 1.0 && (bounds.height - self.viewport_height).abs() >= 0.5;
                let header_task = self.table_cols.on_body_scrolled(&vp);
                if !y_changed && !height_changed && header_task.is_none() {
                    return Task::none();
                }
                if height_changed {
                    self.viewport_height = bounds.height;
                }
                if y_changed {
                    self.scroll_offsets_y.insert(self.active_tab, offset.y);
                }
                header_task.unwrap_or_else(Task::none)
            }
            Message::ColResizePressed(target) => {
                let cursor_x = load_last_cursor().map(|p| p.x).unwrap_or(0.0);
                // `self.table_cols` の可変借用と衝突しないよう、`self.current_entries()` ではなく
                // フィールド単位の借用でスライスを取得する
                let indices = match self.active_tab {
                    ConfigTab::Active => self.filtered_active.as_slice(),
                    ConfigTab::Local => self.filtered_local.as_slice(),
                    ConfigTab::Global => self.filtered_global.as_slice(),
                    ConfigTab::System => self.filtered_system.as_slice(),
                };
                let all_entries = self
                    .snapshot
                    .as_ref()
                    .map(|s| s.entries.as_slice())
                    .unwrap_or(&[]);
                let show_badge = self.active_tab == ConfigTab::Active;
                let font = app_default_font();
                self.table_cols
                    .on_handle_pressed(target, cursor_x, self.window_size.width, |c| {
                        measure_column_max_width(all_entries, indices, c, show_badge, font)
                    });
                Task::none()
            }
            Message::CursorMoved(pos) => {
                self.table_cols.on_cursor_moved(pos.x);
                Task::none()
            }
            Message::MouseReleased => {
                self.table_cols.on_mouse_released();
                Task::none()
            }
            Message::WindowResized(size) => {
                self.window_size = size;
                self.table_cols
                    .on_window_resized((size.width - 16.0).max(200.0));
                Task::none()
            }
            Message::EscapePressed => {
                if self.error_message.is_some() {
                    self.error_message = None;
                } else if self.context_menu.is_some() {
                    self.context_menu = None;
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// ドラッグ中のみカーソル移動・ボタン解放イベントを購読する Subscription を返します。
    pub fn subscription(&self) -> Subscription<Message> {
        if self.table_cols.dragging.is_some() {
            event::listen_with(listen_events_dragging)
        } else {
            event::listen_with(listen_events_idle)
        }
    }
}

/// 指定カラムの見出し・全表示行のテキスト幅から自動フィット用の最大幅（px）を算出します。
pub(super) fn measure_column_max_width(
    entries: &[super::data::GitConfigEntry],
    indices: &[usize],
    target: ConfigColTarget,
    show_badge: bool,
    font: iced::Font,
) -> f32 {
    let size = Pixels(13.0);
    let mut max_w: f32 = match target {
        ConfigColTarget::Key => measure_text_width("Key", font, size) + 20.0,
        ConfigColTarget::Value => measure_text_width("Value", font, size) + 20.0,
    };
    let badge_extra = if show_badge { 28.0 } else { 0.0 };
    for &idx in indices {
        let entry = &entries[idx];
        let w = match target {
            ConfigColTarget::Key => measure_text_width(&entry.key, font, size) + 16.0,
            ConfigColTarget::Value => {
                measure_text_width(&entry.display_value, font, size) + 16.0 + badge_extra
            }
        };
        if w > max_w {
            max_w = w;
        }
    }
    max_w.clamp(100.0, 2000.0).ceil()
}

/// 通常時（非ドラッグ時）のグローバルイベントリスナー。
pub(super) fn listen_events_idle(
    event: iced::Event,
    status: event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(kb_event) => map_keyboard_event(&kb_event, status),
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// カラムリサイズのドラッグ中に使用するグローバルイベントリスナー。
pub(super) fn listen_events_dragging(
    event: iced::Event,
    status: event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(kb_event) => map_keyboard_event(&kb_event, status),
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// キーボードイベントを画面メッセージへ変換します（`Escape` / 未処理の `F5`）。
fn map_keyboard_event(kb_event: &keyboard::Event, status: event::Status) -> Option<Message> {
    let keyboard::Event::KeyPressed { key, .. } = kb_event else {
        return None;
    };
    match key {
        keyboard::Key::Named(Named::Escape) => Some(Message::EscapePressed),
        keyboard::Key::Named(Named::F5) if status == event::Status::Ignored => {
            Some(Message::Refresh)
        }
        _ => None,
    }
}
