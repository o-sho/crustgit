//! モーダル背面イベント遮断ラッパーおよび共通メッセージモーダル UI コンポーネント群。

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::widget::{column, container, space, text, Row};
use iced::{mouse, touch, Alignment, Element, Event, Length, Rectangle, Size, Vector};

use super::styles::{card_container_style, copy_icon_button, overlay_backdrop_style};
use crate::theme::ColorKey;

/// メッセージモーダルの重要度レベル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalSeverity {
    /// 通常情報（タイトル色: `TextPrimary`、コピーボタン非表示）。
    Info,
    /// 成功（タイトル色: `TextSuccess`）。
    Success,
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
        ModalSeverity::Success => ColorKey::TextSuccess,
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

/// 重い非同期 Git 操作の実行中に画面操作を遮断しつつ待機状態を静的に表示するオーバーレイ。
#[allow(dead_code)]
pub fn busy_overlay<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    noop: Message,
) -> Element<'a, Message> {
    let badge = container(text(label.into()).size(13))
        .padding([10, 18])
        .style(card_container_style);

    modal_backdrop(badge, noop)
}
