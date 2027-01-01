//! Diff ビューアの Elm `update` 実装・イベント購読・状態遷移ヘルパー。

use iced::widget::operation;
use iced::{Subscription, Task};

use super::view::LineNumberCache;
use super::{DiffLineKind, DiffLoadResult, DiffRow, DiffViewApp, Message, ViewState};

impl DiffViewApp {
    /// 各種イベント（`Message`）を処理し、アプリケーション状態と非同期タスクを更新します。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // バックグラウンドの差分計算完了イベント
            Message::DiffLoaded(result) => {
                match result {
                    DiffLoadResult::Ready {
                        rows,
                        badges,
                        left_empty,
                        right_empty,
                    } => {
                        // 横スクロール幅の算出用に最長行の実描画幅（px）を計測
                        let max_code_width =
                            crate::views::components::table_utils::measure_max_code_width(
                                rows.iter().map(|r| r.text.as_str()),
                                crate::fonts::mono_font(),
                                iced::Pixels(13.0),
                            );
                        // Prev / Next ジャンプ用のハンク先頭行インデックスを抽出
                        self.hunk_indices = compute_hunk_indices(&rows);
                        self.active_hunk_cursor = 0;
                        let line_no_cache = LineNumberCache::from_rows(&rows);
                        self.state = ViewState::Ready {
                            rows,
                            line_no_cache,
                            badges,
                            max_code_width,
                            left_empty,
                            right_empty,
                        };
                    }
                    DiffLoadResult::SkippedLargeFile { badges } => {
                        self.state = ViewState::SkippedLargeFile { badges };
                    }
                    DiffLoadResult::BinarySkipped => {
                        crate::logger::log_line(
                            "DIFF_VIEW",
                            &format!("Binary file skipped: {}", self.req.path),
                        );
                        self.state = ViewState::BinarySkipped;
                    }
                    DiffLoadResult::Error(msg) => {
                        self.state = ViewState::Error(msg);
                    }
                }
                Task::none()
            }
            // 仮想スクロール位置・ビューポートサイズの更新イベント
            Message::Scrolled(vp) => {
                let new_y = vp.absolute_offset().y;
                let w = vp.bounds().width;
                let h = vp.bounds().height;
                // 微小な浮動小数点誤差による不要な再描画を防ぐため 0.5px 以上の変化のみ反映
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
            // 前の変更箇所（ハンク）へ循環ジャンプ
            Message::PrevHunk => {
                if self.hunk_indices.is_empty() {
                    return Task::none();
                }
                self.active_hunk_cursor = if self.active_hunk_cursor == 0 {
                    self.hunk_indices.len() - 1
                } else {
                    self.active_hunk_cursor - 1
                };
                let target_row = self.hunk_indices[self.active_hunk_cursor];
                self.scroll_to_hunk(target_row)
            }
            // 次の変更箇所（ハンク）へ循環ジャンプ
            Message::NextHunk => {
                if self.hunk_indices.is_empty() {
                    return Task::none();
                }
                self.active_hunk_cursor = (self.active_hunk_cursor + 1) % self.hunk_indices.len();
                let target_row = self.hunk_indices[self.active_hunk_cursor];
                self.scroll_to_hunk(target_row)
            }
            // ウィンドウリサイズ時にビューポート幅を即時追従させる
            Message::WindowResized(size) => {
                let vp_w = (size.width - 24.0).max(300.0);
                if (self.viewport_width - vp_w).abs() > 0.5 {
                    self.viewport_width = vp_w;
                }
                Task::none()
            }
            // Close ボタンまたは Escape キーによるウィンドウ終了要求
            Message::CloseRequested => iced::window::latest().and_then(iced::window::close),
        }
    }

    /// キーボードイベントとウィンドウリサイズイベントを購読します。
    pub fn subscription(&self) -> Subscription<Message> {
        let keys = iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            } => Some(Message::CloseRequested),
            _ => None,
        });
        let events = iced::event::listen_with(|event, _status, _window| match event {
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            _ => None,
        });
        Subscription::batch([keys, events])
    }

    /// 指定した行インデックスへ仮想スクロールを移動します。
    fn scroll_to_hunk(&mut self, row_idx: usize) -> Task<Message> {
        const ROW_HEIGHT: f32 = 22.0;
        let total_rows = match &self.state {
            ViewState::Ready { rows, .. } => rows.len(),
            _ => 0,
        };
        // 対象行の2行上が先頭に来るようにオフセットを計算（前後のコンテキストを見やすくするため）
        let max_y = (total_rows as f32 * ROW_HEIGHT - self.viewport_height).max(0.0);
        let target_y = ((row_idx.saturating_sub(2) as f32) * ROW_HEIGHT).clamp(0.0, max_y);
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

/// 連続する変更行（`Delete` / `Insert`）の先頭行インデックス一覧を抽出します。
fn compute_hunk_indices(rows: &[DiffRow]) -> Vec<usize> {
    let mut indices = Vec::new();
    let mut in_hunk = false;
    for (idx, row) in rows.iter().enumerate() {
        let is_change = matches!(row.kind, DiffLineKind::Delete | DiffLineKind::Insert);
        if is_change && !in_hunk {
            indices.push(idx);
            in_hunk = true;
        } else if !is_change {
            in_hunk = false;
        }
    }
    indices
}
