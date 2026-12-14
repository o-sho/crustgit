//! 横スクロール・キャレット追従対応の共通マルチライン `text_editor` ウィジェット。
//!
//! Iced 標準の `text_editor` は横スクロールを持たず、`scrollable(Direction::Both)` で包んだ場合も
//! 以下の問題が発生するため、共通ラッパーウィジェットとして解決します：
//! 1. `layout()` 時に親から渡される `limits` から実ビューポート幅を取得し、画面横拡縮に正確に追従させる。
//! 2. `iced::advanced::text::Paragraph` で各行の実際の描画幅を計測（キャッシュ付き）し、過剰な右余白をなくす。
//! 3. `content.cursor()` の変化を検知し、キャレット座標がビューポート外に出た場合に内包する
//!    `Scrollable` を同期的にスクロール追従させる。

use std::rc::Rc;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self, Paragraph as _};
use iced::advanced::widget::operation::{self, Operation};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::mouse;
use iced::widget::{scrollable, text as text_widget, text_editor};
use iced::{Element, Event, Font, Length, Padding, Pixels, Rectangle, Size, Theme, Vector};

/// デフォルトのテキストパディング（フローティングスクロールバーとの重なり回避用余白を含む）。
const DEFAULT_EDITOR_PADDING: Padding = Padding {
    top: 5.0,
    right: 16.0,
    bottom: 18.0,
    left: 5.0,
};

/// 共通マルチラインエディタを生成します。
pub fn scrollable_text_editor<'a, Message: Clone + 'a>(
    content: &'a text_editor::Content,
) -> ScrollableTextEditor<'a, Message> {
    ScrollableTextEditor::new(content)
}

type EditorStyleFn<'a> = Rc<dyn Fn(&Theme, text_editor::Status) -> text_editor::Style + 'a>;


/// 横スクロール・キャレット追従対応マルチラインテキストエディタ。
pub struct ScrollableTextEditor<'a, Message> {
    content: &'a text_editor::Content,
    placeholder: Option<String>,
    font: Option<Font>,
    text_size: Option<Pixels>,
    line_height: text::LineHeight,
    width: Length,
    height: Length,
    padding: Padding,
    on_edit: Option<Rc<dyn Fn(text_editor::Action) -> Message + 'a>>,
    style: Option<EditorStyleFn<'a>>,
    inner: Element<'a, Message>,
}

impl<'a, Message: Clone + 'a> ScrollableTextEditor<'a, Message> {
    pub fn new(content: &'a text_editor::Content) -> Self {
        let mut editor = Self {
            content,
            placeholder: None,
            font: None,
            text_size: None,
            line_height: text::LineHeight::default(),
            width: Length::Fill,
            height: Length::Fill,
            padding: DEFAULT_EDITOR_PADDING,
            on_edit: None,
            style: None,
            inner: iced::widget::Space::new().into(),
        };
        editor.inner = editor.build_inner(120.0, 40.0);
        editor
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    pub fn font(mut self, font: impl Into<Font>) -> Self {
        self.font = Some(font.into());
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.text_size = Some(size.into());
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    #[allow(dead_code)]
    pub fn line_height(mut self, line_height: impl Into<text::LineHeight>) -> Self {
        self.line_height = line_height.into();
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    #[allow(dead_code)]
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    #[allow(dead_code)]
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    #[allow(dead_code)]
    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    pub fn on_action(
        mut self,
        on_edit: impl Fn(text_editor::Action) -> Message + 'a,
    ) -> Self {
        self.on_edit = Some(Rc::new(on_edit));
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    pub fn style(
        mut self,
        style: impl Fn(&Theme, text_editor::Status) -> text_editor::Style + 'a,
    ) -> Self {
        self.style = Some(Rc::new(style));
        self.inner = self.build_inner(120.0, 40.0);
        self
    }

    fn build_inner(&self, editor_width: f32, min_height: f32) -> Element<'a, Message> {
        let mut editor = text_editor(self.content)
            .wrapping(text_widget::Wrapping::None)
            .line_height(self.line_height)
            .width(editor_width.max(1.0))
            .min_height(min_height.max(1.0))
            .padding(self.padding);

        if let Some(ph) = &self.placeholder {
            editor = editor.placeholder(ph.clone());
        }
        if let Some(font) = self.font {
            editor = editor.font(font);
        }
        if let Some(size) = self.text_size {
            editor = editor.size(size);
        }
        if let Some(on_edit) = &self.on_edit {
            let cb = Rc::clone(on_edit);
            editor = editor.on_action(move |action| cb(action));
        }
        if let Some(style) = &self.style {
            let st = Rc::clone(style);
            editor = editor.style(move |theme, status| st(theme, status));
        }

        scrollable(editor)
            .direction(scrollable::Direction::Both {
                vertical: scrollable::Scrollbar::default(),
                horizontal: scrollable::Scrollbar::default(),
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

#[derive(Debug, Default)]
struct EditorScrollState {
    cached_lines: Vec<(String, f32)>,
    cached_max_width: f32,
    last_font: Option<Font>,
    last_text_size: Option<f32>,
    last_line_height: Option<text::LineHeight>,
    last_cursor: Option<text_editor::Cursor>,
    last_viewport: Option<Size>,
}

impl EditorScrollState {
    fn measure_max_line_width(
        &mut self,
        content: &text_editor::Content,
        font: Font,
        text_size: Pixels,
        line_height: text::LineHeight,
    ) -> f32 {
        let font_changed = self.last_font != Some(font);
        let size_changed = self.last_text_size != Some(text_size.0);
        let lh_changed = self.last_line_height != Some(line_height);
        let invalidate_all = font_changed || size_changed || lh_changed;

        if invalidate_all {
            self.cached_lines.clear();
            self.last_font = Some(font);
            self.last_text_size = Some(text_size.0);
            self.last_line_height = Some(line_height);
        }

        let line_count = content.line_count();
        let mut new_cache = Vec::with_capacity(line_count);
        let mut max_w = 0.0f32;

        for idx in 0..line_count {
            let line_text = content
                .line(idx)
                .map(|l| l.text.into_owned())
                .unwrap_or_default();

            let width = if !invalidate_all {
                if let Some((prev_text, prev_w)) = self.cached_lines.get(idx) {
                    if prev_text == &line_text {
                        *prev_w
                    } else {
                        measure_text_width(&line_text, font, text_size, line_height)
                    }
                } else {
                    measure_text_width(&line_text, font, text_size, line_height)
                }
            } else {
                measure_text_width(&line_text, font, text_size, line_height)
            };

            max_w = max_w.max(width);
            new_cache.push((line_text, width));
        }

        self.cached_lines = new_cache;
        self.cached_max_width = max_w;
        max_w
    }
}

fn measure_text_width(
    text_str: &str,
    font: Font,
    size: Pixels,
    line_height: text::LineHeight,
) -> f32 {
    if text_str.is_empty() {
        return 0.0;
    }
    let paragraph = <iced::Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(
        text::Text {
            content: text_str,
            bounds: Size::INFINITE,
            size,
            line_height,
            font,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text_widget::Wrapping::None,
        },
    );
    paragraph.min_bounds().width
}

fn measure_caret_x(
    content: &text_editor::Content,
    cursor: text_editor::Cursor,
    font: Font,
    size: Pixels,
    line_height: text::LineHeight,
) -> f32 {
    let Some(line) = content.line(cursor.position.line) else {
        return 0.0;
    };
    let line_str = line.text.as_ref();
    let mut end = cursor.position.column.min(line_str.len());
    while end > 0 && !line_str.is_char_boundary(end) {
        end -= 1;
    }
    measure_text_width(&line_str[..end], font, size, line_height)
}

struct ScrollCaretIntoView {
    caret_x: f32,
    caret_y: f32,
    line_height_px: f32,
    padding: Padding,
}

impl<T> Operation<T> for ScrollCaretIntoView {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::advanced::widget::Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn operation::Scrollable,
    ) {
        let viewport_w = bounds.width;
        let viewport_h = bounds.height;
        if viewport_w <= 0.0 || viewport_h <= 0.0 {
            return;
        }

        let max_x = (content_bounds.width - viewport_w).max(0.0);
        let max_y = (content_bounds.height - viewport_h).max(0.0);

        let cur_x = translation.x.clamp(0.0, max_x);
        let cur_y = translation.y.clamp(0.0, max_y);

        let caret_left = self.padding.left + self.caret_x;
        let caret_right = caret_left + 2.0;

        let mut target_x: Option<f32> = None;
        let visible_left = cur_x + self.padding.left;
        let visible_right = cur_x + viewport_w - self.padding.right;

        if caret_left < visible_left {
            target_x = Some((caret_left - self.padding.left).clamp(0.0, max_x));
        } else if caret_right > visible_right && visible_right > visible_left {
            target_x = Some((caret_right + self.padding.right - viewport_w).clamp(0.0, max_x));
        }

        let caret_top = self.padding.top + self.caret_y;
        let caret_bottom = caret_top + self.line_height_px;

        let mut target_y: Option<f32> = None;
        let visible_top = cur_y + self.padding.top;
        let visible_bottom = cur_y + viewport_h - self.padding.bottom;

        if caret_top < visible_top {
            target_y = Some((caret_top - self.padding.top).clamp(0.0, max_y));
        } else if caret_bottom > visible_bottom && visible_bottom > visible_top {
            target_y = Some((caret_bottom + self.padding.bottom - viewport_h).clamp(0.0, max_y));
        }

        if target_x.is_some() || target_y.is_some() {
            state.scroll_to(operation::scrollable::AbsoluteOffset {
                x: target_x,
                y: target_y,
            });
        }
    }
}


impl<'a, Message: Clone + 'a> Widget<Message, Theme, iced::Renderer> for ScrollableTextEditor<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<EditorScrollState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(EditorScrollState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.inner)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.inner));
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        use iced::advanced::text::Renderer as _;

        let state = tree.state.downcast_mut::<EditorScrollState>();
        let resolved_limits = limits.width(self.width).height(self.height);
        let max_bounds = resolved_limits.max();

        let viewport_w = if max_bounds.width.is_finite() {
            max_bounds.width.max(40.0)
        } else {
            300.0
        };
        let viewport_h = if max_bounds.height.is_finite() {
            max_bounds.height.max(24.0)
        } else {
            96.0
        };

        let font = self.font.unwrap_or_else(|| renderer.default_font());
        let text_size = self.text_size.unwrap_or_else(|| renderer.default_size());

        let max_line_w =
            state.measure_max_line_width(self.content, font, text_size, self.line_height);
        let editor_width = (max_line_w + self.padding.x() + 2.0).max(viewport_w);
        let editor_min_height = (viewport_h - self.padding.y()).max(1.0);

        self.inner = self.build_inner(editor_width, editor_min_height);

        let node = self
            .inner
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &resolved_limits);

        let cursor = self.content.cursor();
        let viewport_size = Size::new(viewport_w, viewport_h);
        let cursor_changed = state.last_cursor != Some(cursor);
        let viewport_changed = state.last_viewport != Some(viewport_size);

        if cursor_changed || viewport_changed {
            state.last_cursor = Some(cursor);
            state.last_viewport = Some(viewport_size);
            let line_height_px = self.line_height.to_absolute(text_size).0;
            let caret_x =
                measure_caret_x(self.content, cursor, font, text_size, self.line_height);
            let caret_y = cursor.position.line as f32 * line_height_px;

            let mut op = ScrollCaretIntoView {
                caret_x,
                caret_y,
                line_height_px,
                padding: self.padding,
            };
            self.inner.as_widget_mut().operate(
                &mut tree.children[0],
                Layout::new(&node),
                renderer,
                &mut op,
            );
        }

        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.inner
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.inner.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.inner.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.inner.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<ScrollableTextEditor<'a, Message>> for Element<'a, Message> {
    fn from(editor: ScrollableTextEditor<'a, Message>) -> Self {
        Element::new(editor)
    }
}
