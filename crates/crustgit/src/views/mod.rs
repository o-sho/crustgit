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

use iced::widget::{button, container, row, text, tooltip, Container};
use crate::theme::ColorKey;
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{icons, ICON_FONT};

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
#[allow(dead_code)]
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
            radius: 2.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
}


