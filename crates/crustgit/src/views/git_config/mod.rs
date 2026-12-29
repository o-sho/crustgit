//! Git Config 閲覧画面モジュール（読み取り専用）。

pub mod data;
mod update;
mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use iced::widget::scrollable;
use iced::{Point, Size, Task};

use self::data::{ConfigScope, GitConfigEntry, GitConfigSnapshot};

/// 初期ウィンドウ幅（px）。
pub const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// 初期ウィンドウ高さ（px）。
pub const DEFAULT_WINDOW_HEIGHT: f32 = 480.0;
/// 最小ウィンドウ幅（px）。
pub const MIN_WINDOW_WIDTH: f32 = 560.0;
/// 最小ウィンドウ高さ（px）。
pub const MIN_WINDOW_HEIGHT: f32 = 360.0;
/// 仮想スクロールの固定行高（px）。
pub const ROW_HEIGHT: f32 = 24.0;
/// 仮想スクロールのオーバースキャン行数。
pub const OVERSCAN_ROWS: usize = 3;

/// Git Config 閲覧画面の表示タブ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfigTab {
    Active,
    Local,
    Global,
    System,
}

impl ConfigTab {
    /// 表示用ラベルを返します。
    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Local => "Local",
            Self::Global => "Global",
            Self::System => "System",
        }
    }
}

/// 幅調整・自動フィット対象となるカラム種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigColTarget {
    Key,
    Value,
}

/// カラム境界のドラッグリサイズ状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColDragState {
    pub target: ConfigColTarget,
    pub start_x: i32,
    pub start_width: i32,
}

/// 2 カラム（`Key` / `Value`）のカラム幅・ドラッグ・ダブルクリック・横スクロール同期を管理する構造体。
pub struct ConfigTableColumns {
    pub header_scroll_id: iced::widget::Id,
    pub scroll_offset_x: f32,
    pub viewport_width: f32,
    pub key_col_width: Option<f32>,
    pub value_col_width: Option<f32>,
    pub last_resize_click: Option<(ConfigColTarget, Instant)>,
    pub dragging: Option<ColDragState>,
}

impl ConfigTableColumns {
    /// 指定した初期ビューポート幅でカラム管理状態を初期化します。
    pub fn new(initial_width: f32) -> Self {
        Self {
            header_scroll_id: iced::widget::Id::unique(),
            scroll_offset_x: 0.0,
            viewport_width: initial_width,
            key_col_width: None,
            value_col_width: None,
            last_resize_click: None,
            dragging: None,
        }
    }

    /// ウィンドウリサイズ時にビューポート幅を更新します。
    pub fn on_window_resized(&mut self, width: f32) {
        self.viewport_width = width;
    }

    /// 横スクロール位置を先頭（`x = 0`）へ戻し、ヘッダー側も同期します。
    pub fn reset_scroll_x<M: 'static>(&mut self) -> Task<M> {
        self.scroll_offset_x = 0.0;
        iced::widget::operation::scroll_to(
            self.header_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    /// ビューポート幅とカスタム幅設定から `(key_w, value_w)` の確定ピクセル幅を返します。
    pub fn effective_widths(&self, window_width: f32) -> (f32, f32) {
        let vp_w = self.viewport_width.max(window_width - 16.0).max(240.0);
        // ハンドル 6px*2 + spacing 4px*3 + 左右 padding 16px + スクロールバー余白 16px = 56px
        let avail = (vp_w - 56.0).max(200.0);
        let key_w = self.key_col_width.unwrap_or_else(|| {
            if let Some(vw) = self.value_col_width {
                (avail - vw).clamp(160.0, 260.0)
            } else {
                (avail * 0.34).round().max(180.0)
            }
        });
        let value_w = self
            .value_col_width
            .unwrap_or_else(|| (avail - key_w).max(200.0));
        (key_w, value_w)
    }

    /// テーブル行・ヘッダー全体の確定幅（px）を返します。
    pub fn row_total_width(&self, window_width: f32) -> f32 {
        let (key_w, value_w) = self.effective_widths(window_width);
        // ハンドル 6px*2 + spacing 4px*3 + 左右 padding 8px*2
        let total_content_w = key_w + value_w + 12.0 + 12.0 + 16.0;
        if self.key_col_width.is_some() || self.value_col_width.is_some() {
            let vp_w = self.viewport_width.max(window_width - 16.0).max(240.0);
            total_content_w.max(vp_w - 2.0)
        } else {
            total_content_w
        }
    }

    /// カラム境界ハンドル押下時の処理を行います。
    ///
    /// 400ms 以内の連続クリック（ダブルクリック）は内容最大幅への自動フィットをトグルし、
    /// シングルクリックはドラッグリサイズを開始します。
    pub fn on_handle_pressed<F>(
        &mut self,
        target: ConfigColTarget,
        cursor_x: f32,
        window_width: f32,
        measure_max_width: F,
    ) where
        F: FnOnce(ConfigColTarget) -> f32,
    {
        let now = Instant::now();
        let is_double = self
            .last_resize_click
            .map(|(t, prev)| t == target && now.duration_since(prev).as_millis() <= 400)
            .unwrap_or(false);
        if is_double {
            // ダブルクリック: 自動フィット幅とデフォルト幅（None）をトグル
            self.last_resize_click = None;
            self.dragging = None;
            let max_w = measure_max_width(target);
            let slot = match target {
                ConfigColTarget::Key => &mut self.key_col_width,
                ConfigColTarget::Value => &mut self.value_col_width,
            };
            *slot = if slot.is_some_and(|w| (w - max_w).abs() < 1.5) {
                None
            } else {
                Some(max_w)
            };
        } else {
            // シングルクリック: 現在幅を基準にドラッグリサイズを開始
            self.last_resize_click = Some((target, now));
            let (kw, vw) = self.effective_widths(window_width);
            let cur_w = match target {
                ConfigColTarget::Key => kw,
                ConfigColTarget::Value => vw,
            };
            self.dragging = Some(ColDragState {
                target,
                start_x: cursor_x.round() as i32,
                start_width: cur_w.round() as i32,
            });
        }
    }

    /// ドラッグ中のカーソル移動に応じて対象カラム幅を更新します。
    pub fn on_cursor_moved(&mut self, cursor_x: f32) {
        if let Some(drag) = self.dragging {
            let new_w =
                (drag.start_width as f32 + (cursor_x - drag.start_x as f32)).clamp(80.0, 4000.0);
            match drag.target {
                ConfigColTarget::Key => self.key_col_width = Some(new_w),
                ConfigColTarget::Value => self.value_col_width = Some(new_w),
            }
        }
    }

    /// マウスボタン解放時にドラッグ状態を解除します。
    pub fn on_mouse_released(&mut self) {
        self.dragging = None;
    }

    /// テーブル本文スクロール時にビューポート幅を更新し、横スクロール変化時のみヘッダー同期タスクを返します。
    pub fn on_body_scrolled<M: 'static>(&mut self, vp: &scrollable::Viewport) -> Option<Task<M>> {
        let offset = vp.absolute_offset();
        let bounds = vp.bounds();
        if bounds.width > 1.0 {
            self.viewport_width = bounds.width;
        }
        if (offset.x - self.scroll_offset_x).abs() > 0.1 {
            self.scroll_offset_x = offset.x;
            return Some(iced::widget::operation::scroll_to(
                self.header_scroll_id.clone(),
                iced::widget::operation::AbsoluteOffset {
                    x: offset.x,
                    y: 0.0,
                },
            ));
        }
        None
    }
}

/// 行右クリック時のコンテキストメニュー表示状態。
#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub row_index: usize,
    pub position: Point,
}

/// Git Config 閲覧画面の UI イベント・非同期完了メッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    Loaded {
        request_id: u64,
        result: Result<GitConfigSnapshot, String>,
    },
    Refresh,
    FilterChanged(String),
    ClearFilter,
    SelectTab(ConfigTab),
    RowSelected(usize),
    RowRightClicked(usize),
    CloseContextMenu,
    CopyKey(String),
    CopyValue(String),
    CopyKeyValue(String),
    OpenOriginInExplorer(Option<PathBuf>),
    DismissError,
    CopyError(String),
    TableScrolled(scrollable::Viewport),
    ColResizePressed(ConfigColTarget),
    CursorMoved(Point),
    MouseReleased,
    WindowResized(Size),
    EscapePressed,
}

/// Git Config 閲覧画面のアプリケーション状態。
pub struct GitConfigView {
    pub lang: crate::i18n::Lang,
    pub working_dir: PathBuf,
    pub is_git_repo: bool,
    pub is_loading: bool,
    pub request_id: u64,
    pub active_tab: ConfigTab,
    pub filter_text: String,
    pub snapshot: Option<GitConfigSnapshot>,
    pub filtered_active: Vec<GitConfigEntry>,
    pub filtered_local: Vec<GitConfigEntry>,
    pub filtered_global: Vec<GitConfigEntry>,
    pub filtered_system: Vec<GitConfigEntry>,
    pub selected_index: Option<usize>,
    pub context_menu: Option<ContextMenuState>,
    pub error_message: Option<String>,
    pub table_cols: ConfigTableColumns,
    pub body_scroll_id: iced::widget::Id,
    pub scroll_offsets_y: HashMap<ConfigTab, f32>,
    pub viewport_height: f32,
    pub window_size: Size,
}

impl GitConfigView {
    /// 指定タブのフィルタ済みエントリ一覧を返します。
    pub fn entries_for_tab(&self, tab: ConfigTab) -> &[GitConfigEntry] {
        match tab {
            ConfigTab::Active => &self.filtered_active,
            ConfigTab::Local => &self.filtered_local,
            ConfigTab::Global => &self.filtered_global,
            ConfigTab::System => &self.filtered_system,
        }
    }

    /// 現在選択中タブのフィルタ済みエントリ一覧を返します。
    pub fn current_entries(&self) -> &[GitConfigEntry] {
        self.entries_for_tab(self.active_tab)
    }

    /// 現在の環境（Git リポジトリかどうか）で表示すべきタブ一覧を返します。
    pub fn visible_tabs(&self) -> Vec<ConfigTab> {
        if self.is_git_repo {
            vec![
                ConfigTab::Active,
                ConfigTab::Local,
                ConfigTab::Global,
                ConfigTab::System,
            ]
        } else {
            vec![ConfigTab::Active, ConfigTab::Global, ConfigTab::System]
        }
    }

    /// `filter_text` と `snapshot` から全タブのフィルタ済み配列を再構築します。
    pub fn rebuild_filtered(&mut self) {
        self.filtered_active.clear();
        self.filtered_local.clear();
        self.filtered_global.clear();
        self.filtered_system.clear();

        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let query = self.filter_text.trim().to_ascii_lowercase();

        // キー・値（マスク済み/表示用）・定義元のいずれかに大文字小文字を無視して一致するか判定
        let matches = |entry: &GitConfigEntry| -> bool {
            if query.is_empty() {
                return true;
            }
            entry.key.to_ascii_lowercase().contains(&query)
                || entry
                    .value
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .contains(&query)
                || entry.display_value.to_ascii_lowercase().contains(&query)
                || entry.origin.to_ascii_lowercase().contains(&query)
        };

        // タブ別にフィルタ結果をキャッシュ
        self.filtered_active = snapshot
            .active_entries()
            .into_iter()
            .filter(|e| matches(e))
            .cloned()
            .collect();
        self.filtered_local = snapshot
            .scope_entries(ConfigScope::Local)
            .into_iter()
            .filter(|e| matches(e))
            .cloned()
            .collect();
        self.filtered_global = snapshot
            .scope_entries(ConfigScope::Global)
            .into_iter()
            .filter(|e| matches(e))
            .cloned()
            .collect();
        self.filtered_system = snapshot
            .scope_entries(ConfigScope::System)
            .into_iter()
            .filter(|e| matches(e))
            .cloned()
            .collect();

        // フィルタ結果が縮んで選択インデックスが範囲外になった場合は選択解除
        if let Some(idx) = self.selected_index
            && idx >= self.current_entries().len()
        {
            self.selected_index = None;
        }
    }
}

/// Git Config 閲覧画面を起動します。
pub fn run_git_config_view(working_dir: PathBuf) {
    crate::app_runner::run_app_with_subscription(
        "CrustGit - Git Config",
        crate::app_runner::WindowConfig::new(Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || GitConfigView::new(working_dir.clone()),
        GitConfigView::update,
        GitConfigView::view,
        GitConfigView::subscription,
    );
}
