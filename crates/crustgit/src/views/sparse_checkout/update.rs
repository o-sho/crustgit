//! Sparse Checkout ビューの状態更新（Elm `update`）ロジック。

use iced::Task;

use super::{Message, SparseCheckoutView};

impl SparseCheckoutView {
    pub(super) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => {
                if self.is_loading || self.is_dispatching {
                    return Task::none();
                }
                self.trigger_refresh()
            }
            Message::LoadFinished { request_id, result } => {
                if request_id != self.request_id {
                    return Task::none();
                }
                self.is_loading = false;
                self.enabled = result.enabled;
                self.repo_is_cone = result.is_cone;
                self.is_cone = result.is_cone;
                self.has_custom_patterns = result.has_custom_patterns;
                self.nodes = result.nodes;
                self.error_message = result.error;
                self.rebuild_cached_rows();
                self.clamp_scroll_offset()
            }
            Message::DispatchFinished(res) => {
                self.is_dispatching = false;
                if let Some(err) = res.error {
                    self.error_message = Some(err);
                    Task::none()
                } else {
                    self.trigger_refresh()
                }
            }
            Message::ModeChanged(is_cone) => {
                self.is_cone = is_cone;
                self.rebuild_cached_rows();
                Task::none()
            }
            Message::FilterChanged(val) => {
                self.filter_text = val;
                self.rebuild_cached_rows();
                self.clamp_scroll_offset()
            }
            Message::ToggleExpand(path) => {
                if Self::toggle_expand_node(&mut self.nodes, &path) {
                    self.rebuild_cached_rows();
                    return self.clamp_scroll_offset();
                }
                Task::none()
            }
            Message::ToggleCheck(path, checked) => {
                if Self::toggle_check_node(&mut self.nodes, &path, checked) {
                    self.rebuild_cached_rows();
                }
                Task::none()
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y.max(0.0);
                let new_height = vp.bounds().height;
                if (self.scroll_offset_y - new_offset).abs() < 1.0
                    && (self.viewport_height - new_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.scroll_offset_y = new_offset;
                if new_height > 0.0 {
                    self.viewport_height = new_height;
                }
                Task::none()
            }
            Message::Apply => {
                let mut paths = Vec::new();
                Self::collect_checked_paths(&self.nodes, self.is_cone, &mut paths);
                if !self.is_cone && !paths.is_empty() {
                    Self::append_ancestor_git_config_files(&self.nodes, &mut paths);
                }
                self.dispatch_console(false, paths)
            }
            Message::Disable => self.dispatch_console(true, Vec::new()),
            Message::Close => iced::window::latest().and_then(iced::window::close),
        }
    }
}
