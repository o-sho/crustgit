//! 遅延生成対応のツールチップ UI コンポーネント群。

use std::borrow::Cow;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self as adv_text, Paragraph as _};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::widget::{container, text, tooltip};
use iced::{
    Background, Border, Element, Event, Length, Point, Rectangle, Size, Vector, mouse, window,
};

use super::styles::tooltip_container_style;
use crate::theme::ColorKey;

/// 標準 `iced::widget::tooltip` を用いて、軽量・遅延付きの固定アンカーツールチップを構築します。
///
/// `CursorMoved` のグローバル購読や `view()` 全体再構築を起こさずウィジェット内部で完結し、
/// 実測レイアウトサイズに基づいてビューポート内に収まる位置へ自動調整されます。
pub fn info_tooltip<'a, Message: 'a>(
    target: impl Into<Element<'a, Message>>,
    tip: impl Into<String>,
) -> Element<'a, Message> {
    tooltip(
        target,
        container(text(tip.into()).size(12))
            .padding([5, 8])
            .max_width(480)
            .style(tooltip_container_style),
        tooltip::Position::Bottom,
    )
    .gap(4)
    .delay(Duration::from_millis(300))
    .snap_within_viewport(true)
    .into()
}

/// 実際にホバーして遅延時間が経過したタイミングまでツールチップ文字列の整形・`Paragraph` 生成を
/// 遅延させる軽量ツールチップを構築します。
///
/// 仮想スクロールリストなど、画面内に多数のツールチップ付き行が存在する場面で
/// 通常時・スクロール時の不要な `container`/`text` ウィジェット生成と `Tree::diff` をゼロにします。
pub fn lazy_info_tooltip<'a, Message: 'a>(
    target: impl Into<Element<'a, Message>>,
    tip: impl Into<Cow<'a, str>>,
) -> Element<'a, Message> {
    LazyTooltip {
        target: target.into(),
        tip: tip.into(),
        delay: Duration::from_millis(300),
        gap: 4.0,
        max_width: 480.0,
    }
    .into()
}

const LAZY_TOOLTIP_PAD_X: f32 = 8.0;
const LAZY_TOOLTIP_PAD_Y: f32 = 5.0;
const LAZY_TOOLTIP_TEXT_SIZE: f32 = 12.0;

#[derive(Default)]
struct LazyTooltipState {
    hovered_at: Option<Instant>,
    is_open: bool,
    paragraph_key: Option<(String, i32)>,
    paragraph: Option<<iced::Renderer as adv_text::Renderer>::Paragraph>,
}

impl LazyTooltipState {
    fn reset(&mut self) -> bool {
        let changed = self.hovered_at.is_some() || self.is_open;
        self.hovered_at = None;
        self.is_open = false;
        self.paragraph_key = None;
        self.paragraph = None;
        changed
    }
}

struct LazyTooltip<'a, Message> {
    target: Element<'a, Message>,
    tip: Cow<'a, str>,
    delay: Duration,
    gap: f32,
    max_width: f32,
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for LazyTooltip<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<LazyTooltipState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(LazyTooltipState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.target)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.target));
    }

    fn size(&self) -> Size<Length> {
        self.target.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.target
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.target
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
        self.target.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        let state = tree.state.downcast_mut::<LazyTooltipState>();
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_))
                | Event::Mouse(mouse::Event::WheelScrolled { .. })
                | Event::Mouse(mouse::Event::CursorLeft)
        ) {
            if state.reset() {
                shell.request_redraw();
            }
            return;
        }

        let is_over = cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if is_over && !self.tip.is_empty() {
                    if !state.is_open {
                        let now = Instant::now();
                        let start = *state.hovered_at.get_or_insert(now);
                        if now.duration_since(start) >= self.delay {
                            state.is_open = true;
                            shell.request_redraw();
                        } else {
                            shell.request_redraw_at(start + self.delay);
                        }
                    }
                } else if state.reset() {
                    shell.request_redraw();
                }
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if is_over && !self.tip.is_empty() {
                    if let Some(start) = state.hovered_at
                        && !state.is_open
                    {
                        if now.duration_since(start) >= self.delay {
                            state.is_open = true;
                            shell.request_redraw();
                        } else {
                            shell.request_redraw_at(start + self.delay);
                        }
                    }
                } else if state.reset() {
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.target.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        renderer_style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.target.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            renderer_style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        let state = tree.state.downcast_mut::<LazyTooltipState>();
        if !state.is_open || self.tip.is_empty() {
            return None;
        }
        let target_bounds = layout.bounds() + translation;
        Some(overlay::Element::new(Box::new(LazyTooltipOverlay {
            state,
            tip: &self.tip,
            target_bounds,
            viewport: *viewport,
            gap: self.gap,
            max_width: self.max_width,
            default_font: {
                use iced::advanced::text::Renderer as _;
                renderer.default_font()
            },
        })))
    }
}

struct LazyTooltipOverlay<'a> {
    state: &'a mut LazyTooltipState,
    tip: &'a str,
    target_bounds: Rectangle,
    viewport: Rectangle,
    gap: f32,
    max_width: f32,
    default_font: iced::Font,
}

impl<Message> overlay::Overlay<Message, iced::Theme, iced::Renderer> for LazyTooltipOverlay<'_> {
    fn layout(&mut self, _renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let max_text_w = (self.max_width - LAZY_TOOLTIP_PAD_X * 2.0)
            .min(bounds.width - LAZY_TOOLTIP_PAD_X * 2.0 - 8.0)
            .max(40.0);
        let quantized_w = (max_text_w * 4.0).round() as i32;
        let cache_hit = self.state.paragraph.is_some()
            && self
                .state
                .paragraph_key
                .as_ref()
                .is_some_and(|(s, w)| s.as_str() == self.tip && *w == quantized_w);

        if !cache_hit {
            let shaping = if self.tip.is_ascii() {
                iced::advanced::text::Shaping::Basic
            } else {
                iced::advanced::text::Shaping::Advanced
            };
            let paragraph =
                <iced::Renderer as adv_text::Renderer>::Paragraph::with_text(adv_text::Text {
                    content: self.tip,
                    bounds: Size::new(max_text_w, f32::INFINITY),
                    size: iced::Pixels(LAZY_TOOLTIP_TEXT_SIZE),
                    line_height: adv_text::LineHeight::default(),
                    font: self.default_font,
                    align_x: adv_text::Alignment::Default,
                    align_y: iced::alignment::Vertical::Top,
                    shaping,
                    wrapping: text::Wrapping::WordOrGlyph,
                });
            self.state.paragraph = Some(paragraph);
            self.state.paragraph_key = Some((self.tip.to_string(), quantized_w));
        }

        let text_size = self
            .state
            .paragraph
            .as_ref()
            .map(|p| p.min_bounds())
            .unwrap_or(Size::ZERO);
        let box_w = text_size.width + LAZY_TOOLTIP_PAD_X * 2.0;
        let box_h = text_size.height + LAZY_TOOLTIP_PAD_Y * 2.0;

        let vp = self.viewport;
        let mut x = self.target_bounds.x + (self.target_bounds.width - box_w) * 0.5;
        let mut y = self.target_bounds.y + self.target_bounds.height + self.gap;

        if y + box_h > vp.y + vp.height {
            let above_y = self.target_bounds.y - box_h - self.gap;
            if above_y >= vp.y {
                y = above_y;
            }
        }

        let max_x = (vp.x + vp.width - box_w).max(vp.x);
        let max_y = (vp.y + vp.height - box_h).max(vp.y);
        x = x.clamp(vp.x, max_x);
        y = y.clamp(vp.y, max_y);

        layout::Node::new(Size::new(box_w, box_h)).move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
    ) {
        use iced::advanced::renderer::Renderer as _;
        use iced::advanced::text::Renderer as _;

        let Some(paragraph) = &self.state.paragraph else {
            return;
        };
        let box_bounds = layout.bounds();
        renderer.fill_quad(
            renderer::Quad {
                bounds: box_bounds,
                border: Border {
                    color: ColorKey::TooltipBorder.from_iced(theme),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            },
            Background::Color(ColorKey::TooltipBg.from_iced(theme)),
        );
        renderer.fill_paragraph(
            paragraph,
            Point::new(
                box_bounds.x + LAZY_TOOLTIP_PAD_X,
                box_bounds.y + LAZY_TOOLTIP_PAD_Y,
            ),
            ColorKey::TextPrimary.from_iced(theme),
            box_bounds,
        );
    }
}

impl<'a, Message: 'a> From<LazyTooltip<'a, Message>> for Element<'a, Message> {
    fn from(w: LazyTooltip<'a, Message>) -> Self {
        Element::new(w)
    }
}
