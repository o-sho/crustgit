//! CrustGit GUI ビューモジュール群。

// 未移行ビュー（段階的移行中）
pub mod about;
pub mod askpass;
pub mod branch_tag;
pub mod changes;
pub mod changes_data;
pub mod console;
pub mod diff_view;
pub mod logs;
pub mod logs_actions;
pub mod logs_data;
pub mod merge_view;
pub mod multiline_editor;
pub mod rename;
pub mod settings;
pub mod sparse_checkout;
pub mod stash;
pub mod submodule_diff;
pub mod submodules;
pub mod table_utils;

/// 空ツリーオブジェクトハッシュ（新規ファイルや Unborn HEAD 時の比較元）。
pub const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// 作業ツリー上のファイルを直接読み込むための特別リビジョン識別子。
pub const WORKING_TREE_REV: &str = "WORKING_TREE";

/// コンパクトな単一行 `text_input` 用の共通パディング（上下 `3.0px` / 左右 `6.0px`）。
pub const TEXT_INPUT_PADDING: [f32; 2] = [3.0, 6.0];

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::{self as adv_text, Paragraph as _};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{overlay, Clipboard, Shell};
use iced::widget::{button, column, container, row, space, text, tooltip, Container, Row};
use crate::theme::ColorKey;
use iced::{
    mouse, touch, window, Alignment, Background, Border, Color, Element, Event, Length, Point,
    Rectangle, Size, Vector,
};

use crate::fonts::{icons, ICON_FONT};

/// 未設定を示すセンチネル値（`u64::MAX` は通常の `f32` ビット列と衝突しない）。
const CURSOR_UNSET: u64 = u64::MAX;
/// 通常時の `CursorMoved` による `view()` 再構築を抑止しつつ最新カーソル座標を保持するための共有スロット。
static LAST_CURSOR_PACKED: AtomicU64 = AtomicU64::new(CURSOR_UNSET);

#[inline]
fn pack_cursor_point(p: Point) -> u64 {
    let x = p.x.to_bits() as u64;
    let y = p.y.to_bits() as u64;
    let packed = x | (y << 32);
    if packed == CURSOR_UNSET {
        packed ^ 1
    } else {
        packed
    }
}

/// 最新のマウスカーソル座標を `AtomicU64` スロットへ記録します（再描画を抑止する用途）。
#[inline]
pub fn store_last_cursor(p: Point) {
    LAST_CURSOR_PACKED.store(pack_cursor_point(p), Ordering::Relaxed);
}

/// `store_last_cursor` で記録した最新のマウスカーソル座標を読み出します。
#[inline]
pub fn load_last_cursor() -> Option<Point> {
    let packed = LAST_CURSOR_PACKED.load(Ordering::Relaxed);
    if packed == CURSOR_UNSET {
        None
    } else {
        let x = f32::from_bits(packed as u32);
        let y = f32::from_bits((packed >> 32) as u32);
        Some(Point::new(x, y))
    }
}

/// ブランチ名・タグ名用の ASCII フィルタ。
///
/// ASCII 印字可能文字（`0x21..=0x7E`、空白除く）のみを許可し、Git Ref 名で禁止されている文字
/// （`'~' | '^' | ':' | '?' | '*' | '[' | '\\'`）を除外します。
pub fn filter_ascii_ref(input: &str) -> String {
    input
        .chars()
        .filter(|&c| c.is_ascii_graphic() && !matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
        .collect()
}

/// 汎用 ASCII 用フィルタ（空白を除く ASCII 印字可能文字のみ許可）。
pub fn filter_ascii(input: &str) -> String {
    input.chars().filter(|c| c.is_ascii_graphic()).collect()
}

/// 数値専用フィルタ（ASCII 数字のみ許可）。
pub fn filter_ascii_digits(input: &str) -> String {
    input.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// コンテキストメニュー用のアイコン付きメニュー項目ボタンを生成します（`docs/ui.md` 0.5節準拠）。
///
/// 左端に `22.0px` の固定アイコン枠を確保し、`4.0px` のスペーシングからラベルを左寄せ描画します。
pub fn icon_menu_button<'a, Message: Clone + 'a>(
    icon: char,
    label: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let icon_box = container(text(icon.to_string()).font(ICON_FONT).size(13))
        .width(22.0)
        .center_x(22.0);
    let label_text = text(label.into()).size(13);

    button(
        row![icon_box, label_text]
            .spacing(4)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .width(Length::Fill)
    .padding([4, 8])
    .style(|theme, status| {
        let bg = match status {
            button::Status::Hovered | button::Status::Pressed => {
                Some(Background::Color(ColorKey::MenuHoverBg.from_iced(theme)))
            }
            _ => None,
        };
        button::Style {
            background: bg,
            text_color: ColorKey::TextPrimary.from_iced(theme),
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

/// 警告・エラー・ステータス用の角丸バッジコンテナを生成します（`docs/ui.md` 0.4節準拠）。
pub fn badge_container<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    bg: Color,
) -> Container<'a, Message> {
    container(content)
        .padding([2, 6])
        .style(move |theme| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            text_color: Some(ColorKey::TextOnBadge.from_iced(theme)),
            ..Default::default()
        })
}

/// Ahead / Behind 件数を表示する角丸バッジを生成します（`branch_tag.rs` 準拠）。
///
/// 両方とも `0` の場合は `None` を返します。
pub fn ahead_behind_badge<'a, Message: 'a>(
    ahead: usize,
    behind: usize,
) -> Option<Element<'a, Message>> {
    if ahead == 0 && behind == 0 {
        return None;
    }
    let mut s = String::new();
    use std::fmt::Write;
    if ahead > 0 {
        let _ = write!(s, "↑ {ahead}");
    }
    if behind > 0 {
        if !s.is_empty() {
            s.push(' ');
        }
        let _ = write!(s, "↓ {behind}");
    }
    Some(
        badge_container(
            text(s).size(11),
            crate::theme::color(crate::theme::current_resolved_theme(), ColorKey::BadgeInfoBg),
        )
        .into(),
    )
}

/// カード・モーダル用の枠線付きコンテナスタイルを返します。
#[allow(dead_code)]
pub fn card_container_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::SurfaceCardBg.from_iced(theme))),
        border: Border {
            color: ColorKey::SurfaceCardBorder.from_iced(theme),
            width: 1.0,
            radius: 6.0.into(),
        },
        ..Default::default()
    }
}

/// パネル領域用の枠線付きコンテナスタイルを返します。
#[allow(dead_code)]
pub fn panel_container_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::SurfacePanelBg.from_iced(theme))),
        border: Border {
            color: ColorKey::SurfacePanelBorder.from_iced(theme),
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

/// コンテキストメニュー用の枠線付きコンテナスタイルを返します。
#[allow(dead_code)]
pub fn menu_container_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::MenuBg.from_iced(theme))),
        border: Border {
            color: ColorKey::MenuBorder.from_iced(theme),
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

/// ツールチップ用の枠線付きコンテナスタイルを返します。
#[allow(dead_code)]
pub fn tooltip_container_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::TooltipBg.from_iced(theme))),
        border: Border {
            color: ColorKey::TooltipBorder.from_iced(theme),
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

/// モーダル背面オーバーレイの半透明スタイルを返します。
#[allow(dead_code)]
pub fn overlay_backdrop_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::OverlayBackdrop.from_iced(theme))),
        ..Default::default()
    }
}

/// スプリッターハンドルのコンテナスタイルを返します。
#[allow(dead_code)]
pub fn splitter_handle_style(theme: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ColorKey::SplitterHandle.from_iced(theme))),
        border: Border {
            radius: 1.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// アイコンフォント（`CONTENT_COPY`）のみのクリップボードコピーボタン（ツールチップ付き）を生成します。
pub fn copy_icon_button<'a, Message: Clone + 'a>(
    tooltip_label: &'a str,
    on_press: Message,
) -> Element<'a, Message> {
    let btn = button(
        text(icons::CONTENT_COPY.to_string())
            .font(ICON_FONT)
            .size(14),
    )
    .padding([5, 10])
    .style(button::secondary)
    .on_press(on_press);

    tooltip(
        btn,
        container(text(tooltip_label).size(12))
            .padding([4, 8])
            .style(tooltip_container_style),
        tooltip::Position::Top,
    )
    .into()
}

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
    .delay(std::time::Duration::from_millis(300))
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

/// メッセージモーダルの重要度レベル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalSeverity {
    /// 通常情報（タイトル色: `TextPrimary`、コピーボタン非表示）。
    Info,
    /// 警告（タイトル色: `TextWarning`）。
    Warning,
    /// エラー（タイトル色: `TextError`）。
    Error,
}

/// モーダルフッター左端に配置するコピーボタンの設定。
pub struct ModalCopy<'a, Message> {
    pub tooltip_label: &'a str,
    pub on_press: Message,
}

/// 子ウィジェットが捕捉しなかったマウス／タッチイベントをすべて吸収し、背面への貫通を遮断するラッパーウィジェット。
struct ModalBlocker<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
}

impl<'a, Message> ModalBlocker<'a, Message> {
    fn new(content: impl Into<Element<'a, Message>>, on_press: Option<Message>) -> Self {
        Self {
            content: content.into(),
            on_press,
        }
    }
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for ModalBlocker<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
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
        self.content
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );

        if shell.is_event_captured() || !cursor.is_over(layout.bounds()) {
            return;
        }

        if let Some(msg) = self.on_press.as_ref()
            && matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                    | Event::Touch(touch::Event::FingerPressed { .. })
            )
        {
            shell.publish(msg.clone());
        }

        if matches!(event, Event::Mouse(_) | Event::Touch(_)) {
            shell.capture_event();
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
        let inner = self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        );

        if inner != mouse::Interaction::None {
            inner
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Idle
        } else {
            mouse::Interaction::None
        }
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
        self.content.as_widget().draw(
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
    ) -> Option<iced::advanced::overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<ModalBlocker<'a, Message>> for Element<'a, Message> {
    fn from(blocker: ModalBlocker<'a, Message>) -> Self {
        Element::new(blocker)
    }
}

/// モーダルコンテンツを半透明オーバーレイで中央配置し、背面へのマウス／タッチイベント（押下・解放・スクロール・移動）およびカーソル形状変化の貫通を遮断します。
pub fn modal_backdrop<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    _noop: Message,
) -> Element<'a, Message> {
    ModalBlocker::new(
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(overlay_backdrop_style),
        None,
    )
    .into()
}

/// `modal_backdrop` と同様に背面へのイベント貫通を完全に遮断しつつ、背景（コンテンツ外側）の左クリックで `on_backdrop_press` を発行します。
pub fn modal_backdrop_on_press<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_backdrop_press: Message,
) -> Element<'a, Message> {
    let inner = ModalBlocker::new(content, None);
    ModalBlocker::new(
        container(inner)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(overlay_backdrop_style),
        Some(on_backdrop_press),
    )
    .into()
}

/// 共通スタイル（タイトル色・コピーボタン・右寄せアクション行・背面イベント遮断）を備えたメッセージモーダルを構築します。
pub fn message_modal<'a, Message: Clone + 'a>(
    severity: ModalSeverity,
    title: impl Into<String>,
    body: impl Into<Element<'a, Message>>,
    width: f32,
    copy: Option<ModalCopy<'a, Message>>,
    actions: Vec<Element<'a, Message>>,
    noop: Message,
) -> Element<'a, Message> {
    let title_color_key = match severity {
        ModalSeverity::Info => ColorKey::TextPrimary,
        ModalSeverity::Warning => ColorKey::TextWarning,
        ModalSeverity::Error => ColorKey::TextError,
    };
    let title_widget = text(title.into()).size(16).style(move |theme| text::Style {
        color: Some(title_color_key.from_iced(theme)),
    });

    let mut footer = Row::new().spacing(8).align_y(Alignment::Center);
    if severity != ModalSeverity::Info
        && let Some(cp) = copy {
            footer = footer.push(copy_icon_button(cp.tooltip_label, cp.on_press));
        }
    footer = footer.push(space::horizontal());
    if !actions.is_empty() {
        footer = footer.push(
            Row::with_children(actions)
                .spacing(8)
                .align_y(Alignment::Center),
        );
    }

    let card = container(
        column![title_widget, body.into(), footer]
            .spacing(12)
            .width(width),
    )
    .padding(16)
    .style(card_container_style);

    modal_backdrop(card, noop)
}

/// フラットボタンの共通スタイルを返します。
#[allow(dead_code)]
pub fn flat_button_style(theme: &iced::Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (
            ColorKey::FlatButtonBg.from_iced(theme),
            ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Hovered => (
            ColorKey::FlatButtonHoverBg.from_iced(theme),
            ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Pressed => (
            ColorKey::FlatButtonPressedBg.from_iced(theme),
            ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Disabled => (
            ColorKey::FlatButtonDisabledBg.from_iced(theme),
            ColorKey::TextDisabled.from_iced(theme),
        ),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            radius: 4.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// テーブル行用の共通ボタンスタイル（選択中 > ホバー中 > 偶数行ゼブラ > 奇数行透明）。
#[allow(dead_code)]
pub fn table_row_button_style(
    theme: &iced::Theme,
    status: button::Status,
    selected: bool,
    is_even: bool,
) -> button::Style {
    let bg = if selected {
        ColorKey::RowSelectedBg.from_iced(theme)
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        ColorKey::TableRowHoverBg.from_iced(theme)
    } else if is_even {
        ColorKey::TableRowAltBg.from_iced(theme)
    } else {
        Color::TRANSPARENT
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: ColorKey::TextPrimary.from_iced(theme),
        border: Border {
            radius: 0.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// 固定行高リスト向けの仮想スクロール描画範囲 `(start, end, top_spacer, bottom_spacer)` を算出します。
#[allow(dead_code)]
pub fn compute_fixed_virtual_window(
    total_items: usize,
    row_height: f32,
    scroll_offset: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize, f32, f32) {
    if total_items == 0 || row_height <= 0.0 {
        return (0, 0, 0.0, 0.0);
    }
    let first_visible = (scroll_offset.max(0.0) / row_height).floor() as usize;
    let visible_count = (viewport_height.max(0.0) / row_height).ceil() as usize + 1;
    let start = first_visible.saturating_sub(overscan).min(total_items);
    let end = (first_visible + visible_count + overscan).min(total_items);
    let top_spacer = start as f32 * row_height;
    let bottom_spacer = (total_items - end) as f32 * row_height;
    (start, end, top_spacer, bottom_spacer)
}

/// 可変行高さに対応した仮想スクロールの描画範囲 `(start, end, top_spacer, bottom_spacer)` を算出します。
#[allow(dead_code)]
pub fn compute_virtual_window_variable<F>(
    row_count: usize,
    scroll_offset_y: f32,
    viewport_height: f32,
    overscan: usize,
    row_height: F,
) -> (usize, usize, f32, f32)
where
    F: Fn(usize) -> f32,
{
    if row_count == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let vp_h = viewport_height.max(1.0);
    let offset = scroll_offset_y.max(0.0);
    let view_bottom = offset + vp_h;

    let mut y = 0.0_f32;
    let mut first_visible = row_count;
    let mut last_visible = row_count;

    for i in 0..row_count {
        let h = row_height(i);
        let next_y = y + h;
        if first_visible == row_count && next_y > offset {
            first_visible = i;
        }
        if next_y >= view_bottom {
            last_visible = i + 1;
            break;
        }
        y = next_y;
    }

    if first_visible == row_count {
        first_visible = row_count.saturating_sub(1);
    }
    let start = first_visible.saturating_sub(overscan);
    let end = (last_visible + overscan).min(row_count);

    let top_spacer: f32 = (0..start).map(&row_height).sum();
    let bottom_spacer: f32 = (end..row_count).map(&row_height).sum();

    (start, end, top_spacer, bottom_spacer)
}

/// 事前計算済みの累積 Y 座標配列 `row_offsets`（長さ `row_count + 1`、`row_offsets[0] == 0.0`）から
/// 仮想スクロールの描画範囲 `(start, end, top_spacer, bottom_spacer)` を `O(log N)` で算出します。
#[allow(dead_code)]
pub fn compute_virtual_window_from_offsets(
    row_offsets: &[f32],
    scroll_offset_y: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize, f32, f32) {
    let row_count = row_offsets.len().saturating_sub(1);
    if row_count == 0 {
        return (0, 0, 0.0, 0.0);
    }
    let vp_h = viewport_height.max(1.0);
    let offset = scroll_offset_y.max(0.0);
    let view_bottom = offset + vp_h;

    let next_ys = &row_offsets[1..];
    let first_visible = next_ys
        .partition_point(|&next_y| next_y <= offset)
        .min(row_count - 1);
    let last_visible = (next_ys.partition_point(|&next_y| next_y < view_bottom) + 1).min(row_count);

    let start = first_visible.saturating_sub(overscan);
    let end = (last_visible + overscan).min(row_count);

    let total_height = row_offsets[row_count];
    let top_spacer = row_offsets[start];
    let bottom_spacer = (total_height - row_offsets[end]).max(0.0);

    (start, end, top_spacer, bottom_spacer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_fixed_virtual_window_basic_and_edges() {
        assert_eq!(compute_fixed_virtual_window(0, 26.0, 0.0, 200.0, 3), (0, 0, 0.0, 0.0));
        assert_eq!(compute_fixed_virtual_window(10, 0.0, 0.0, 200.0, 3), (0, 0, 0.0, 0.0));

        // 100 items, row_height = 20, scroll = 0, vp = 100 (visible=6), overscan = 2 -> (0, 8)
        let (s0, e0, top0, bot0) = compute_fixed_virtual_window(100, 20.0, 0.0, 100.0, 2);
        assert_eq!((s0, e0), (0, 8));
        assert!((top0 - 0.0).abs() < 1e-4);
        assert!((bot0 - 92.0 * 20.0).abs() < 1e-4);

        // scroll = 200 (first_visible = 10), vp = 100 (visible=6), overscan = 2 -> (8, 18)
        let (s1, e1, top1, bot1) = compute_fixed_virtual_window(100, 20.0, 200.0, 100.0, 2);
        assert_eq!((s1, e1), (8, 18));
        assert!((top1 - 8.0 * 20.0).abs() < 1e-4);
        assert!((bot1 - 82.0 * 20.0).abs() < 1e-4);
    }

    #[test]
    fn test_compute_virtual_window_variable_mixed_heights() {
        // 0: header(28), 1..=3: item(24*3=72), 4: header(28), 5..=7: item(24*3=72) -> total=200
        let heights = [28.0, 24.0, 24.0, 24.0, 28.0, 24.0, 24.0, 24.0];
        let (s0, e0, top0, bot0) =
            compute_virtual_window_variable(heights.len(), 0.0, 60.0, 1, |i| heights[i]);
        assert_eq!(s0, 0);
        assert_eq!(e0, 4); // visible 0..3 (28+24+24=76 >= 60), + overscan 1 => 4
        assert_eq!(top0, 0.0);
        assert_eq!(bot0, 28.0 + 24.0 * 3.0);

        // offset = 40.0 (inside row 1: 28..52), vp = 60.0 (bottom = 100.0 => row 3 ends at 100.0)
        let (s1, e1, top1, bot1) =
            compute_virtual_window_variable(heights.len(), 40.0, 60.0, 1, |i| heights[i]);
        assert_eq!(s1, 0); // first_visible=1, -1 => 0
        assert_eq!(e1, 5); // last_visible=4, +1 => 5
        assert_eq!(top1, 0.0);
        assert_eq!(bot1, 24.0 * 3.0);

        // offset = 100.0 (starts right at row 4 header), vp = 50.0 (bottom = 150.0)
        // y=100: row4(128), row5(152 >= 150) => last_visible = 6, overscan=0 => e2=6
        let (s2, e2, top2, bot2) =
            compute_virtual_window_variable(heights.len(), 100.0, 50.0, 0, |i| heights[i]);
        assert_eq!(s2, 4);
        assert_eq!(top2, 100.0);
        assert_eq!(e2, 6);
        assert_eq!(bot2, 48.0);
    }

    #[test]
    fn test_compute_virtual_window_from_offsets_matches_variable() {
        // 空配列 / 1要素配列（row_count == 0）
        assert_eq!(
            compute_virtual_window_from_offsets(&[], 0.0, 100.0, 2),
            compute_virtual_window_variable(0, 0.0, 100.0, 2, |_| 24.0)
        );
        assert_eq!(
            compute_virtual_window_from_offsets(&[0.0], 20.0, 100.0, 2),
            compute_virtual_window_variable(0, 20.0, 100.0, 2, |_| 24.0)
        );

        // 混在高さ
        let heights = [28.0, 24.0, 24.0, 32.0, 28.0, 24.0, 18.0, 24.0, 28.0, 24.0];
        let mut offsets = Vec::with_capacity(heights.len() + 1);
        let mut acc = 0.0_f32;
        offsets.push(acc);
        for &h in &heights {
            acc += h;
            offsets.push(acc);
        }

        let scroll_offsets = [-10.0, 0.0, 27.5, 28.0, 40.0, 100.0, 150.0, 240.0, 500.0];
        let viewports = [0.0, 1.0, 20.0, 50.0, 60.0, 120.0, 400.0];
        let overscans = [0, 1, 3, 20];

        for &scroll_y in &scroll_offsets {
            for &vp_h in &viewports {
                for &overscan in &overscans {
                    let expected = compute_virtual_window_variable(
                        heights.len(),
                        scroll_y,
                        vp_h,
                        overscan,
                        |i| heights[i],
                    );
                    let actual =
                        compute_virtual_window_from_offsets(&offsets, scroll_y, vp_h, overscan);
                    assert_eq!(
                        actual.0, expected.0,
                        "start mismatch: scroll={scroll_y}, vp={vp_h}, overscan={overscan}"
                    );
                    assert_eq!(
                        actual.1, expected.1,
                        "end mismatch: scroll={scroll_y}, vp={vp_h}, overscan={overscan}"
                    );
                    assert!(
                        (actual.2 - expected.2).abs() < 1e-4,
                        "top_spacer mismatch: actual={}, expected={}",
                        actual.2,
                        expected.2
                    );
                    assert!(
                        (actual.3 - expected.3).abs() < 1e-4,
                        "bottom_spacer mismatch: actual={}, expected={}",
                        actual.3,
                        expected.3
                    );
                }
            }
        }
    }
}


