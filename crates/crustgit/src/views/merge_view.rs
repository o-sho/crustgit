//! 内蔵簡易 Merge ビューア（1ペイン・インライン型 3-way マージ）UI モジュール。
//!
//! 競合ファイル（`<<<<<<<` / `|||||||` / `=======` / `>>>>>>>`）をパースして
//! チャンク単位で表示・解決（Ours / Theirs / Both / Manual Edit）し、
//! 元の文字コード・BOM・改行コードを完全保持したまま書き戻して `git add` を実行します。

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;

use encoding_rs::{SHIFT_JIS, UTF_16BE, UTF_16LE, UTF_8};
use iced::widget::{
    button, column, container, operation, row, scrollable, space, stack, text, text_editor,
    tooltip, Column, Id, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Size, Task};

use crate::encoding::{detect_and_decode, FileFormat, LineEnding};
use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git::command::strip_unc_prefix;
use crate::git::output::format_git_command_error;
use crate::git::repo::GitRepo;
use crate::i18n::{tr, Lang, TextKey};
use crate::logger;
use crate::settings::AppSettings;
use crate::views::badge_container;
use crate::views::components::table_utils::cached_text;

/// Merge 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Merge 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;
/// Merge 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Merge 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 480.0;

const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;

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
    let _ = iced::application(
        move || MergeViewApp::new(working_dir.clone(), rel_path.clone()),
        MergeViewApp::update,
        MergeViewApp::view,
    )
    .title(move |_state: &MergeViewApp| title.clone())
    .subscription(MergeViewApp::subscription)
    .window(iced::window::Settings {
        size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        ..Default::default()
    })
    .settings({
        let (app_fonts, default_font) = load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &MergeViewApp| t.clone()
    })
    .run();
}

const NORMAL_LINE_HEIGHT: f32 = 18.0;
const CONFLICT_CARD_SPACING: f32 = 4.0;
const CONFLICT_MANUAL_EDITOR_HEIGHT: f32 = 140.0;
const CONFLICT_HEADER_HEIGHT: f32 = 24.0;
const CONFLICT_SECTION_TITLE_HEIGHT: f32 = 16.0;

/// 仮想スクロール用の表示アイテム（1行分の通常行、または1つの競合カード）。
#[derive(Debug, Clone, Copy)]
enum MergeVisualItem {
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
    fn y(&self) -> f32 {
        match *self {
            Self::NormalLine { y, .. } | Self::Conflict { y, .. } => y,
        }
    }

    fn bottom(&self) -> f32 {
        match *self {
            Self::NormalLine { y, height, .. } | Self::Conflict { y, height, .. } => y + height,
        }
    }
}

/// 競合カード全体の描画高さを確定値として算出します。
fn compute_conflict_card_height(
    ours_len: usize,
    base_len: Option<usize>,
    theirs_len: usize,
    is_manual: bool,
) -> f32 {
    // outer container padding(8*2=16) + header_row(24) + spacing(6)
    let base_h = 16.0 + CONFLICT_HEADER_HEIGHT + 6.0;
    if is_manual {
        return base_h + CONFLICT_MANUAL_EDITOR_HEIGHT;
    }
    let section_height = |lines_len: usize| -> f32 {
        // padding([4,6]) -> 8.0, title(16.0), spacing(2.0), body(lines * 18.0)
        8.0 + CONFLICT_SECTION_TITLE_HEIGHT + 2.0 + (lines_len.max(1) as f32) * NORMAL_LINE_HEIGHT
    };
    let mut sections_h = section_height(ours_len) + 6.0 + section_height(theirs_len);
    if let Some(b_len) = base_len {
        sections_h += 6.0 + section_height(b_len);
    }
    base_h + sections_h
}

/// 競合カード表示専用のテーマカラーキャッシュ（`render_body()` ごとに 1 回解決）。
#[derive(Debug, Clone, Copy)]
struct MergeViewColors {
    line_number: Color,
    resolved_border: Color,
    unresolved_border: Color,
    ours_bg: Color,
    ours_fg: Color,
    base_bg: Color,
    base_fg: Color,
    theirs_bg: Color,
    theirs_fg: Color,
}

impl MergeViewColors {
    fn from_theme(resolved_theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            line_number: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            resolved_border: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::MergeResolvedBorder,
            ),
            unresolved_border: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::MergeUnresolvedBorder,
            ),
            ours_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeOursBg),
            ours_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeOursText),
            base_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeBaseBg),
            base_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeBaseText),
            theirs_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeTheirsBg),
            theirs_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::MergeTheirsText),
        }
    }
}

/// 表示用サニタイズ済み行の差分キャッシュ。
///
/// タブや制御文字を含む行のみ変換後文字列を保持し、変換不要な行は元文字列を借用します。
#[derive(Debug, Default)]
struct SanitizedLineOverrides {
    overrides: Vec<Option<String>>,
}

impl SanitizedLineOverrides {
    fn from_lines(lines: &[String]) -> Self {
        let mut overrides = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if let std::borrow::Cow::Owned(clean) = sanitize_display_line(line) {
                if overrides.is_empty() {
                    overrides.resize(lines.len(), None);
                }
                overrides[idx] = Some(clean);
            }
        }
        Self { overrides }
    }

    #[inline]
    fn get<'a>(&'a self, idx: usize, raw: &'a str) -> &'a str {
        self.overrides
            .get(idx)
            .and_then(|opt| opt.as_deref())
            .unwrap_or(raw)
    }
}

/// 競合カードごとの表示専用キャッシュ（元の `MergeChunk` 文字列は変更しない）。
#[derive(Debug, Default)]
struct ConflictDisplayCache {
    title: String,
    ours_title: String,
    theirs_title: String,
    ours: SanitizedLineOverrides,
    base: Option<SanitizedLineOverrides>,
    theirs: SanitizedLineOverrides,
}

/// 内蔵簡易 Merge ビューアアプリケーション（独立ウィンドウ）。
pub struct MergeViewApp {
    working_dir: PathBuf,
    rel_path: String,
    lang: Lang,
    format: Option<FileFormat>,
    encoding_badge: String,
    chunks: Vec<MergeChunk>,
    conflict_display_cache: HashMap<usize, ConflictDisplayCache>,
    manual_editors: HashMap<usize, text_editor::Content>,
    load_error: Option<String>,
    action_error: Option<String>,
    has_malformed_conflict: bool,
    is_large_file: bool,
    confirm_zdiff3: bool,
    active_conflict_cursor: usize,
    scroll_id: Id,
    scroll_offset_y: f32,
    viewport_height: f32,
    window_width: f32,
    visual_items: Vec<MergeVisualItem>,
    conflict_y_map: HashMap<usize, f32>,
    total_content_height: f32,
    total_conflicts: usize,
    unresolved_indices: Vec<usize>,
    has_missing_base: bool,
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
            window_width: 900.0,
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
    fn rebuild_conflict_display_cache(&mut self) {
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
    fn rebuild_layout_cache(&mut self) {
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

                    let height = compute_conflict_card_height(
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

    /// ディスク上の対象ファイルを再読込し、エンコード判定とコンフリクトパースを行います。
    fn reload_file(&mut self) {
        let clean_dir = strip_unc_prefix(&self.working_dir);
        let full_path = clean_dir.join(&self.rel_path);
        match fs::read(&full_path) {
            Ok(bytes) => {
                if bytes.len() > MAX_FILE_BYTES {
                    self.is_large_file = true;
                    self.has_malformed_conflict = false;
                    self.chunks.clear();
                    self.conflict_display_cache.clear();
                    self.manual_editors.clear();
                    self.format = None;
                    self.encoding_badge.clear();
                    self.load_error = None;
                    self.scroll_offset_y = 0.0;
                    self.rebuild_layout_cache();
                    return;
                }
                self.is_large_file = false;
                let (chunks, malformed, format) = parse_conflict_bytes(&bytes);
                self.encoding_badge = format_file_badge(&format);
                self.chunks = chunks;
                self.manual_editors.clear();
                self.has_malformed_conflict = malformed;
                self.format = Some(format);
                self.load_error = None;
                self.active_conflict_cursor = 0;
                self.scroll_offset_y = 0.0;
                self.rebuild_conflict_display_cache();
                self.rebuild_layout_cache();
            }
            Err(e) => {
                self.load_error = Some(format!("Failed to read {}: {e}", full_path.display()));
            }
        }
    }

    /// `git checkout --conflict=zdiff3 -- <rel_path>` を実行して Base 付きで再読込します。
    fn reload_with_zdiff3(&mut self) {
        let mut cmd = GitRepo::new(&self.working_dir).command(false);
        cmd.args(["checkout", "--conflict=zdiff3", "--", &self.rel_path])
            .stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() => {
                self.reload_file();
            }
            Ok(out) => {
                self.action_error = Some(format_git_command_error(
                    &out,
                    "git checkout --conflict=zdiff3",
                ));
            }
            Err(e) => {
                self.action_error = Some(format!("Failed to run git checkout: {e}"));
            }
        }
    }

    /// 解決済みテキストを元のエンコード・BOM・改行コードで書き戻し、`git add` を実行します。
    fn save_and_stage(&mut self) -> bool {
        let Some(fmt) = &self.format else {
            return false;
        };
        let merged_text = assemble_merged_text(&self.chunks, fmt);
        let bytes = match encode_with_format(&merged_text, fmt) {
            Ok(b) => b,
            Err(e) => {
                self.action_error = Some(e);
                return false;
            }
        };

        let clean_dir = strip_unc_prefix(&self.working_dir);
        let full_path = clean_dir.join(&self.rel_path);
        if let Err(e) = fs::write(&full_path, &bytes) {
            self.action_error = Some(format!("Failed to write {}: {e}", full_path.display()));
            return false;
        }

        let mut cmd = GitRepo::new(&self.working_dir).command(false);
        cmd.args(["add", "--", &self.rel_path]).stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() => {
                logger::log_line("MERGE_VIEW", &format!("Saved & staged {}", self.rel_path));
                true
            }
            Ok(out) => {
                self.action_error = Some(format_git_command_error(&out, "git add"));
                false
            }
            Err(e) => {
                self.action_error = Some(format!("Failed to run git add: {e}"));
                false
            }
        }
    }

    fn scroll_to_conflict_index(&mut self, target_index: usize) -> Task<Message> {
        let Some(&y) = self.conflict_y_map.get(&target_index) else {
            return Task::none();
        };
        let max_y = (self.total_content_height - self.viewport_height).max(0.0);
        let target_y = (y - 40.0).clamp(0.0, max_y);
        self.scroll_offset_y = target_y;
        operation::scroll_to(
            self.scroll_id.clone(),
            operation::AbsoluteOffset { x: 0.0, y: target_y },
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
                        && *index == target_idx {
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
                            && *index == target_idx {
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
                let h = vp.bounds().height;
                if (self.scroll_offset_y - new_y).abs() > 0.5 {
                    self.scroll_offset_y = new_y;
                }
                if h > 0.0 && (self.viewport_height - h).abs() > 0.5 {
                    self.viewport_height = h;
                }
                Task::none()
            }
            Message::RequestReloadZdiff3 => {
                let has_edits = self.chunks.iter().any(|c| {
                    matches!(c, MergeChunk::Conflict { resolution: Some(_), .. })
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


    /// Elm `view` 関数（3層固定レイアウト + モーダルダイアログ）。
    pub fn view(&self) -> Element<'_, Message> {
        let total_conflicts = self.total_conflicts;
        let unresolved_count = self.unresolved_indices.len();
        let has_unresolved = unresolved_count > 0;
        let has_missing_base = self.has_missing_base;
        let is_lossy = self.format.as_ref().map(|f| f.is_lossy).unwrap_or(false);

        let header = self.render_header(
            total_conflicts,
            unresolved_count,
            has_unresolved,
            has_missing_base,
            is_lossy,
        );
        let body = self.render_body();
        let can_save = unresolved_count == 0
            && !is_lossy
            && !self.has_malformed_conflict
            && !self.is_large_file
            && self.load_error.is_none();
        let footer = self.render_footer(can_save);

        let main_layout = column![header, body, footer]
            .width(Length::Fill)
            .height(Length::Fill);

        if let Some(modal) = self.render_modal() {
            return stack![main_layout, modal].into();
        }
        main_layout.into()
    }

    fn render_header(
        &self,
        total_conflicts: usize,
        unresolved_count: usize,
        has_unresolved: bool,
        has_missing_base: bool,
        is_lossy: bool,
    ) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        let mut header_left = row![
            text(icons::MERGE.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Merge").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(&self.rel_path)
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !self.encoding_badge.is_empty() {
            let is_mixed = self
                .format
                .as_ref()
                .is_some_and(|f| f.line_ending == LineEnding::Mixed);
            let badge_bg = if is_mixed {
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg)
            } else {
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg)
            };
            header_left = header_left.push(badge_container(
                text(&self.encoding_badge).font(crate::fonts::mono_font()).size(11.5),
                badge_bg,
            ));
        }

        let counter_bg = if unresolved_count == 0 && total_conflicts > 0 {
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeSuccessBg)
        } else {
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg)
        };
        let counter_badge = badge_container(
            text(format!("Unresolved: {unresolved_count} / {total_conflicts}")).size(12),
            counter_bg,
        );

        let mut prev_btn = button(
            row![
                text(icons::CHEVRON_UP.to_string()).font(ICON_FONT).size(12),
                text("Prev").size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 8]);
        let mut next_btn = button(
            row![
                text("Next").size(12),
                text(icons::CHEVRON_DOWN.to_string())
                    .font(ICON_FONT)
                    .size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 8]);
        if has_unresolved {
            prev_btn = prev_btn.on_press(Message::PrevConflict);
            next_btn = next_btn.on_press(Message::NextConflict);
        }

        let mut header_right = row![counter_badge, prev_btn, next_btn]
            .spacing(6)
            .align_y(Alignment::Center);
        if has_missing_base {
            header_right = header_right.push(
                tooltip(
                    button(text(tr(self.lang, TextKey::ReloadWithZdiff3)).size(12))
                        .padding([4, 8])
                        .on_press(Message::RequestReloadZdiff3),
                    container(text(tr(self.lang, TextKey::ReloadZdiff3Tooltip)).size(12))
                        .padding([6, 8])
                        .style(|theme| container::Style {
                            background: Some(Background::Color(crate::theme::ColorKey::TooltipBg.from_iced(theme))),
                            border: Border {
                                width: 1.0,
                                color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                                radius: 4.0.into(),
                            },
                            ..Default::default()
                        }),
                    tooltip::Position::Bottom,
                ),
            );
        }

        let mut header_col = column![
            row![header_left, space::horizontal(), header_right]
                .align_y(Alignment::Center)
                .width(Length::Fill)
        ]
        .spacing(4);

        if self.has_malformed_conflict {
            header_col = header_col.push(
                badge_container(
                    row![
                        text(icons::WARNING.to_string()).font(ICON_FONT).size(13),
                        text(tr(self.lang, TextKey::MalformedConflictWarning)).size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }
        if is_lossy {
            header_col = header_col.push(
                badge_container(
                    row![
                        text(icons::WARNING.to_string()).font(ICON_FONT).size(13),
                        text(tr(self.lang, TextKey::LossyDecodeWarning)).size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }

        container(header_col)
            .padding([8, 12])
            .width(Length::Fill)
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::SurfacePanelBg.from_iced(theme))),
                border: Border {
                    width: 1.0,
                    color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    fn render_footer(&self, can_save: bool) -> Element<'_, Message> {
        let mut save_btn = button(text(tr(self.lang, TextKey::SaveAndStage)).size(13))
            .padding([6, 14]);
        if can_save {
            save_btn = save_btn.on_press(Message::SaveAndStage);
        }
        let cancel_btn = button(text(tr(self.lang, TextKey::CancelButton)).size(13))
            .padding([6, 14])
            .on_press(Message::CloseWindow);

        container(
            row![space::horizontal(), save_btn, cancel_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::SurfacePanelBg.from_iced(theme))),
            border: Border {
                width: 1.0,
                color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }

    fn render_body(&self) -> Element<'_, Message> {
        if self.is_large_file {
            return container(
                badge_container(
                    text(tr(self.lang, TextKey::LargeFileSkipMessage)).size(13),
                    crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([8, 14]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into();
        }
        if let Some(err) = &self.load_error {
            return container(text(err).size(13).color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextError)))
                .padding(16)
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
        }

        let mono = crate::fonts::mono_font();
        let colors = MergeViewColors::from_theme(crate::theme::current_resolved_theme());
        let content_width = (self.window_width - 32.0).max(300.0);
        let overscan = 180.0_f32;
        let visible_top = (self.scroll_offset_y - overscan).max(0.0);
        let visible_bottom = self.scroll_offset_y + self.viewport_height + overscan;

        let start = self
            .visual_items
            .partition_point(|item| item.bottom() < visible_top);
        let end = self
            .visual_items
            .partition_point(|item| item.y() <= visible_bottom);

        let top_spacer = if start < self.visual_items.len() {
            self.visual_items[start].y()
        } else {
            self.total_content_height
        };
        let last_rendered_bottom = if end > start {
            self.visual_items[end - 1].bottom()
        } else {
            top_spacer
        };
        let bottom_spacer = (self.total_content_height - last_rendered_bottom).max(0.0);

        let mut elements: Vec<Element<'_, Message>> = Vec::with_capacity(end.saturating_sub(start) + 2);
        if top_spacer > 0.0 {
            elements.push(Space::new().height(top_spacer).into());
        }

        let mut prev_bottom = top_spacer;
        for item in &self.visual_items[start..end] {
            let gap = item.y() - prev_bottom;
            if gap > 0.5 {
                elements.push(Space::new().height(gap).into());
            }
            match *item {
                MergeVisualItem::NormalLine {
                    line_no,
                    chunk_idx,
                    line_idx,
                    ..
                } => {
                    if let Some(MergeChunk::Normal { lines, .. }) = self.chunks.get(chunk_idx)
                        && let Some(line_text) = lines.get(line_idx) {
                            elements.push(render_normal_line(
                                line_no,
                                line_text,
                                mono,
                                colors.line_number,
                            ));
                        }
                }
                MergeVisualItem::Conflict {
                    chunk_idx,
                    y: card_y,
                    height: card_height,
                } => {
                    if let Some(MergeChunk::Conflict {
                        index,
                        ours,
                        base,
                        theirs,
                        resolution,
                        ..
                    }) = self.chunks.get(chunk_idx)
                    {
                        elements.push(self.render_conflict_chunk(
                            *index,
                            ours,
                            base.as_deref(),
                            theirs,
                            resolution.as_ref(),
                            content_width,
                            card_y,
                            card_height,
                            visible_top,
                            visible_bottom,
                            mono,
                            colors,
                        ));
                    }
                }
            }
            prev_bottom = item.bottom();
        }

        if bottom_spacer > 0.0 {
            elements.push(Space::new().height(bottom_spacer).into());
        }

        let chunk_col = Column::with_children(elements)
            .spacing(0)
            .padding(iced::Padding {
                top: 0.0,
                right: 8.0,
                bottom: 0.0,
                left: 8.0,
            })
            .width(Length::Shrink);

        scrollable(chunk_col)
            .id(self.scroll_id.clone())
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .on_scroll(Message::Scrolled)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
    fn render_modal(&self) -> Option<Element<'_, Message>> {
        if self.confirm_zdiff3 {
            return Some(crate::views::message_modal(
                crate::views::ModalSeverity::Info,
                "Reload with Base (zdiff3)",
                text(tr(self.lang, TextKey::ReloadZdiff3Confirm)).size(13),
                440.0,
                None,
                vec![
                    button(text("Reload").size(13))
                        .padding([6, 12])
                        .on_press(Message::ConfirmZdiff3(true))
                        .into(),
                    button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                        .padding([6, 12])
                        .on_press(Message::ConfirmZdiff3(false))
                        .into(),
                ],
            ));
        }

        if let Some(err) = &self.action_error {
            let err_clone = err.clone();
            return Some(crate::views::message_modal(
                crate::views::ModalSeverity::Error,
                "Operation Failed",
                scrollable(text(crate::git::output::sanitize_display_text(err)).size(13))
                    .height(100),
                460.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: Message::CopyError(err_clone),
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([6, 12])
                        .on_press(Message::DismissError)
                        .into(),
                ],
            ));
        }

        None
    }



    #[allow(clippy::too_many_arguments)]
    fn render_conflict_chunk<'a>(
        &'a self,
        index: usize,
        ours: &'a [String],
        base: Option<&'a [String]>,
        theirs: &'a [String],
        resolution: Option<&ConflictResolution>,
        content_width: f32,
        card_y: f32,
        card_height: f32,
        visible_top: f32,
        visible_bottom: f32,
        mono: iced::Font,
        colors: MergeViewColors,
    ) -> Element<'a, Message> {
        let is_resolved = resolution.is_some();
        let border_color = if is_resolved {
            colors.resolved_border
        } else {
            colors.unresolved_border
        };

        let is_ours = matches!(resolution, Some(ConflictResolution::Ours));
        let is_theirs = matches!(resolution, Some(ConflictResolution::Theirs));
        let is_both = matches!(resolution, Some(ConflictResolution::Both));
        let is_manual = matches!(resolution, Some(ConflictResolution::Manual(_)));

        let display_cache = self.conflict_display_cache.get(&index);
        let card_title: std::borrow::Cow<'a, str> = display_cache
            .map(|c| std::borrow::Cow::Borrowed(c.title.as_str()))
            .unwrap_or_else(|| std::borrow::Cow::Owned(format!("Conflict #{index}")));

        let header_row = container(
            row![
                cached_text(card_title).size(13),
                resolution_toggle_btn(
                    "Ours",
                    is_ours,
                    Message::SelectResolution(index, ConflictResolutionKind::Ours),
                ),
                resolution_toggle_btn(
                    "Theirs",
                    is_theirs,
                    Message::SelectResolution(index, ConflictResolutionKind::Theirs),
                ),
                resolution_toggle_btn(
                    "Both",
                    is_both,
                    Message::SelectResolution(index, ConflictResolutionKind::Both),
                ),
                resolution_toggle_btn(
                    "Manual Edit",
                    is_manual,
                    Message::SelectResolution(index, ConflictResolutionKind::Manual),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .height(Length::Fixed(CONFLICT_HEADER_HEIGHT))
        .center_y(CONFLICT_HEADER_HEIGHT);

        let inner_width = (content_width - 16.0).max(260.0);
        let mut card_col = column![header_row].spacing(6).width(Length::Shrink);

        if is_manual {
            if let Some(editor_content) = self.manual_editors.get(&index) {
                card_col = card_col.push(
                    container(
                        crate::views::components::multiline_editor::scrollable_text_editor(editor_content)
                            .font(mono)
                            .on_action(move |action| Message::ManualEditorAction(index, action))
                            .style(|theme: &iced::Theme, status| {
                                let mut s = text_editor::default(theme, status);
                                s.border.width = 0.0;
                                s
                            }),
                    )
                    .width(inner_width)
                    .height(CONFLICT_MANUAL_EDITOR_HEIGHT)
                    .padding(1)
                    .style(|theme: &iced::Theme| {
                        let palette = theme.extended_palette();
                        container::Style {
                            background: Some(Background::Color(palette.background.base.color)),
                            border: Border {
                                color: palette.background.strong.color,
                                width: 1.0,
                                radius: 2.0.into(),
                            },
                            ..Default::default()
                        }
                    }),
                );
            }
        } else {
            // outer container top padding(8) + header_row(24) + spacing(6)
            let mut section_y = card_y + 8.0 + CONFLICT_HEADER_HEIGHT + 6.0;
            let ours_title = display_cache.map(|c| c.ours_title.as_str()).unwrap_or("Ours");
            let ours_sanitized = display_cache.map(|c| &c.ours);
            let (ours_el, ours_h) = render_labeled_section(
                ours_title,
                ours,
                ours_sanitized,
                colors.ours_bg,
                colors.ours_fg,
                mono,
                section_y,
                inner_width,
                visible_top,
                visible_bottom,
            );
            card_col = card_col.push(ours_el);
            section_y += ours_h + 6.0;

            if let Some(b) = base {
                let base_sanitized = display_cache.and_then(|c| c.base.as_ref());
                let (base_el, base_h) = render_labeled_section(
                    "Base",
                    b,
                    base_sanitized,
                    colors.base_bg,
                    colors.base_fg,
                    mono,
                    section_y,
                    inner_width,
                    visible_top,
                    visible_bottom,
                );
                card_col = card_col.push(base_el);
                section_y += base_h + 6.0;
            }

            let theirs_title = display_cache
                .map(|c| c.theirs_title.as_str())
                .unwrap_or("Theirs");
            let theirs_sanitized = display_cache.map(|c| &c.theirs);
            let (theirs_el, _theirs_h) = render_labeled_section(
                theirs_title,
                theirs,
                theirs_sanitized,
                colors.theirs_bg,
                colors.theirs_fg,
                mono,
                section_y,
                inner_width,
                visible_top,
                visible_bottom,
            );
            card_col = card_col.push(theirs_el);
        }

        container(card_col)
            .padding(8)
            .width(Length::Fixed(content_width))
            .height(Length::Fixed(card_height))
            .style(move |_theme| container::Style {
                border: Border {
                    width: 1.5,
                    color: border_color,
                    radius: 4.0.into(),
                },
                ..Default::default()
            })
            .into()
    }
}


/// 表示専用の行サニタイズ（`\t` を半角スペース 4 つへ展開し、制御文字を除去します）。
///
/// 元の `MergeChunk` 文字列自体は変更せず、描画直前にのみ適用することで
/// マージ解決・保存時のファイル内タブ文字をそのまま保持します。
fn sanitize_display_line(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('\t') && !line.chars().any(char::is_control) {
        return std::borrow::Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        if ch == '\t' {
            out.push_str("    ");
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    std::borrow::Cow::Owned(out)
}

/// 競合していない通常行（1行分）を行番号付きで描画します（仮想スクロール + 共有 `ParagraphCache` 利用）。
fn render_normal_line<'a>(
    line_no: usize,
    line_text: &'a str,
    mono: iced::Font,
    line_no_color: Color,
) -> Element<'a, Message> {
    container(
        row![
            cached_text(format!("{line_no:>4}"))
                .font(mono)
                .size(12.5)
                .color(line_no_color),
            cached_text(sanitize_display_line(line_text))
                .font(mono)
                .size(12.5),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(NORMAL_LINE_HEIGHT))
    .center_y(NORMAL_LINE_HEIGHT)
    .into()
}

fn resolution_toggle_btn<'a>(
    label: &'a str,
    selected: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(text(label).size(12))
        .padding([3, 8])
        .style(move |theme, status| {
            let bg = if selected {
                crate::theme::ColorKey::TabActiveBg.from_iced(theme)
            } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                crate::theme::ColorKey::FlatButtonHoverBg.from_iced(theme)
            } else {
                crate::theme::ColorKey::FlatButtonBg.from_iced(theme)
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: crate::theme::ColorKey::TextPrimary.from_iced(theme),
                border: Border {
                    radius: 3.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            }
        })
        .on_press(on_press)
        .into()
}

/// 競合セクション本文のうち、ビューポート `[visible_top, visible_bottom]` にかかる行範囲 `[start, end)` を算出します。
fn compute_visible_line_range(
    total_lines: usize,
    body_y: f32,
    visible_top: f32,
    visible_bottom: f32,
) -> (usize, usize) {
    if total_lines == 0 {
        return (0, 0);
    }
    let body_bottom = body_y + (total_lines as f32) * NORMAL_LINE_HEIGHT;
    if visible_bottom <= body_y || visible_top >= body_bottom {
        return (0, 0);
    }
    let start = ((visible_top - body_y) / NORMAL_LINE_HEIGHT)
        .floor()
        .max(0.0) as usize;
    let end = ((visible_bottom - body_y) / NORMAL_LINE_HEIGHT)
        .ceil()
        .max(0.0) as usize;
    let start = start.min(total_lines);
    let end = end.clamp(start, total_lines);
    (start, end)
}

/// 競合ブロック内の各セクション（Ours / Base / Theirs）を色付きフレームで描画します（可視行のみ仮想描画）。
#[allow(clippy::too_many_arguments)]
fn render_labeled_section<'a>(
    title: &'a str,
    lines: &'a [String],
    sanitized: Option<&'a SanitizedLineOverrides>,
    bg: Color,
    fg: Color,
    mono: iced::Font,
    section_y: f32,
    section_width: f32,
    visible_top: f32,
    visible_bottom: f32,
) -> (Element<'a, Message>, f32) {
    let section_height = 8.0
        + CONFLICT_SECTION_TITLE_HEIGHT
        + 2.0
        + (lines.len().max(1) as f32) * NORMAL_LINE_HEIGHT;
    let body_y = section_y + 4.0 + CONFLICT_SECTION_TITLE_HEIGHT + 2.0;

    let title_el = container(cached_text(title).size(11.5).color(fg))
        .height(Length::Fixed(CONFLICT_SECTION_TITLE_HEIGHT))
        .center_y(CONFLICT_SECTION_TITLE_HEIGHT);

    let body_el: Element<'a, Message> = if lines.is_empty() {
        container(cached_text("(empty)").font(mono).size(12.5).color(fg))
            .height(Length::Fixed(NORMAL_LINE_HEIGHT))
            .center_y(NORMAL_LINE_HEIGHT)
            .into()
    } else {
        let (start, end) =
            compute_visible_line_range(lines.len(), body_y, visible_top, visible_bottom);
        let top_spacer = (start as f32) * NORMAL_LINE_HEIGHT;
        let bottom_spacer = (lines.len().saturating_sub(end) as f32) * NORMAL_LINE_HEIGHT;

        let mut row_elems: Vec<Element<'a, Message>> =
            Vec::with_capacity(end.saturating_sub(start) + 2);
        if top_spacer > 0.0 {
            row_elems.push(Space::new().height(top_spacer).into());
        }
        for (idx, raw) in lines.iter().enumerate().take(end).skip(start) {
            let line_content: std::borrow::Cow<'a, str> = match sanitized {
                Some(cache) => std::borrow::Cow::Borrowed(cache.get(idx, raw)),
                None => sanitize_display_line(raw),
            };
            row_elems.push(
                container(cached_text(line_content).font(mono).size(12.5).color(fg))
                    .height(Length::Fixed(NORMAL_LINE_HEIGHT))
                    .center_y(NORMAL_LINE_HEIGHT)
                    .into(),
            );
        }
        if bottom_spacer > 0.0 {
            row_elems.push(Space::new().height(bottom_spacer).into());
        }
        Column::with_children(row_elems).spacing(0).into()
    };

    let el = container(column![title_el, body_el].spacing(2))
        .padding([4, 6])
        .width(Length::Fixed(section_width))
        .height(Length::Fixed(section_height))
        .style(move |_theme| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                radius: 3.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into();
    (el, section_height)
}


/// 行途中に連結された `>>>>>>>` マーカー（後ろがスペースまたは行末）を検出します。
fn find_inline_theirs_marker(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let marker = b">>>>>>>";
    let mut pos = 1usize;
    while pos + marker.len() <= line.len() {
        if let Some(rel) = line[pos..].windows(marker.len()).position(|w| w == marker) {
            let idx = pos + rel;
            let after = &line[idx + marker.len()..];
            if after.is_empty() || after.starts_with(b" ") {
                return Some((&line[..idx], after));
            }
            pos = idx + 1;
        } else {
            break;
        }
    }
    None
}

/// セクションのバイト行スライス群を `\n` で結合して個別にデコードします。
fn decode_section_lines(lines: &[&[u8]]) -> (Vec<String>, Option<FileFormat>, bool) {
    if lines.is_empty() {
        return (Vec::new(), None, false);
    }
    let total_len: usize = lines.iter().map(|l| l.len()).sum::<usize>() + lines.len().saturating_sub(1);
    let mut joined = Vec::with_capacity(total_len);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            joined.push(b'\n');
        }
        joined.extend_from_slice(line);
    }
    let dec = detect_and_decode(&joined);
    let decoded_lines = dec.text.split('\n').map(|s| s.to_string()).collect();
    let is_lossy = dec.format.is_lossy;
    (decoded_lines, Some(dec.format), is_lossy)
}

/// 生バイト列からコンフリクトマーカーを分割し、セクション別にデコードして `(Vec<MergeChunk>, has_malformed, FileFormat)` を返します。
pub fn parse_conflict_bytes(bytes: &[u8]) -> (Vec<MergeChunk>, bool, FileFormat) {
    let mut chunks = Vec::new();
    let mut normal_lines: Vec<&[u8]> = Vec::new();
    let mut normal_start = 1usize;
    let mut conflict_idx = 0usize;
    let mut has_malformed = false;
    let mut any_lossy = false;
    let mut normal_format: Option<FileFormat> = None;
    let mut ours_format: Option<FileFormat> = None;

    let mut raw_lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    if bytes.ends_with(b"\n") {
        raw_lines.pop();
    }
    let lines: Vec<&[u8]> = raw_lines
        .into_iter()
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .collect();

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line.strip_prefix(b"<<<<<<<") {
            if !normal_lines.is_empty() {
                let (decoded, fmt, lossy) = decode_section_lines(&normal_lines);
                any_lossy |= lossy;
                if normal_format.is_none() {
                    normal_format = fmt;
                }
                normal_lines.clear();
                chunks.push(MergeChunk::Normal {
                    start_line: normal_start,
                    lines: decoded,
                });
            }
            let ours_label = detect_and_decode(rest).text.trim().to_string();
            let mut ours_bytes: Vec<&[u8]> = Vec::new();
            let mut base_bytes: Option<Vec<&[u8]>> = None;
            let mut theirs_bytes: Vec<&[u8]> = Vec::new();
            let mut theirs_label = String::new();
            let mut section = 0u8; // 0: ours, 1: base, 2: theirs
            let mut found_end = false;
            i += 1;

            while i < lines.len() {
                let cur = lines[i];
                if cur.starts_with(b"|||||||") && section == 0 {
                    base_bytes = Some(Vec::new());
                    section = 1;
                } else if cur.starts_with(b"=======") && section != 2 {
                    section = 2;
                } else if let Some(t_rest) = cur.strip_prefix(b">>>>>>>") {
                    theirs_label = detect_and_decode(t_rest).text.trim().to_string();
                    found_end = true;
                    i += 1;
                    break;
                } else if section == 2 {
                    if let Some((before, t_rest)) = find_inline_theirs_marker(cur) {
                        theirs_bytes.push(before);
                        theirs_label = detect_and_decode(t_rest).text.trim().to_string();
                        found_end = true;
                        i += 1;
                        break;
                    }
                    theirs_bytes.push(cur);
                } else {
                    match section {
                        0 => ours_bytes.push(cur),
                        1 => {
                            if let Some(b) = base_bytes.as_mut() {
                                b.push(cur);
                            }
                        }
                        _ => theirs_bytes.push(cur),
                    }
                }
                i += 1;
            }

            if !found_end {
                has_malformed = true;
            }

            let (ours, o_fmt, o_lossy) = decode_section_lines(&ours_bytes);
            any_lossy |= o_lossy;
            if ours_format.is_none() {
                ours_format = o_fmt;
            }

            let base = base_bytes.map(|b_lines| {
                let (decoded, _, b_lossy) = decode_section_lines(&b_lines);
                any_lossy |= b_lossy;
                decoded
            });

            let (theirs, _, t_lossy) = decode_section_lines(&theirs_bytes);
            any_lossy |= t_lossy;

            conflict_idx += 1;
            chunks.push(MergeChunk::Conflict {
                index: conflict_idx,
                ours_label,
                theirs_label,
                ours,
                base,
                theirs,
                resolution: None,
            });
            normal_start = i + 1;
        } else {
            if normal_lines.is_empty() {
                normal_start = i + 1;
            }
            normal_lines.push(line);
            i += 1;
        }
    }

    if !normal_lines.is_empty() {
        let (decoded, fmt, lossy) = decode_section_lines(&normal_lines);
        any_lossy |= lossy;
        if normal_format.is_none() {
            normal_format = fmt;
        }
        chunks.push(MergeChunk::Normal {
            start_line: normal_start,
            lines: decoded,
        });
    }

    let mut format = normal_format
        .or(ours_format)
        .unwrap_or_else(|| detect_and_decode(bytes).format);
    format.is_lossy = any_lossy;

    (chunks, has_malformed, format)
}

/// 標準および `diff3`/`zdiff3` 形式のコンフリクトマーカーをパースして `(Vec<MergeChunk>, has_malformed)` を返します。
#[cfg(test)]
pub fn parse_conflict_chunks(text: &str) -> (Vec<MergeChunk>, bool) {
    let (chunks, has_malformed, _) = parse_conflict_bytes(text.as_bytes());
    (chunks, has_malformed)
}

/// 解決済みチャンク列を結合し、元の改行コード・末尾改行有無を復元した文字列を生成します。
pub fn assemble_merged_text(chunks: &[MergeChunk], format: &FileFormat) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    for chunk in chunks {
        match chunk {
            MergeChunk::Normal { lines, .. } => {
                out_lines.extend(lines.iter().cloned());
            }
            MergeChunk::Conflict {
                ours,
                theirs,
                resolution,
                ..
            } => match resolution {
                Some(ConflictResolution::Ours) => out_lines.extend(ours.iter().cloned()),
                Some(ConflictResolution::Theirs) => out_lines.extend(theirs.iter().cloned()),
                Some(ConflictResolution::Both) => {
                    out_lines.extend(ours.iter().cloned());
                    out_lines.extend(theirs.iter().cloned());
                }
                Some(ConflictResolution::Manual(text)) => {
                    for l in text.lines() {
                        out_lines.push(l.trim_end_matches('\r').to_string());
                    }
                }
                None => {}
            },
        }
    }

    let eol = match format.line_ending {
        LineEnding::CrLf => "\r\n",
        LineEnding::Lf | LineEnding::None => "\n",
        // Mixed 時は多数派の改行コード（同数時は LF）へフォールバックして安全に書き戻す
        LineEnding::Mixed => match format.dominant_line_ending {
            LineEnding::CrLf => "\r\n",
            _ => "\n",
        },
    };
    let mut joined = out_lines.join(eol);
    if format.has_trailing_newline && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}


/// 文字列を元のエンコード・BOM 情報に従ってバイト列へ変換します。
pub fn encode_with_format(text: &str, format: &FileFormat) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if format.has_bom {
        if format.encoding == UTF_8 {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        } else if format.encoding == UTF_16LE {
            out.extend_from_slice(&[0xFF, 0xFE]);
        } else if format.encoding == UTF_16BE {
            out.extend_from_slice(&[0xFE, 0xFF]);
        }
    }

    if format.encoding == UTF_8 {
        out.extend_from_slice(text.as_bytes());
        return Ok(out);
    }
    if format.encoding == UTF_16LE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        return Ok(out);
    }
    if format.encoding == UTF_16BE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
        return Ok(out);
    }
    if format.encoding == SHIFT_JIS {
        let (cow, _, had_unmappable) = SHIFT_JIS.encode(text);
        if had_unmappable {
            return Err(
                "Text contains characters that cannot be encoded in Shift_JIS (CP932)."
                    .to_string(),
            );
        }
        out.extend_from_slice(&cow);
        return Ok(out);
    }

    let (cow, _, had_unmappable) = format.encoding.encode(text);
    if had_unmappable {
        return Err(format!(
            "Text contains characters that cannot be encoded in {}.",
            format.encoding.name()
        ));
    }
    out.extend_from_slice(&cow);
    Ok(out)
}

/// ファイルの文字コード・BOM・改行コードからヘッダー表示用のバッジ文字列（例: `"UTF-8 / CRLF"`）を生成します。
fn format_file_badge(fmt: &FileFormat) -> String {
    let enc = if fmt.encoding == UTF_8 {
        if fmt.has_bom { "UTF-8(BOM)" } else { "UTF-8" }
    } else if fmt.encoding == SHIFT_JIS {
        "Shift_JIS"
    } else if fmt.encoding == UTF_16LE {
        "UTF-16LE"
    } else if fmt.encoding == UTF_16BE {
        "UTF-16BE"
    } else {
        fmt.encoding.name()
    };
    let eol = match fmt.line_ending {
        LineEnding::CrLf => "CRLF",
        LineEnding::Lf => "LF",
        LineEnding::Mixed => "Mixed",
        LineEnding::None => "-",
    };
    format!("[{enc}/{eol}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 標準的なコンフリクトマーカー（`<<<<<<<` / `=======` / `>>>>>>>`）が Normal / Conflict チャンクに正しくパースされることを検証する。
    #[test]
    fn test_parse_standard_conflict_markers() {
        let input = "before\n<<<<<<< HEAD\nours_line\n=======\ntheirs_line\n>>>>>>> feature\nafter\n";
        let (chunks, malformed) = parse_conflict_chunks(input);
        assert!(!malformed);
        assert_eq!(chunks.len(), 3);
        assert_eq!(
            chunks[0],
            MergeChunk::Normal {
                start_line: 1,
                lines: vec!["before".to_string()],
            }
        );
        assert_eq!(
            chunks[1],
            MergeChunk::Conflict {
                index: 1,
                ours_label: "HEAD".to_string(),
                theirs_label: "feature".to_string(),
                ours: vec!["ours_line".to_string()],
                base: None,
                theirs: vec!["theirs_line".to_string()],
                resolution: None,
            }
        );
        assert_eq!(
            chunks[2],
            MergeChunk::Normal {
                start_line: 7,
                lines: vec!["after".to_string()],
            }
        );
    }

    /// zdiff3 形式（`|||||||` base セクション付き）のコンフリクトマーカーが正しくパースされることを検証する。
    #[test]
    fn test_parse_zdiff3_conflict_markers() {
        let input = "<<<<<<< HEAD\nours_1\n||||||| base_commit\nbase_1\n=======\ntheirs_1\n>>>>>>> branch\n";
        let (chunks, malformed) = parse_conflict_chunks(input);
        assert!(!malformed);
        assert_eq!(chunks.len(), 1);
        match &chunks[0] {
            MergeChunk::Conflict {
                ours,
                base,
                theirs,
                ..
            } => {
                assert_eq!(ours, &vec!["ours_1".to_string()]);
                assert_eq!(base.as_ref(), Some(&vec!["base_1".to_string()]));
                assert_eq!(theirs, &vec!["theirs_1".to_string()]);
            }
            _ => panic!("expected Conflict chunk"),
        }
    }

    /// マージ結果の結合・再エンコード時に BOM・CRLF・Shift_JIS が保持されることを検証する。
    #[test]
    fn test_assemble_and_encode_preserves_bom_crlf_and_sjis() {
        let fmt_utf8_bom_crlf = FileFormat {
            encoding: UTF_8,
            has_bom: true,
            line_ending: LineEnding::CrLf,
            dominant_line_ending: LineEnding::CrLf,
            has_trailing_newline: true,
            is_binary: false,
            is_lossy: false,
        };
        let chunks = vec![
            MergeChunk::Normal {
                start_line: 1,
                lines: vec!["top".to_string()],
            },
            MergeChunk::Conflict {
                index: 1,
                ours_label: "HEAD".to_string(),
                theirs_label: "feat".to_string(),
                ours: vec!["a".to_string()],
                base: None,
                theirs: vec!["b".to_string()],
                resolution: Some(ConflictResolution::Both),
            },
        ];
        let text = assemble_merged_text(&chunks, &fmt_utf8_bom_crlf);
        assert_eq!(text, "top\r\na\r\nb\r\n");
        let bytes = encode_with_format(&text, &fmt_utf8_bom_crlf).unwrap();
        assert_eq!(bytes, b"\xEF\xBB\xBFtop\r\na\r\nb\r\n");

        let fmt_sjis = FileFormat {
            encoding: SHIFT_JIS,
            has_bom: false,
            line_ending: LineEnding::Lf,
            dominant_line_ending: LineEnding::Lf,
            has_trailing_newline: false,
            is_binary: false,
            is_lossy: false,
        };
        let sjis_bytes = encode_with_format("テスト", &fmt_sjis).unwrap();
        assert_eq!(sjis_bytes, vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67]);
    }

    /// 閉じマーカー（`>>>>>>>`）が欠落した不正なコンフリクトで `malformed=true` が返ることを検証する。
    #[test]
    fn test_parse_malformed_conflict_missing_closing_marker() {
        let input = "<<<<<<< HEAD\nours_line\n=======\ntheirs_line\n";
        let (chunks, malformed) = parse_conflict_chunks(input);
        assert!(malformed);
        assert_eq!(chunks.len(), 1);
    }

    /// Shift_JIS と UTF-8 が混在したコンフリクトバイト列でも損失なくデコード・パースできることを検証する。
    #[test]
    fn test_parse_mixed_sjis_and_utf8_conflict_bytes() {
        let (sjis_normal, _, _) = SHIFT_JIS.encode("共通");
        let (sjis_ours, _, _) = SHIFT_JIS.encode("テスト");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&sjis_normal);
        bytes.extend_from_slice(b"\n<<<<<<< HEAD\n");
        bytes.extend_from_slice(&sjis_ours);
        bytes.extend_from_slice(b"\n=======\n");
        bytes.extend_from_slice("日本語テスト".as_bytes());
        bytes.extend_from_slice(b"\n>>>>>>> feature\n");

        let (chunks, malformed, format) = parse_conflict_bytes(&bytes);
        assert!(!malformed);
        assert_eq!(format.encoding, SHIFT_JIS);
        assert!(!format.is_lossy);
        assert_eq!(chunks.len(), 2);
        match &chunks[0] {
            MergeChunk::Normal { lines, .. } => assert_eq!(lines, &vec!["共通".to_string()]),
            _ => panic!("expected Normal chunk"),
        }
        match &chunks[1] {
            MergeChunk::Conflict { ours, theirs, .. } => {
                assert_eq!(ours, &vec!["テスト".to_string()]);
                assert_eq!(theirs, &vec!["日本語テスト".to_string()]);
            }
            _ => panic!("expected Conflict chunk"),
        }
    }

    /// theirs 行末に閉じマーカーが連結されたケース（改行なし）でも正しく分離パースされることを検証する。
    #[test]
    fn test_parse_inline_theirs_closing_marker() {
        let input = "<<<<<<< HEAD\nours_line\n=======\ntheirs_line>>>>>>> 982b2c1 (msg)\nafter\n";
        let (chunks, malformed) = parse_conflict_chunks(input);
        assert!(!malformed);
        assert_eq!(chunks.len(), 2);
        match &chunks[0] {
            MergeChunk::Conflict {
                ours,
                theirs,
                theirs_label,
                ..
            } => {
                assert_eq!(ours, &vec!["ours_line".to_string()]);
                assert_eq!(theirs, &vec!["theirs_line".to_string()]);
                assert_eq!(theirs_label, "982b2c1 (msg)");
            }
            _ => panic!("expected Conflict chunk"),
        }
        match &chunks[1] {
            MergeChunk::Normal { lines, .. } => assert_eq!(lines, &vec!["after".to_string()]),
            _ => panic!("expected Normal chunk"),
        }
    }

    /// コンフリクトカードのレイアウトキャッシュ再構築で、件数・未解決一覧・Y座標が重複なく単調増加になることを検証する。
    #[test]
    fn test_compute_conflict_card_height_and_layout_cache() {
        let mut input = String::new();
        for i in 0..100 {
            input.push_str(&format!("normal_{i}\n"));
        }
        input.push_str("<<<<<<< HEAD\nours1\nours2\n=======\ntheirs1\n>>>>>>> feat\n");
        input.push_str("mid\n");
        input.push_str("<<<<<<< HEAD\no\n||||||| base\nb\n=======\nt\n>>>>>>> feat\n");

        let (chunks, malformed) = parse_conflict_chunks(&input);
        assert!(!malformed);

        let mut app = MergeViewApp {
            working_dir: PathBuf::new(),
            rel_path: "test.txt".to_string(),
            lang: Lang::En,
            format: None,
            encoding_badge: String::new(),
            chunks,
            conflict_display_cache: HashMap::new(),
            manual_editors: HashMap::new(),
            load_error: None,
            action_error: None,
            has_malformed_conflict: false,
            is_large_file: false,
            confirm_zdiff3: false,
            active_conflict_cursor: 0,
            scroll_id: Id::new("test_scroll"),
            scroll_offset_y: 0.0,
            viewport_height: 600.0,
            window_width: 900.0,
            visual_items: Vec::new(),
            conflict_y_map: HashMap::new(),
            total_content_height: 0.0,
            total_conflicts: 0,
            unresolved_indices: Vec::new(),
            has_missing_base: false,
        };
        app.rebuild_layout_cache();

        assert_eq!(app.total_conflicts, 2);
        assert_eq!(app.unresolved_indices, vec![1, 2]);
        assert!(app.has_missing_base);
        // 100 normal lines + 1 conflict + 1 normal line + 1 conflict = 103 visual items
        assert_eq!(app.visual_items.len(), 103);
        let y1 = app.conflict_y_map[&1];
        let y2 = app.conflict_y_map[&2];
        assert!(y2 > y1);

        // Ensure visual_items are strictly non-overlapping and monotonically increasing
        for w in app.visual_items.windows(2) {
            assert!(w[0].bottom() <= w[1].y() + 0.001);
        }
    }

    /// 表示用サニタイズではタブ展開・制御文字除去を行う一方、マージ結果の結合時には元のタブ文字を保持することを検証する。
    #[test]
    fn test_sanitize_display_line_and_preserve_tabs_on_assemble() {
        // タブ・制御文字を含まない場合は Borrowed を返す
        let plain = sanitize_display_line("plain text");
        assert!(matches!(plain, std::borrow::Cow::Borrowed("plain text")));

        // 表示用サニタイズはタブを4スペースへ展開し制御文字を除去する
        assert_eq!(sanitize_display_line("\tlet x = 1;\r\x07"), "    let x = 1;");
        assert_eq!(sanitize_display_line("\t日本語\t確認"), "    日本語    確認");

        // パース → 解決 → 結合では元のタブ文字がそのまま保持される
        let input = "\tbefore\n<<<<<<< HEAD\n\tours_tab\n=======\n\ttheirs_tab\n>>>>>>> feature\n\tafter\n";
        let (mut chunks, malformed, format) = parse_conflict_bytes(input.as_bytes());
        assert!(!malformed);

        if let MergeChunk::Conflict { resolution, .. } = &mut chunks[1] {
            *resolution = Some(ConflictResolution::Ours);
        } else {
            panic!("expected Conflict chunk");
        }

        let assembled = assemble_merged_text(&chunks, &format);
        assert_eq!(assembled, "\tbefore\n\tours_tab\n\tafter");
    }

    /// `SanitizedLineOverrides` がクリーン行を借用し、タブ・制御文字を含む行のみ変換キャッシュすることを検証する。
    #[test]
    fn test_sanitized_line_overrides_borrows_clean_and_caches_dirty() {
        let clean_lines = vec!["alpha".to_string(), "beta".to_string()];
        let clean_cache = SanitizedLineOverrides::from_lines(&clean_lines);
        assert!(clean_cache.overrides.is_empty());
        assert_eq!(clean_cache.get(0, &clean_lines[0]), "alpha");
        assert_eq!(clean_cache.get(1, &clean_lines[1]), "beta");

        let mixed_lines = vec![
            "plain".to_string(),
            "\tindented\x07".to_string(),
            "last".to_string(),
        ];
        let mixed_cache = SanitizedLineOverrides::from_lines(&mixed_lines);
        assert_eq!(mixed_cache.overrides.len(), 3);
        assert_eq!(mixed_cache.get(0, &mixed_lines[0]), "plain");
        assert_eq!(mixed_cache.get(1, &mixed_lines[1]), "    indented");
        assert_eq!(mixed_cache.get(2, &mixed_lines[2]), "last");
        // 元データ自体は変更されない
        assert_eq!(mixed_lines[1], "\tindented\x07");
    }

    /// ビューポート Y 範囲に対する可視行レンジ計算（空・範囲外・先頭/中間/末尾クランプ）を検証する。
    #[test]
    fn test_compute_visible_line_range() {
        // 空セクション
        assert_eq!(compute_visible_line_range(0, 100.0, 0.0, 600.0), (0, 0));

        // 100 行 (body_y=100.0, body_bottom=1900.0)
        // 完全に上方で範囲外
        assert_eq!(compute_visible_line_range(100, 100.0, 0.0, 100.0), (0, 0));
        // 完全に下方で範囲外
        assert_eq!(compute_visible_line_range(100, 100.0, 1900.0, 2400.0), (0, 0));
        // 先頭 5 行だけ重複 (100.0..190.0)
        assert_eq!(compute_visible_line_range(100, 100.0, 0.0, 190.0), (0, 5));
        // 中間 (100 + 10*18 = 280.0 〜 100 + 20*18 = 460.0)
        assert_eq!(compute_visible_line_range(100, 100.0, 280.0, 460.0), (10, 20));
        // 末尾を超過してクランプ
        assert_eq!(compute_visible_line_range(100, 100.0, 1810.0, 2500.0), (95, 100));
    }

    /// `rebuild_conflict_display_cache` がタイトル文字列とサニタイズ済み行キャッシュを正しく生成することを検証する。
    #[test]
    fn test_rebuild_conflict_display_cache() {
        let input = "<<<<<<< HEAD\n\tours_tab\n||||||| base_sha\nbase_line\n=======\ntheirs_line\n>>>>>>> feat\n";
        let (chunks, malformed) = parse_conflict_chunks(input);
        assert!(!malformed);

        let mut app = MergeViewApp {
            working_dir: PathBuf::new(),
            rel_path: "test.txt".to_string(),
            lang: Lang::En,
            format: None,
            encoding_badge: String::new(),
            chunks,
            conflict_display_cache: HashMap::new(),
            manual_editors: HashMap::new(),
            load_error: None,
            action_error: None,
            has_malformed_conflict: false,
            is_large_file: false,
            confirm_zdiff3: false,
            active_conflict_cursor: 0,
            scroll_id: Id::new("test_cache_scroll"),
            scroll_offset_y: 0.0,
            viewport_height: 600.0,
            window_width: 900.0,
            visual_items: Vec::new(),
            conflict_y_map: HashMap::new(),
            total_content_height: 0.0,
            total_conflicts: 0,
            unresolved_indices: Vec::new(),
            has_missing_base: false,
        };
        app.rebuild_conflict_display_cache();

        let cached = app.conflict_display_cache.get(&1).expect("cache for conflict #1");
        assert_eq!(cached.title, "Conflict #1");
        assert_eq!(cached.ours_title, "Ours (HEAD)");
        assert_eq!(cached.theirs_title, "Theirs (feat)");
        assert_eq!(cached.ours.get(0, "\tours_tab"), "    ours_tab");
        assert!(cached.base.as_ref().unwrap().overrides.is_empty());
        assert!(cached.theirs.overrides.is_empty());
    }
}
