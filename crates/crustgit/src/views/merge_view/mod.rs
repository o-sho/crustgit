//! 内蔵簡易 Merge ビューア（1ペイン・インライン型 3-way マージ）UI モジュール。
//!
//! 競合ファイル（`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`）をパースして
//! チャンク単位で表示・解決（Ours / Theirs / Both / Manual Edit）し、
//! 元の文字コード・BOM・改行コードを完全保持したまま書き戻して `git add` を実行します。

mod data;
mod update;
mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::PathBuf;

use iced::widget::{Id, scrollable, text_editor};
use iced::{Size, Task};

use crate::encoding::FileFormat;
use crate::i18n::Lang;
use crate::settings::AppSettings;

#[cfg(test)]
pub use data::parse_conflict_chunks;
#[allow(unused_imports)]
pub use data::{assemble_merged_text, encode_with_format, parse_conflict_bytes};

/// Merge 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Merge 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;
/// Merge 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Merge 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 480.0;

pub(super) const NORMAL_LINE_HEIGHT: f32 = 18.0;
pub(super) const CONFLICT_CARD_SPACING: f32 = 4.0;
pub(super) const CONFLICT_MANUAL_EDITOR_HEIGHT: f32 = 140.0;
pub(super) const CONFLICT_HEADER_HEIGHT: f32 = 24.0;
pub(super) const CONFLICT_SECTION_TITLE_HEIGHT: f32 = 16.0;

/// 競合ブロックの解決方法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictResolution {
    Ours,
    Theirs,
    /// Ours の後に Theirs を結合。
    Both,
    Manual(String),
}

/// 競合解決ボタン種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictResolutionKind {
    Ours,
    Theirs,
    Both,
    Manual,
}

/// コンフリクトマーカーをパースして得られるチャンク単位。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeChunk {
    /// 競合していない通常行群。
    Normal {
        start_line: usize,
        lines: Vec<String>,
    },
    /// 競合ブロック。
    Conflict {
        index: usize,
        ours_label: String,
        theirs_label: String,
        ours: Vec<String>,
        /// `diff3` / `zdiff3` の `|||||||` がある場合のみ `Some`。
        base: Option<Vec<String>>,
        theirs: Vec<String>,
        resolution: Option<ConflictResolution>,
    },
}

/// `iced` 用メッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    SelectResolution(usize, ConflictResolutionKind),
    ManualEditorAction(usize, text_editor::Action),
    PrevConflict,
    NextConflict,
    Scrolled(scrollable::Viewport),
    RequestReloadZdiff3,
    ConfirmZdiff3(bool),
    SaveAndStage,
    CloseWindow,
    CopyError(String),
    DismissError,
    WindowResized(Size),
}

/// 内蔵簡易 Merge ビューアを起動します（`docs/ui.md` 7.2節準拠）。
pub fn run_merge_view(working_dir: PathBuf, rel_path: String) {
    let title = format!("CrustGit - Merge ({rel_path})");
    crate::app_runner::run_app_with_subscription(
        move |_state: &MergeViewApp| title.clone(),
        crate::app_runner::WindowConfig::new(Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || MergeViewApp::new(working_dir.clone(), rel_path.clone()),
        MergeViewApp::update,
        MergeViewApp::view,
        MergeViewApp::subscription,
    );
}

/// 仮想スクロール用の表示アイテム（1行分の通常行、または1つの競合カード）。
#[derive(Debug, Clone, Copy)]
pub(super) enum MergeVisualItem {
    NormalLine {
        line_no: usize,
        chunk_idx: usize,
        line_idx: usize,
        y: f32,
        height: f32,
    },
    Conflict {
        chunk_idx: usize,
        y: f32,
        height: f32,
    },
}

impl MergeVisualItem {
    pub(super) fn y(&self) -> f32 {
        match *self {
            Self::NormalLine { y, .. } | Self::Conflict { y, .. } => y,
        }
    }

    pub(super) fn bottom(&self) -> f32 {
        match *self {
            Self::NormalLine { y, height, .. } | Self::Conflict { y, height, .. } => y + height,
        }
    }
}

/// 表示用サニタイズ済み行の差分キャッシュ。
///
/// タブや制御文字を含む行のみ変換後文字列を保持し、変換不要な行は元文字列を借用します。
#[derive(Debug, Default)]
pub(super) struct SanitizedLineOverrides {
    pub(super) overrides: Vec<Option<String>>,
}

impl SanitizedLineOverrides {
    pub(super) fn from_lines(lines: &[String]) -> Self {
        let mut overrides = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if let std::borrow::Cow::Owned(clean) = crate::views::sanitize_code_line(line) {
                if overrides.is_empty() {
                    overrides.resize(lines.len(), None);
                }
                overrides[idx] = Some(clean);
            }
        }
        Self { overrides }
    }

    #[inline]
    pub(super) fn get<'a>(&'a self, idx: usize, raw: &'a str) -> &'a str {
        self.overrides
            .get(idx)
            .and_then(|opt| opt.as_deref())
            .unwrap_or(raw)
    }
}

/// 競合カードごとの表示専用キャッシュ（元の `MergeChunk` 文字列は変更しない）。
#[derive(Debug, Default)]
pub(super) struct ConflictDisplayCache {
    pub(super) title: String,
    pub(super) ours_title: String,
    pub(super) theirs_title: String,
    pub(super) ours: SanitizedLineOverrides,
    pub(super) base: Option<SanitizedLineOverrides>,
    pub(super) theirs: SanitizedLineOverrides,
}

/// 内蔵簡易 Merge ビューアアプリケーション（独立ウィンドウ）。
pub struct MergeViewApp {
    pub(super) working_dir: PathBuf,
    pub(super) rel_path: String,
    pub(super) lang: Lang,
    pub(super) format: Option<FileFormat>,
    pub(super) encoding_badge: String,
    pub(super) chunks: Vec<MergeChunk>,
    pub(super) conflict_display_cache: HashMap<usize, ConflictDisplayCache>,
    pub(super) manual_editors: HashMap<usize, text_editor::Content>,
    pub(super) load_error: Option<String>,
    pub(super) action_error: Option<String>,
    pub(super) has_malformed_conflict: bool,
    pub(super) is_large_file: bool,
    pub(super) confirm_zdiff3: bool,
    pub(super) active_conflict_cursor: usize,
    pub(super) scroll_id: Id,
    pub(super) scroll_offset_y: f32,
    pub(super) viewport_height: f32,
    pub(super) viewport_width: f32,
    pub(super) max_code_width: f32,
    pub(super) window_width: f32,
    pub(super) visual_items: Vec<MergeVisualItem>,
    pub(super) conflict_y_map: HashMap<usize, f32>,
    pub(super) total_content_height: f32,
    pub(super) total_conflicts: usize,
    pub(super) unresolved_indices: Vec<usize>,
    pub(super) has_missing_base: bool,
}

impl MergeViewApp {
    /// 指定ファイルを読み込み、コンフリクトチャンクをパースして `MergeViewApp` を生成します。
    pub fn new(working_dir: PathBuf, rel_path: String) -> (Self, Task<Message>) {
        let mut app = Self {
            working_dir,
            rel_path,
            lang: AppSettings::load().language,
            format: None,
            encoding_badge: String::new(),
            chunks: Vec::new(),
            conflict_display_cache: HashMap::new(),
            manual_editors: HashMap::new(),
            load_error: None,
            action_error: None,
            has_malformed_conflict: false,
            is_large_file: false,
            confirm_zdiff3: false,
            active_conflict_cursor: 0,
            scroll_id: Id::new("merge_view_scroll"),
            scroll_offset_y: 0.0,
            viewport_height: 600.0,
            viewport_width: DEFAULT_WINDOW_WIDTH,
            max_code_width: 0.0,
            window_width: DEFAULT_WINDOW_WIDTH,
            visual_items: Vec::new(),
            conflict_y_map: HashMap::new(),
            total_content_height: 0.0,
            total_conflicts: 0,
            unresolved_indices: Vec::new(),
            has_missing_base: false,
        };
        app.reload_file();
        (app, Task::none())
    }

    /// 競合カード表示用のラベルおよびサニタイズ済み行キャッシュを再構築します。
    pub(super) fn rebuild_conflict_display_cache(&mut self) {
        self.conflict_display_cache.clear();
        for chunk in &self.chunks {
            if let MergeChunk::Conflict {
                index,
                ours_label,
                theirs_label,
                ours,
                base,
                theirs,
                ..
            } = chunk
            {
                self.conflict_display_cache.insert(
                    *index,
                    ConflictDisplayCache {
                        title: format!("Conflict #{index}"),
                        ours_title: format!("Ours ({ours_label})"),
                        theirs_title: format!("Theirs ({theirs_label})"),
                        ours: SanitizedLineOverrides::from_lines(ours),
                        base: base.as_deref().map(SanitizedLineOverrides::from_lines),
                        theirs: SanitizedLineOverrides::from_lines(theirs),
                    },
                );
            }
        }
    }

    /// 仮想スクロール用のアイテム座標・高さおよび未解決コンフリクト統計を再計算します。
    pub(super) fn rebuild_layout_cache(&mut self) {
        self.visual_items.clear();
        self.conflict_y_map.clear();
        self.unresolved_indices.clear();
        self.total_conflicts = 0;
        self.has_missing_base = false;

        let mut y = 8.0_f32;
        for (chunk_idx, chunk) in self.chunks.iter().enumerate() {
            match chunk {
                MergeChunk::Normal { start_line, lines } => {
                    for (line_idx, _) in lines.iter().enumerate() {
                        self.visual_items.push(MergeVisualItem::NormalLine {
                            line_no: start_line + line_idx,
                            chunk_idx,
                            line_idx,
                            y,
                            height: NORMAL_LINE_HEIGHT,
                        });
                        y += NORMAL_LINE_HEIGHT;
                    }
                    if !lines.is_empty() {
                        y += CONFLICT_CARD_SPACING;
                    }
                }
                MergeChunk::Conflict {
                    index,
                    ours,
                    base,
                    theirs,
                    resolution,
                    ..
                } => {
                    self.total_conflicts += 1;
                    if resolution.is_none() {
                        self.unresolved_indices.push(*index);
                    }
                    if base.is_none() {
                        self.has_missing_base = true;
                    }

                    let height = view::compute_conflict_card_height(
                        ours.len(),
                        base.as_ref().map(|b| b.len()),
                        theirs.len(),
                        matches!(resolution, Some(ConflictResolution::Manual(_))),
                    );
                    self.conflict_y_map.insert(*index, y);
                    self.visual_items.push(MergeVisualItem::Conflict {
                        chunk_idx,
                        y,
                        height,
                    });
                    y += height + CONFLICT_CARD_SPACING;
                }
            }
        }
        self.total_content_height = y + 8.0;
        if !self.unresolved_indices.is_empty() {
            self.active_conflict_cursor %= self.unresolved_indices.len();
        } else {
            self.active_conflict_cursor = 0;
        }
    }

    /// 全チャンクの行幅を計測して `max_code_width` を更新します。
    pub(super) fn recompute_max_code_width(&mut self) {
        let mut sanitized_lines: Vec<std::borrow::Cow<'_, str>> = Vec::new();
        for chunk in &self.chunks {
            match chunk {
                MergeChunk::Normal { lines, .. } => {
                    for line in lines {
                        sanitized_lines.push(crate::views::sanitize_code_line(line));
                    }
                }
                MergeChunk::Conflict {
                    ours, base, theirs, ..
                } => {
                    for line in ours {
                        sanitized_lines.push(crate::views::sanitize_code_line(line));
                    }
                    if let Some(base_lines) = base {
                        for line in base_lines {
                            sanitized_lines.push(crate::views::sanitize_code_line(line));
                        }
                    }
                    for line in theirs {
                        sanitized_lines.push(crate::views::sanitize_code_line(line));
                    }
                }
            }
        }
        self.max_code_width = crate::views::components::table_utils::measure_max_code_width(
            sanitized_lines.iter().map(|s| s.as_ref()),
            crate::fonts::mono_font(),
            iced::Pixels(12.5),
        );
    }
}
