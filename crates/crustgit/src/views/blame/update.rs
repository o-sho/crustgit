//! 内蔵 Blame 画面の Elm `update` 実装・キーボード購読・外部画面ディスパッチ。

use std::collections::HashMap;
use std::ffi::OsString;

use iced::keyboard::{self, Event as KeyEvent, Key, key::Named};
use iced::widget::operation;
use iced::{Subscription, Task};

use crate::git::command::strip_unc_prefix;
use crate::git::constants::EMPTY_TREE_HASH;
use crate::process::spawn_self_detached;

use super::{
    BlameContextMenuState, BlameHistoryEntry, BlameLoadResult, BlameViewApp, Message, ROW_HEIGHT,
    ViewState, find_matching_lines, parse_line_jump, view,
};

impl BlameViewApp {
    /// 各種イベント（`Message`）を処理し、状態遷移と非同期タスクを返します。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BlameLoaded(req_id, result) => {
                if req_id != self.req_id {
                    return Task::none();
                }
                match result {
                    BlameLoadResult::Ready {
                        lines,
                        commits,
                        format,
                        heat_buckets,
                        max_chars,
                    } => {
                        let tooltip_cache: HashMap<String, String> = commits
                            .iter()
                            .map(|(hash, meta)| {
                                (
                                    hash.clone(),
                                    view::format_commit_tooltip_text(self.lang, meta),
                                )
                            })
                            .collect();
                        let line_no_cache: Vec<String> =
                            lines.iter().map(|l| l.final_line.to_string()).collect();
                        self.find.match_lines = if parse_line_jump(&self.find.query).is_some() {
                            Vec::new()
                        } else {
                            find_matching_lines(&lines, &commits, &self.find.query)
                        };
                        self.find.active_cursor = 0;
                        self.find.has_jumped = false;
                        self.state = ViewState::Ready {
                            lines,
                            commits,
                            format,
                            heat_buckets,
                            max_chars,
                            tooltip_cache,
                            line_no_cache,
                        };
                        if let Some(restore_y) = self.pending_restore_scroll_y.take() {
                            return self.scroll_to_y(restore_y);
                        }
                    }
                    BlameLoadResult::SkippedLargeFile => {
                        self.pending_restore_scroll_y = None;
                        self.state = ViewState::SkippedLargeFile;
                    }
                    BlameLoadResult::SkippedBinary => {
                        self.pending_restore_scroll_y = None;
                        self.state = ViewState::SkippedBinary;
                    }
                    BlameLoadResult::SkippedOversizedLine => {
                        self.pending_restore_scroll_y = None;
                        self.state = ViewState::SkippedOversizedLine;
                    }
                    BlameLoadResult::Error(msg) => {
                        self.pending_restore_scroll_y = None;
                        self.state = ViewState::Error(msg);
                    }
                }
                Task::none()
            }
            Message::Scrolled(vp) => {
                let new_y = vp.absolute_offset().y;
                let h = vp.bounds().height;
                if (self.scroll_offset_y - new_y).abs() > 0.5 {
                    self.scroll_offset_y = new_y;
                }
                if h > 0.0 && (self.viewport_height - h).abs() > 0.5 {
                    self.viewport_height = h;
                }
                Task::none()
            }
            Message::LineSelected(idx) => {
                self.context_menu = None;
                self.selected_line = Some(idx);
                Task::none()
            }
            Message::LineRightClicked(idx) => {
                self.selected_line = Some(idx);
                self.context_menu = Some(BlameContextMenuState {
                    pos: self.cursor_pos,
                    line_idx: idx,
                });
                Task::none()
            }
            Message::CursorMoved(pos) => {
                self.cursor_pos = pos;
                Task::none()
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
                Task::none()
            }
            Message::GoBack => {
                let Some(entry) = self.back_stack.pop() else {
                    return Task::none();
                };
                self.forward_stack.push(BlameHistoryEntry {
                    rel_path: self.rel_path.clone(),
                    rev: self.rev.clone(),
                    scroll_offset_y: self.scroll_offset_y,
                });
                self.rel_path = entry.rel_path;
                self.rev = entry.rev;
                self.pending_restore_scroll_y = Some(entry.scroll_offset_y);
                self.start_load()
            }
            Message::GoForward => {
                let Some(entry) = self.forward_stack.pop() else {
                    return Task::none();
                };
                self.back_stack.push(BlameHistoryEntry {
                    rel_path: self.rel_path.clone(),
                    rev: self.rev.clone(),
                    scroll_offset_y: self.scroll_offset_y,
                });
                self.rel_path = entry.rel_path;
                self.rev = entry.rev;
                self.pending_restore_scroll_y = Some(entry.scroll_offset_y);
                self.start_load()
            }
            Message::Reload => {
                self.pending_restore_scroll_y = Some(self.scroll_offset_y);
                self.start_load()
            }
            Message::BlameParent => {
                self.context_menu = None;
                let Some(meta) = self.selected_commit() else {
                    return Task::none();
                };
                if meta.is_uncommitted {
                    return Task::none();
                }
                let Some((prev_hash, prev_path)) = meta.previous.clone() else {
                    return Task::none();
                };
                self.back_stack.push(BlameHistoryEntry {
                    rel_path: self.rel_path.clone(),
                    rev: self.rev.clone(),
                    scroll_offset_y: self.scroll_offset_y,
                });
                self.forward_stack.clear();
                self.rel_path = prev_path;
                self.rev = Some(prev_hash);
                self.pending_restore_scroll_y = Some(0.0);
                self.start_load()
            }
            Message::ViewCommitDiff => {
                self.context_menu = None;
                let Some(meta) = self.selected_commit() else {
                    return Task::none();
                };
                if meta.is_uncommitted {
                    return Task::none();
                }
                let right_path = if meta.filename.is_empty() {
                    &self.rel_path
                } else {
                    &meta.filename
                };
                let (left_rev, left_label, old_path) = match &meta.previous {
                    Some((prev_hash, prev_path)) => {
                        let short_prev: String = prev_hash.chars().take(7).collect();
                        let old = (prev_path != right_path).then(|| prev_path.clone());
                        (prev_hash.clone(), short_prev, old)
                    }
                    None => (EMPTY_TREE_HASH.to_string(), "(Empty)".to_string(), None),
                };
                let clean_dir = strip_unc_prefix(&self.working_dir);
                let mut args: Vec<OsString> = vec![
                    "--internal-diff".into(),
                    clean_dir.into_os_string(),
                    right_path.clone().into(),
                    "--left-rev".into(),
                    left_rev.into(),
                    "--right-rev".into(),
                    meta.hash.clone().into(),
                    "--left-label".into(),
                    left_label.into(),
                    "--right-label".into(),
                    meta.short_hash.clone().into(),
                ];
                if let Some(old) = old_path {
                    args.push("--old-path".into());
                    args.push(old.into());
                }
                if let Err(e) = spawn_self_detached(&args, None) {
                    crate::logger::log_line("ERROR", &e);
                }
                Task::none()
            }
            Message::OpenCommitInLogs => {
                self.context_menu = None;
                let Some(meta) = self.selected_commit() else {
                    return Task::none();
                };
                if meta.is_uncommitted {
                    return Task::none();
                }
                let clean_dir = strip_unc_prefix(&self.working_dir);
                let args: Vec<OsString> = vec![
                    "logs".into(),
                    clean_dir.into_os_string(),
                    "--target".into(),
                    meta.hash.clone().into(),
                ];
                if let Err(e) = spawn_self_detached(&args, None) {
                    crate::logger::log_line("ERROR", &e);
                }
                Task::none()
            }
            Message::CopyCommitHash(hash) => {
                self.context_menu = None;
                iced::clipboard::write(hash)
            }
            Message::CopyLine(text) => {
                self.context_menu = None;
                iced::clipboard::write(text)
            }
            Message::FindQueryChanged(query) => {
                self.find.query = query;
                self.find_focused = true;
                self.recompute_find_matches();
                Task::none()
            }
            Message::FocusFind => {
                self.find_focused = true;
                operation::focus(self.find_input_id.clone())
            }
            Message::FindSubmit => {
                if let Some(target_idx) = parse_line_jump(&self.find.query) {
                    let clamped = self.clamp_line_index(target_idx);
                    if let Some(idx) = clamped {
                        self.selected_line = Some(idx);
                        return self.scroll_to_line(idx);
                    }
                    return Task::none();
                }
                self.jump_to_next_match()
            }
            Message::FindNext => self.jump_to_next_match(),
            Message::FindPrev => self.jump_to_prev_match(),
            Message::FindClear => {
                self.find.query.clear();
                self.find.match_lines.clear();
                self.find.active_cursor = 0;
                self.find.has_jumped = false;
                self.find_focused = false;
                Task::none()
            }
            Message::EscapePressed => {
                if self.context_menu.is_some() {
                    self.context_menu = None;
                    return Task::none();
                }
                if !self.find.query.is_empty() || self.find_focused {
                    self.find.query.clear();
                    self.find.match_lines.clear();
                    self.find.active_cursor = 0;
                    self.find.has_jumped = false;
                    self.find_focused = false;
                    return Task::none();
                }
                Task::none()
            }
            Message::WindowResized(size) => {
                self.window_width = size.width;
                self.window_height = size.height;
                Task::none()
            }
            Message::CloseRequested => iced::window::latest().and_then(iced::window::close),
        }
    }

    /// キーボードショートカットおよびマウス座標を購読します。
    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            KeyEvent::KeyPressed { key, modifiers, .. } => match key {
                Key::Character(ref c) if modifiers.command() && c.eq_ignore_ascii_case("f") => {
                    Some(Message::FocusFind)
                }
                Key::Named(Named::Enter) if modifiers.shift() => Some(Message::FindPrev),
                Key::Named(Named::Escape) => Some(Message::EscapePressed),
                _ => None,
            },
            _ => None,
        });
        let events = iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMoved(position))
            }
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            _ => None,
        });
        Subscription::batch([keys, events])
    }

    fn recompute_find_matches(&mut self) {
        if parse_line_jump(&self.find.query).is_some() {
            self.find.match_lines.clear();
            self.find.active_cursor = 0;
            self.find.has_jumped = false;
            return;
        }
        if let ViewState::Ready { lines, commits, .. } = &self.state {
            self.find.match_lines = find_matching_lines(lines, commits, &self.find.query);
            self.find.active_cursor = 0;
            self.find.has_jumped = false;
        } else {
            self.find.match_lines.clear();
            self.find.active_cursor = 0;
            self.find.has_jumped = false;
        }
    }

    fn jump_to_next_match(&mut self) -> Task<Message> {
        if self.find.match_lines.is_empty() {
            return Task::none();
        }
        if self.find.has_jumped {
            self.find.active_cursor = (self.find.active_cursor + 1) % self.find.match_lines.len();
        } else {
            self.find.active_cursor = 0;
            self.find.has_jumped = true;
        }
        let line_idx = self.find.match_lines[self.find.active_cursor];
        self.selected_line = Some(line_idx);
        self.scroll_to_line(line_idx)
    }

    fn jump_to_prev_match(&mut self) -> Task<Message> {
        if self.find.match_lines.is_empty() {
            return Task::none();
        }
        self.find.has_jumped = true;
        self.find.active_cursor = if self.find.active_cursor == 0 {
            self.find.match_lines.len() - 1
        } else {
            self.find.active_cursor - 1
        };
        let line_idx = self.find.match_lines[self.find.active_cursor];
        self.selected_line = Some(line_idx);
        self.scroll_to_line(line_idx)
    }

    fn clamp_line_index(&self, idx: usize) -> Option<usize> {
        match &self.state {
            ViewState::Ready { lines, .. } if !lines.is_empty() => Some(idx.min(lines.len() - 1)),
            _ => None,
        }
    }

    fn scroll_to_line(&mut self, line_idx: usize) -> Task<Message> {
        let total = match &self.state {
            ViewState::Ready { lines, .. } => lines.len(),
            _ => 0,
        };
        let max_y = (total as f32 * ROW_HEIGHT - self.viewport_height).max(0.0);
        let target_y = (line_idx.saturating_sub(2) as f32 * ROW_HEIGHT).clamp(0.0, max_y);
        self.scroll_to_y(target_y)
    }

    fn scroll_to_y(&mut self, target_y: f32) -> Task<Message> {
        self.scroll_offset_y = target_y;
        operation::scroll_to(
            self.scroll_id.clone(),
            operation::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }
}
