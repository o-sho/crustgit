//! 共通ボタンスタイル・コンテナスタイル・バッジ・メニュー項目ヘルパー群。

use iced::widget::{button, container, row, text, tooltip, Container};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{icons, ICON_FONT};
use crate::theme::ColorKey;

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
