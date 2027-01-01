//! テーブル表示用のカラム幅管理・実測ベーステキスト省略ユーティリティ。
//!
//! `iced` に標準の高機能テーブルウィジェットが導入された際に容易に差し替えられるよう、
//! カラム幅状態・境界ドラッグ／ダブルクリック自動フィット・ヘッダー横スクロール同期・
//! 実フォント計測による 1 行省略表示をこのモジュールへ分離しています。

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use iced::advanced::Widget;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self as adv_text, Paragraph as _};
use iced::advanced::widget::tree::{self, Tree};
use iced::mouse;
use iced::widget::{Space, container, mouse_area, scrollable, text};
use iced::{Background, Color, Element, Font, Length, Pixels, Rectangle, Size, Task};

/// 変更ファイル一覧ペインで幅調整・自動フィット対象となるカラム種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesColTarget {
    /// File カラム。
    File,
    /// Directory カラム。
    Directory,
    /// Changes カラム。
    Changes,
}

/// カラム境界のドラッグリサイズ状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColDragState {
    pub target: FilesColTarget,
    pub start_x: i32,
    pub start_width: i32,
}

/// 変更ファイル一覧テーブルのカラム幅・ドラッグ・ダブルクリック・横スクロール同期を管理する構造体。
pub struct FilesTableColumns {
    pub header_scroll_id: iced::widget::Id,
    pub scroll_offset_x: f32,
    pub viewport_width: f32,
    pub file_col_width: Option<f32>,
    pub dir_col_width: Option<f32>,
    pub changes_col_width: Option<f32>,
    pub last_resize_click: Option<(FilesColTarget, Instant)>,
    pub dragging: Option<ColDragState>,
}

impl FilesTableColumns {
    pub fn new(initial_width: f32) -> Self {
        Self {
            header_scroll_id: iced::widget::Id::unique(),
            scroll_offset_x: 0.0,
            viewport_width: initial_width,
            file_col_width: None,
            dir_col_width: None,
            changes_col_width: None,
            last_resize_click: None,
            dragging: None,
        }
    }

    pub fn on_window_resized(&mut self, width: f32) {
        self.viewport_width = width;
    }

    pub fn reset_scroll_x<Message: 'static>(&mut self) -> Task<Message> {
        self.scroll_offset_x = 0.0;
        iced::widget::operation::scroll_to(
            self.header_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    /// ビューポート幅とカスタム幅設定から `(file_w, dir_w, changes_w)` の確定ピクセル幅を返します。
    pub fn effective_widths(&self, window_width: f32) -> (f32, f32, f32) {
        let vp_w = self.viewport_width.max(window_width - 16.0).max(200.0);
        let st_w = 28.0;
        let changes_w = self.changes_col_width.unwrap_or(100.0);
        // spacing(6)*3 = 18.0 + 左右 padding 16.0 + スクロールバー余白 16.0 = 50.0
        let avail_fd = (vp_w - st_w - changes_w - 50.0).max(160.0);
        let file_w = self.file_col_width.unwrap_or_else(|| {
            if let Some(dw) = self.dir_col_width {
                (avail_fd - dw).max(120.0)
            } else {
                (avail_fd * 0.4).round()
            }
        });
        let dir_w = self.dir_col_width.unwrap_or_else(|| {
            if let Some(fw) = self.file_col_width {
                (avail_fd - fw).max(120.0)
            } else {
                (avail_fd * 0.6).round()
            }
        });
        (file_w, dir_w, changes_w)
    }

    /// テーブル行・ヘッダー全体の確定幅（px）を返します。
    ///
    /// `scrollable(Direction::Both / Horizontal)` 内では `Length::Fill` / `FillPortion` が
    /// `Shrink` 扱いになるため、常にこの確定幅を `Length::Fixed` で渡します。
    pub fn row_total_width(&self, window_width: f32) -> f32 {
        let (file_w, dir_w, changes_w) = self.effective_widths(window_width);
        let total_content_w = 28.0 + file_w + dir_w + changes_w + 18.0 + 16.0;
        let has_custom = self.file_col_width.is_some()
            || self.dir_col_width.is_some()
            || self.changes_col_width.is_some();
        if has_custom {
            let vp_w = self.viewport_width.max(window_width - 16.0).max(200.0);
            total_content_w.max(vp_w - 2.0)
        } else {
            total_content_w
        }
    }
}

impl FilesTableColumns {
    /// 境界ハンドル押下時の処理（ダブルクリックなら最大幅へ展開/解除、シングルならドラッグ開始）。
    pub fn on_handle_pressed<F>(
        &mut self,
        target: FilesColTarget,
        cursor_x: f32,
        window_width: f32,
        measure_max_width: F,
    ) where
        F: FnOnce(FilesColTarget) -> f32,
    {
        self.on_handle_pressed_inner(
            target,
            cursor_x,
            window_width,
            measure_max_width,
            Instant::now(),
        );
    }

    /// テスト用: 時刻を明示指定して境界ハンドル押下処理を実行します。
    #[cfg(test)]
    pub fn on_handle_pressed_at<F>(
        &mut self,
        target: FilesColTarget,
        cursor_x: f32,
        window_width: f32,
        now: Instant,
        measure_max_width: F,
    ) where
        F: FnOnce(FilesColTarget) -> f32,
    {
        self.on_handle_pressed_inner(target, cursor_x, window_width, measure_max_width, now);
    }

    fn on_handle_pressed_inner<F>(
        &mut self,
        target: FilesColTarget,
        cursor_x: f32,
        window_width: f32,
        measure_max_width: F,
        now: Instant,
    ) where
        F: FnOnce(FilesColTarget) -> f32,
    {
        let is_double = self
            .last_resize_click
            .map(|(prev_target, prev_time)| {
                prev_target == target && now.duration_since(prev_time).as_millis() <= 400
            })
            .unwrap_or(false);

        if is_double {
            self.last_resize_click = None;
            self.dragging = None;
            let max_w = measure_max_width(target);
            let current_opt = match target {
                FilesColTarget::File => &mut self.file_col_width,
                FilesColTarget::Directory => &mut self.dir_col_width,
                FilesColTarget::Changes => &mut self.changes_col_width,
            };
            if current_opt
                .map(|w| (w - max_w).abs() < 1.5)
                .unwrap_or(false)
            {
                *current_opt = None;
            } else {
                *current_opt = Some(max_w);
            }
        } else {
            self.last_resize_click = Some((target, now));
            let (file_w, dir_w, changes_w) = self.effective_widths(window_width);
            let cur_w = match target {
                FilesColTarget::File => file_w,
                FilesColTarget::Directory => dir_w,
                FilesColTarget::Changes => changes_w,
            };
            self.dragging = Some(ColDragState {
                target,
                start_x: cursor_x.round() as i32,
                start_width: cur_w.round() as i32,
            });
        }
    }

    pub fn on_cursor_moved(&mut self, cursor_x: f32) {
        if let Some(drag) = self.dragging {
            let delta = cursor_x - drag.start_x as f32;
            let new_w = (drag.start_width as f32 + delta).clamp(60.0, 4000.0);
            match drag.target {
                FilesColTarget::File => self.file_col_width = Some(new_w),
                FilesColTarget::Directory => self.dir_col_width = Some(new_w),
                FilesColTarget::Changes => self.changes_col_width = Some(new_w),
            }
        }
    }

    pub fn on_mouse_released(&mut self) {
        self.dragging = None;
    }

    /// 本体スクロールイベントからビューポート幅と横スクロール位置を更新し、ヘッダー同期用タスクを返します。
    pub fn on_body_scrolled<Message: 'static>(
        &mut self,
        vp: &scrollable::Viewport,
    ) -> Option<Task<Message>> {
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

/// ヘッダーのカラム境界リサイズハンドルを構築します。
pub fn col_resize_handle<'a, Message: Clone + 'a>(on_press: Message) -> Element<'a, Message> {
    mouse_area(
        container(
            container(
                Space::new()
                    .width(Length::Fixed(1.0))
                    .height(Length::Fixed(14.0)),
            )
            .style(|theme| container::Style {
                background: Some(Background::Color(
                    crate::theme::ColorKey::SplitterHandle.from_iced(theme),
                )),
                ..Default::default()
            }),
        )
        .width(Length::Fixed(6.0))
        .height(Length::Fixed(18.0))
        .center_x(Length::Fixed(6.0))
        .center_y(Length::Fixed(18.0)),
    )
    .interaction(mouse::Interaction::ResizingHorizontally)
    .on_press(on_press)
    .into()
}

/// アプリケーションのデフォルトフォントを返します（実測幅計算用・プロセス内キャッシュ）。
pub fn app_default_font() -> Font {
    crate::fonts::ui_font()
}

/// テキスト内容に応じて最適なシェイピングモードを返します。
///
/// ASCII のみの文字列は `Shaping::Basic` で高速に計測・描画し、
/// 非 ASCII 文字（日本語や絵文字等）を含む場合のみ `Shaping::Advanced` を使用します。
#[inline]
pub fn select_shaping(text_str: &str) -> adv_text::Shaping {
    if text_str.is_ascii() {
        adv_text::Shaping::Basic
    } else {
        adv_text::Shaping::Advanced
    }
}

/// 1 行 `Paragraph` を構築する内部ヘルパー。
#[inline]
fn make_single_line_paragraph(
    text_str: &str,
    max_width: f32,
    font: Font,
    size: Pixels,
    shaping: adv_text::Shaping,
) -> <iced::Renderer as adv_text::Renderer>::Paragraph {
    <iced::Renderer as adv_text::Renderer>::Paragraph::with_text(adv_text::Text {
        content: text_str,
        bounds: Size::new(max_width, f32::INFINITY),
        size,
        line_height: adv_text::LineHeight::default(),
        font,
        align_x: adv_text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping,
        wrapping: text::Wrapping::None,
    })
}

/// 指定フォント・サイズで 1 行テキストの実描画幅（px）を計測します。
pub fn measure_text_width(text_str: &str, font: Font, size: Pixels) -> f32 {
    if text_str.is_empty() {
        return 0.0;
    }
    let paragraph = make_single_line_paragraph(
        text_str,
        f32::INFINITY,
        font,
        size,
        select_shaping(text_str),
    );
    paragraph.min_bounds().width
}

/// 行イテレータから実フォント幅計測を用いて最大描画幅（px）を求めます。
///
/// 巨大ファイルでの全行シェーピングを避けるため、まず軽量な表示幅スコア
/// （ASCII=1、非 ASCII=2）で上位 8 行だけを抽出し、その候補を実測して最大値を返します。
pub fn measure_max_code_width<'a>(
    lines: impl IntoIterator<Item = &'a str>,
    font: Font,
    size: Pixels,
) -> f32 {
    const TOP_K: usize = 8;
    let mut top: Vec<(usize, &'a str)> = Vec::with_capacity(TOP_K);
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let score: usize = line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
        if top.len() < TOP_K {
            let pos = top.partition_point(|&(s, _)| s >= score);
            top.insert(pos, (score, line));
        } else if score > top[TOP_K - 1].0 {
            top.pop();
            let pos = top.partition_point(|&(s, _)| s >= score);
            top.insert(pos, (score, line));
        }
    }
    top.into_iter()
        .map(|(_, line)| measure_text_width(line, font, size))
        .fold(0.0_f32, f32::max)
}

/// 実フォントの描画幅計測に基づき、`max_width` に収まるよう末尾 `...` で省略した文字列を返します。
pub fn fit_text_with_ellipsis(s: &str, max_width: f32, font: Font, size: Pixels) -> String {
    if s.is_empty() || max_width <= 0.0 {
        return String::new();
    }
    let shaping = select_shaping(s);
    if make_single_line_paragraph(s, f32::INFINITY, font, size, shaping)
        .min_bounds()
        .width
        <= max_width
    {
        return s.to_string();
    }
    fit_overflowing_text_with_ellipsis(s, max_width, font, size, shaping)
}

/// `max_width` を超過することが確定した文字列に対し、二分探索で末尾 `...` 付き省略文字列を生成します。
fn fit_overflowing_text_with_ellipsis(
    s: &str,
    max_width: f32,
    font: Font,
    size: Pixels,
    shaping: adv_text::Shaping,
) -> String {
    let ellipsis = "...";
    let ellipsis_w = make_single_line_paragraph(
        ellipsis,
        f32::INFINITY,
        font,
        size,
        adv_text::Shaping::Basic,
    )
    .min_bounds()
    .width;
    if max_width <= ellipsis_w {
        return ellipsis.to_string();
    }
    let budget = max_width - ellipsis_w;
    if s.is_ascii() {
        let mut lo = 0usize;
        let mut hi = s.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if make_single_line_paragraph(&s[..mid], f32::INFINITY, font, size, shaping)
                .min_bounds()
                .width
                <= budget
            {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        return format!("{}...", &s[..lo]);
    }
    let boundaries: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    let mut lo = 0usize;
    let mut hi = boundaries.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let end_byte = if mid == boundaries.len() {
            s.len()
        } else {
            boundaries[mid]
        };
        if make_single_line_paragraph(&s[..end_byte], f32::INFINITY, font, size, shaping)
            .min_bounds()
            .width
            <= budget
        {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let end_byte = if lo == 0 {
        0
    } else if lo == boundaries.len() {
        s.len()
    } else {
        boundaries[lo]
    };
    format!("{}...", &s[..end_byte])
}

/// レイアウト時に割り当てられた実幅と実フォントメトリクスを用いて 1 行省略表示を行うテキストウィジェット。
pub struct EllipsizedText {
    content: String,
    size: Pixels,
    width: Length,
    color: Option<Color>,
    font: Option<Font>,
}

pub fn ellipsized_text(content: impl Into<String>) -> EllipsizedText {
    EllipsizedText {
        content: content.into(),
        size: Pixels(13.0),
        width: Length::Shrink,
        color: None,
        font: None,
    }
}

impl EllipsizedText {
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = size.into();
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }
}

const MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN: usize = 2048;

type CachedParagraph = <iced::Renderer as adv_text::Renderer>::Paragraph;

struct ParagraphCacheEntry {
    content: String,
    quantized_w: i32,
    size_bits: u32,
    font: Font,
    paragraph: CachedParagraph,
}

#[derive(Default)]
struct ParagraphCache {
    current: HashMap<u64, Vec<ParagraphCacheEntry>>,
    current_len: usize,
    previous: HashMap<u64, Vec<ParagraphCacheEntry>>,
    previous_len: usize,
}

impl ParagraphCache {
    fn hash_key(content: &str, quantized_w: i32, size_bits: u32, font: &Font) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut hasher);
        quantized_w.hash(&mut hasher);
        size_bits.hash(&mut hasher);
        font.hash(&mut hasher);
        hasher.finish()
    }

    #[cfg(test)]
    fn total_len(&self) -> usize {
        self.current_len + self.previous_len
    }

    fn get(
        &mut self,
        content: &str,
        quantized_w: i32,
        size_bits: u32,
        font: &Font,
    ) -> Option<CachedParagraph> {
        let hash = Self::hash_key(content, quantized_w, size_bits, font);
        if let Some(bucket) = self.current.get(&hash)
            && let Some(entry) = bucket.iter().find(|e| {
                e.quantized_w == quantized_w
                    && e.size_bits == size_bits
                    && &e.font == font
                    && e.content.as_str() == content
            })
        {
            return Some(entry.paragraph.clone());
        }
        let promoted = self.previous.get(&hash).and_then(|bucket| {
            bucket
                .iter()
                .find(|e| {
                    e.quantized_w == quantized_w
                        && e.size_bits == size_bits
                        && &e.font == font
                        && e.content.as_str() == content
                })
                .map(|e| e.paragraph.clone())
        })?;
        // 現在表示中・直近参照の行が次の世代交代で落ちないよう現役世代へ昇格させる
        self.insert(content, quantized_w, size_bits, *font, promoted.clone());
        Some(promoted)
    }

    fn insert(
        &mut self,
        content: &str,
        quantized_w: i32,
        size_bits: u32,
        font: Font,
        paragraph: CachedParagraph,
    ) {
        let hash = Self::hash_key(content, quantized_w, size_bits, &font);
        if let Some(bucket) = self.current.get_mut(&hash)
            && let Some(existing) = bucket.iter_mut().find(|e| {
                e.quantized_w == quantized_w
                    && e.size_bits == size_bits
                    && e.font == font
                    && e.content.as_str() == content
            })
        {
            existing.paragraph = paragraph;
            return;
        }
        if self.current_len >= MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN {
            self.previous = std::mem::take(&mut self.current);
            self.previous_len = self.current_len;
            self.current_len = 0;
        }
        let bucket = self.current.entry(hash).or_default();
        bucket.push(ParagraphCacheEntry {
            content: content.to_string(),
            quantized_w,
            size_bits,
            font,
            paragraph,
        });
        self.current_len += 1;
    }
}

thread_local! {
    static ELLIPSIZED_PARAGRAPH_CACHE: RefCell<ParagraphCache> =
        RefCell::new(ParagraphCache::default());
}

#[derive(Default)]
struct EllipsizedTextState {
    last_key: Option<(String, i32, u32, Font)>,
    paragraph: CachedParagraph,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for EllipsizedText {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<EllipsizedTextState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(EllipsizedTextState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        use iced::advanced::text::Renderer as _;

        let state = tree.state.downcast_mut::<EllipsizedTextState>();
        let limits = limits.width(self.width);
        let max_w = limits.max().width;
        let font = self.font.unwrap_or_else(|| renderer.default_font());
        let quantized_w = if max_w.is_finite() {
            (max_w * 4.0).round() as i32
        } else {
            -1
        };
        let size_bits = self.size.0.to_bits();
        let l1_hit = state.last_key.as_ref().is_some_and(|(s, w, sz, f)| {
            s.as_str() == self.content.as_str()
                && *w == quantized_w
                && *sz == size_bits
                && *f == font
        });

        if !l1_hit {
            // スクロールで Column の子インデックスがズレても L2 共有キャッシュから
            // Arc<Paragraph> を O(1) で再利用し、再シェイピング・幅計測を回避する。
            let cached = ELLIPSIZED_PARAGRAPH_CACHE.with(|cache| {
                cache
                    .borrow_mut()
                    .get(&self.content, quantized_w, size_bits, &font)
            });

            state.paragraph = if let Some(paragraph) = cached {
                paragraph
            } else {
                let shaping = select_shaping(&self.content);
                let full_paragraph =
                    make_single_line_paragraph(&self.content, max_w, font, self.size, shaping);
                let built = if max_w.is_finite() && full_paragraph.min_bounds().width > max_w {
                    let fitted = fit_overflowing_text_with_ellipsis(
                        &self.content,
                        max_w,
                        font,
                        self.size,
                        shaping,
                    );
                    make_single_line_paragraph(&fitted, max_w, font, self.size, shaping)
                } else {
                    full_paragraph
                };
                ELLIPSIZED_PARAGRAPH_CACHE.with(|cache| {
                    cache.borrow_mut().insert(
                        &self.content,
                        quantized_w,
                        size_bits,
                        font,
                        built.clone(),
                    );
                });
                built
            };
            state.last_key = Some((self.content.clone(), quantized_w, size_bits, font));
        }

        let resolved = limits.resolve(self.width, Length::Shrink, state.paragraph.min_bounds());
        layout::Node::new(resolved)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::text::Renderer as _;

        let state = tree.state.downcast_ref::<EllipsizedTextState>();
        let color = self.color.unwrap_or(style.text_color);
        renderer.fill_paragraph(
            &state.paragraph,
            layout.bounds().position(),
            color,
            *viewport,
        );
    }
}

/// 省略処理を行わず L1+L2 共有 `Paragraph` キャッシュのみを利用する単一行テキストウィジェット。
///
/// 仮想スクロールで `Column` の子インデックスがズレても、同一文字列・サイズ・フォントの
/// `Arc<Paragraph>` を O(1) で再利用して再シェイピングを回避します。
/// `Cow<'a, str>` を保持するため、借用可能な文字列では構築時のヒープ確保も発生しません。
pub struct CachedText<'a> {
    content: std::borrow::Cow<'a, str>,
    size: Pixels,
    color: Option<Color>,
    font: Option<Font>,
}

/// 共有 `Paragraph` キャッシュ対応の単一行テキストウィジェットを生成します。
pub fn cached_text<'a>(content: impl Into<std::borrow::Cow<'a, str>>) -> CachedText<'a> {
    CachedText {
        content: content.into(),
        size: Pixels(13.0),
        color: None,
        font: None,
    }
}

impl<'a> CachedText<'a> {
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = size.into();
        self
    }

    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn font(mut self, font: Font) -> Self {
        self.font = Some(font);
        self
    }
}

impl<'a, Message> Widget<Message, iced::Theme, iced::Renderer> for CachedText<'a> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<EllipsizedTextState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(EllipsizedTextState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        use iced::advanced::text::Renderer as _;

        let state = tree.state.downcast_mut::<EllipsizedTextState>();
        let font = self.font.unwrap_or_else(|| renderer.default_font());
        // 省略・折り返しなし（f32::INFINITY）を表す固定キー `-1` で EllipsizedText と L2 キャッシュを共有
        let quantized_w = -1i32;
        let size_bits = self.size.0.to_bits();
        let l1_hit = state.last_key.as_ref().is_some_and(|(s, w, sz, f)| {
            s.as_str() == self.content.as_ref()
                && *w == quantized_w
                && *sz == size_bits
                && *f == font
        });

        if !l1_hit {
            let cached = ELLIPSIZED_PARAGRAPH_CACHE.with(|cache| {
                cache
                    .borrow_mut()
                    .get(&self.content, quantized_w, size_bits, &font)
            });

            state.paragraph = if let Some(paragraph) = cached {
                paragraph
            } else {
                let shaping = select_shaping(&self.content);
                let built = make_single_line_paragraph(
                    &self.content,
                    f32::INFINITY,
                    font,
                    self.size,
                    shaping,
                );
                ELLIPSIZED_PARAGRAPH_CACHE.with(|cache| {
                    cache.borrow_mut().insert(
                        &self.content,
                        quantized_w,
                        size_bits,
                        font,
                        built.clone(),
                    );
                });
                built
            };
            state.last_key = Some((self.content.to_string(), quantized_w, size_bits, font));
        }

        let resolved = limits.resolve(Length::Shrink, Length::Shrink, state.paragraph.min_bounds());
        layout::Node::new(resolved)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::text::Renderer as _;

        let state = tree.state.downcast_ref::<EllipsizedTextState>();
        let color = self.color.unwrap_or(style.text_color);
        renderer.fill_paragraph(
            &state.paragraph,
            layout.bounds().position(),
            color,
            *viewport,
        );
    }
}

impl<'a, Message: 'a> From<CachedText<'a>> for Element<'a, Message, iced::Theme, iced::Renderer> {
    fn from(w: CachedText<'a>) -> Self {
        Self::new(w)
    }
}

impl<'a, Message: 'a> From<EllipsizedText> for Element<'a, Message, iced::Theme, iced::Renderer> {
    fn from(w: EllipsizedText) -> Self {
        Self::new(w)
    }
}

/// コード行から制御文字を除去し、タブを半角スペース 4 つに展開します。
///
/// `\t` も制御文字も含まない行はアロケーションなしで `Cow::Borrowed(line)` を返します。
pub fn sanitize_code_line(line: &str) -> std::borrow::Cow<'_, str> {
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

/// Unix エポック（1970-01-01）からの経過日数をグレゴリオ暦の `(year, month, day)` に変換します。
///
/// 外部クレート（chrono 等）に依存せず日付計算を行うため、Howard Hinnant の `civil_from_days` を使用しています。
pub fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ParagraphCache` のヒット/ミス、世代交代による昇格、古いエントリの破棄を検証する。
    #[test]
    fn test_paragraph_cache_hit_miss_and_eviction() {
        let mut cache = ParagraphCache::default();
        let font = Font::DEFAULT;
        let size = Pixels(13.0);
        let size_bits = size.0.to_bits();
        let p = make_single_line_paragraph("v1.0.0", 200.0, font, size, adv_text::Shaping::Basic);

        // 1. 未登録キーのミス、登録後のヒット、同一キー再登録で件数が増えないこと
        assert!(cache.get("v1.0.0", 800, size_bits, &font).is_none());

        cache.insert("v1.0.0", 800, size_bits, font, p.clone());
        assert!(cache.get("v1.0.0", 800, size_bits, &font).is_some());
        assert_eq!(cache.current_len, 1);
        assert_eq!(cache.previous_len, 0);
        assert_eq!(cache.total_len(), 1);

        cache.insert("v1.0.0", 800, size_bits, font, p.clone());
        assert_eq!(cache.current_len, 1);
        assert_eq!(cache.total_len(), 1);

        assert!(cache.get("v1.0.0", 801, size_bits, &font).is_none());
        assert!(cache.get("v1.0.1", 800, size_bits, &font).is_none());

        // 2. 上限到達で世代交代が起きても、直前世代のエントリが引き続きヒットすること
        for i in 0..MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN {
            let name = format!("gen0-{i}");
            cache.insert(&name, 800, size_bits, font, p.clone());
        }
        assert_eq!(cache.previous_len, MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN);
        assert_eq!(cache.current_len, 1);
        assert!(cache.total_len() <= MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN * 2);

        // 直前世代の先頭エントリが全消去されずに残っていること
        assert!(cache.get("v1.0.0", 800, size_bits, &font).is_some());
        // 3. previous 世代からヒットしたエントリが current へ昇格すること
        assert_eq!(cache.current_len, 2);
        // 昇格されない別エントリを 1 つ確認用に残しておく（後ほど 2 世代経過後に破棄されることを検証）
        assert!(cache.get("gen0-0", 800, size_bits, &font).is_some());
        assert_eq!(cache.current_len, 3);

        // もう 1 回世代交代を起こす（current が MAX に達した次の挿入で回転）
        for i in 0..MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN {
            let name = format!("gen1-{i}");
            cache.insert(&name, 800, size_bits, font, p.clone());
        }
        assert!(cache.total_len() <= MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN * 2);

        // 昇格されたエントリはもう 1 回世代交代が起きても保持され続けること
        assert!(cache.get("v1.0.0", 800, size_bits, &font).is_some());
        assert!(cache.get("gen0-0", 800, size_bits, &font).is_some());

        // 4. 昇格されなかった古いエントリは 2 世代経過後に破棄されること
        assert!(cache.get("gen0-1", 800, size_bits, &font).is_none());
        assert!(cache.total_len() <= MAX_PARAGRAPH_CACHE_ENTRIES_PER_GEN * 2);
    }

    /// 無限幅キー（-1）と省略表示用の有限幅キーがキャッシュ内で衝突しないことを検証する。
    #[test]
    fn test_cached_text_uses_infinite_width_key_without_colliding_with_ellipsized() {
        let mut cache = ParagraphCache::default();
        let font = Font::DEFAULT;
        let size = Pixels(13.0);
        let size_bits = size.0.to_bits();
        let p_full = make_single_line_paragraph(
            "src/views/changes.rs",
            f32::INFINITY,
            font,
            size,
            adv_text::Shaping::Basic,
        );
        let p_ellipsized = make_single_line_paragraph(
            "src/views/...",
            100.0,
            font,
            size,
            adv_text::Shaping::Basic,
        );

        cache.insert("src/views/changes.rs", -1, size_bits, font, p_full);
        cache.insert("src/views/changes.rs", 400, size_bits, font, p_ellipsized);

        assert!(
            cache
                .get("src/views/changes.rs", -1, size_bits, &font)
                .is_some()
        );
        assert!(
            cache
                .get("src/views/changes.rs", 400, size_bits, &font)
                .is_some()
        );
        assert_eq!(cache.total_len(), 2);
    }

    #[test]
    fn test_civil_from_days_boundaries() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
        assert_eq!(civil_from_days(20_147), (2025, 2, 28));
        assert_eq!(civil_from_days(20_148), (2025, 3, 1));
        assert_eq!(civil_from_days(20_818), (2026, 12, 31));
    }

    #[test]
    fn test_measure_max_code_width_empty_ascii_and_japanese() {
        let font = Font::DEFAULT;
        let size = Pixels(13.0);

        // 空入力は 0.0
        assert_eq!(measure_max_code_width(std::iter::empty(), font, size), 0.0);
        assert_eq!(measure_max_code_width(["", ""], font, size), 0.0);

        // ASCII 行では最長行の実測幅と一致する
        let ascii_lines = [
            "short",
            "medium length line",
            "a very long ascii line for testing",
        ];
        let expected_ascii = measure_text_width(ascii_lines[2], font, size);
        let measured_ascii = measure_max_code_width(ascii_lines, font, size);
        assert!((measured_ascii - expected_ascii).abs() < 0.01);
        assert!(measured_ascii > measure_text_width(ascii_lines[1], font, size));

        // 日本語混在行は ASCII 同文字数より広く計測される
        let mixed_lines = ["1234567890", "日本語混在テスト1234567890", "short"];
        let expected_mixed = measure_text_width(mixed_lines[1], font, size);
        let measured_mixed = measure_max_code_width(mixed_lines, font, size);
        assert!((measured_mixed - expected_mixed).abs() < 0.01);
        assert!(measured_mixed > measure_text_width(mixed_lines[0], font, size));
    }
}
