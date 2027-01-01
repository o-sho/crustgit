//! 内蔵簡易 Merge ビューアの Elm `update` およびイベント購読。

use iced::Task;
use iced::widget::{operation, text_editor};

use super::{ConflictResolution, ConflictResolutionKind, MergeChunk, MergeViewApp, Message};

impl MergeViewApp {
    fn scroll_to_conflict_index(&mut self, target_index: usize) -> Task<Message> {
        let Some(&y) = self.conflict_y_map.get(&target_index) else {
            return Task::none();
        };
        let max_y = (self.total_content_height - self.viewport_height).max(0.0);
        let target_y = (y - 40.0).clamp(0.0, max_y);
        self.scroll_offset_y = target_y;
        operation::scroll_to(
            self.scroll_id.clone(),
            operation::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }

    /// Elm `update` 関数。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SelectResolution(target_idx, kind) => {
                for chunk in &mut self.chunks {
                    if let MergeChunk::Conflict {
                        index,
                        ours,
                        theirs,
                        resolution,
                        ..
                    } = chunk
                        && *index == target_idx
                    {
                        match kind {
                            ConflictResolutionKind::Ours => {
                                *resolution = Some(ConflictResolution::Ours);
                            }
                            ConflictResolutionKind::Theirs => {
                                *resolution = Some(ConflictResolution::Theirs);
                            }
                            ConflictResolutionKind::Both => {
                                *resolution = Some(ConflictResolution::Both);
                            }
                            ConflictResolutionKind::Manual => {
                                let mut initial = ours.join("\n");
                                if !theirs.is_empty() {
                                    if !initial.is_empty() {
                                        initial.push('\n');
                                    }
                                    initial.push_str(&theirs.join("\n"));
                                }
                                self.manual_editors
                                    .insert(target_idx, text_editor::Content::with_text(&initial));
                                *resolution = Some(ConflictResolution::Manual(initial));
                            }
                        }
                        break;
                    }
                }
                self.rebuild_layout_cache();
                Task::none()
            }
            Message::ManualEditorAction(target_idx, action) => {
                if let Some(content) = self.manual_editors.get_mut(&target_idx) {
                    content.perform(action);
                    let updated_text = content.text();
                    for chunk in &mut self.chunks {
                        if let MergeChunk::Conflict {
                            index, resolution, ..
                        } = chunk
                            && *index == target_idx
                        {
                            *resolution = Some(ConflictResolution::Manual(updated_text));
                            break;
                        }
                    }
                }
                Task::none()
            }
            Message::PrevConflict => {
                if self.unresolved_indices.is_empty() {
                    return Task::none();
                }
                self.active_conflict_cursor = if self.active_conflict_cursor == 0 {
                    self.unresolved_indices.len() - 1
                } else {
                    self.active_conflict_cursor - 1
                };
                let target = self.unresolved_indices[self.active_conflict_cursor];
                self.scroll_to_conflict_index(target)
            }
            Message::NextConflict => {
                if self.unresolved_indices.is_empty() {
                    return Task::none();
                }
                self.active_conflict_cursor =
                    (self.active_conflict_cursor + 1) % self.unresolved_indices.len();
                let target = self.unresolved_indices[self.active_conflict_cursor];
                self.scroll_to_conflict_index(target)
            }
            Message::Scrolled(vp) => {
                let new_y = vp.absolute_offset().y;
                let w = vp.bounds().width;
                let h = vp.bounds().height;
                if (self.scroll_offset_y - new_y).abs() > 0.5 {
                    self.scroll_offset_y = new_y;
                }
                if w > 0.0 && (self.viewport_width - w).abs() > 0.5 {
                    self.viewport_width = w;
                }
                if h > 0.0 && (self.viewport_height - h).abs() > 0.5 {
                    self.viewport_height = h;
                }
                Task::none()
            }
            Message::RequestReloadZdiff3 => {
                let has_edits = self.chunks.iter().any(|c| {
                    matches!(
                        c,
                        MergeChunk::Conflict {
                            resolution: Some(_),
                            ..
                        }
                    )
                });
                if has_edits {
                    self.confirm_zdiff3 = true;
                } else {
                    self.reload_with_zdiff3();
                }
                Task::none()
            }
            Message::ConfirmZdiff3(confirmed) => {
                self.confirm_zdiff3 = false;
                if confirmed {
                    self.reload_with_zdiff3();
                }
                Task::none()
            }
            Message::SaveAndStage => {
                if self.save_and_stage() {
                    return iced::window::latest().and_then(iced::window::close);
                }
                Task::none()
            }
            Message::CloseWindow => iced::window::latest().and_then(iced::window::close),
            Message::CopyError(err) => iced::clipboard::write(err),
            Message::DismissError => {
                self.action_error = None;
                Task::none()
            }
            Message::WindowResized(size) => {
                if (self.window_width - size.width).abs() > 0.5 {
                    self.window_width = size.width;
                }
                let vp_w = (size.width - 24.0).max(300.0);
                if (self.viewport_width - vp_w).abs() > 0.5 {
                    self.viewport_width = vp_w;
                }
                Task::none()
            }
        }
    }

    /// ウィンドウリサイズイベントのサブスクリプション。
    pub fn subscription(&self) -> iced::Subscription<Message> {
        iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            _ => None,
        })
    }
}
