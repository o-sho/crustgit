//! Sparse Checkout ビューの UI 描画（Elm `view`）ロジック。

use std::sync::OnceLock;

use iced::widget::{
    Space, button, checkbox, column, container, radio, row, rule, scrollable, space, text,
    text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::theme::{ColorKey, color as theme_color, current_resolved_theme};
use crate::views::{badge_container, compute_fixed_virtual_window};

use super::{
    CheckState, FlatTreeRow, INDENT_WIDTH, Message, ROW_HEIGHT, SparseCheckoutView,
    VIRTUAL_SCROLL_OVERSCAN,
};

/// アイコン文字を一度だけ `&'static str` 化して再利用する（毎フレームの `to_string()` を回避）。
fn cached_icon_str(slot: &'static OnceLock<String>, ch: char) -> &'static str {
    slot.get_or_init(|| ch.to_string()).as_str()
}

pub(super) fn icon_caret_down() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::CARET_DOWN)
}

pub(super) fn icon_caret_right() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::CARET_RIGHT)
}

pub(super) fn icon_folder_open() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FOLDER_OPEN)
}

pub(super) fn icon_folder() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FOLDER)
}

pub(super) fn icon_file() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FILE)
}

/// 行描画で使用する解決済みテーマカラー一式。
#[derive(Debug, Clone, Copy)]
struct RowColors {
    folder_icon: Color,
    text_primary: Color,
    text_muted: Color,
    text_renamed: Color,
}

impl RowColors {
    fn from_theme(resolved: crate::theme::ResolvedTheme) -> Self {
        Self {
            folder_icon: theme_color(resolved, ColorKey::TextWarning),
            text_primary: theme_color(resolved, ColorKey::TextPrimary),
            text_muted: theme_color(resolved, ColorKey::TextMuted),
            text_renamed: theme_color(resolved, ColorKey::GitRenamed),
        }
    }
}

impl SparseCheckoutView {
    /// フラットキャッシュ 1 行分を UI 要素へ変換する。
    fn render_flat_row<'a>(
        row_data: &'a FlatTreeRow,
        is_cone: bool,
        colors: &RowColors,
    ) -> Element<'a, Message> {
        let mut row_items: Vec<Element<'a, Message>> = Vec::with_capacity(5);
        if row_data.depth > 0 {
            row_items.push(
                Space::new()
                    .width((row_data.depth as f32) * INDENT_WIDTH)
                    .into(),
            );
        }

        if row_data.is_dir {
            let arrow = if row_data.is_expanded {
                icon_caret_down()
            } else {
                icon_caret_right()
            };
            let path_for_expand = row_data.full_path.clone();
            row_items.push(
                button(
                    container(text(arrow).font(ICON_FONT).size(11))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                )
                .width(Length::Fixed(22.0))
                .padding([2, 0])
                .style(|theme, status| button::Style {
                    background: if matches!(status, button::Status::Hovered) {
                        Some(Background::Color(
                            ColorKey::FlatButtonHoverBg.from_iced(theme),
                        ))
                    } else {
                        None
                    },
                    text_color: ColorKey::TextSecondary.from_iced(theme),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .on_press(Message::ToggleExpand(path_for_expand))
                .into(),
            );

            let is_indeterminate = row_data.check_state == CheckState::Indeterminate;
            let checked_bool = row_data.check_state == CheckState::Checked || is_indeterminate;
            let next_checked = if is_indeterminate {
                true
            } else {
                !checked_bool
            };
            let path_for_check = row_data.full_path.clone();
            let mut chk = checkbox(checked_bool)
                .size(15)
                .on_toggle(move |_| Message::ToggleCheck(path_for_check.clone(), next_checked));
            if is_indeterminate {
                chk = chk.icon(iced::widget::checkbox::Icon {
                    font: ICON_FONT,
                    code_point: icons::MINUS,
                    size: Some(iced::Pixels(12.0)),
                    line_height: iced::widget::text::LineHeight::Relative(1.0),
                    shaping: iced::widget::text::Shaping::Basic,
                });
            }
            row_items.push(chk.into());

            let folder_icon = if row_data.is_expanded {
                icon_folder_open()
            } else {
                icon_folder()
            };
            row_items.push(
                text(folder_icon)
                    .font(ICON_FONT)
                    .size(14)
                    .color(colors.folder_icon)
                    .into(),
            );
            let name_color = if is_indeterminate {
                colors.text_renamed
            } else {
                colors.text_primary
            };
            row_items.push(
                text(&row_data.display_name)
                    .size(13)
                    .color(name_color)
                    .into(),
            );
        } else {
            row_items.push(Space::new().width(22.0).into());
            if is_cone {
                row_items.push(
                    text(icon_file())
                        .font(ICON_FONT)
                        .size(13)
                        .color(colors.text_muted)
                        .into(),
                );
                let color = if row_data.parent_checked {
                    colors.text_primary
                } else {
                    colors.text_muted
                };
                row_items.push(text(&row_data.display_name).size(13).color(color).into());
            } else {
                let path_for_check = row_data.full_path.clone();
                row_items.push(
                    checkbox(row_data.check_state == CheckState::Checked)
                        .size(15)
                        .on_toggle(move |v| Message::ToggleCheck(path_for_check.clone(), v))
                        .into(),
                );
                row_items.push(
                    text(icon_file())
                        .font(ICON_FONT)
                        .size(13)
                        .color(colors.text_muted)
                        .into(),
                );
                row_items.push(text(&row_data.display_name).size(13).into());
            }
        }

        container(
            row(row_items)
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .padding([0, 4])
        .width(Length::Fill)
        .height(Length::Fixed(ROW_HEIGHT))
        .center_y(Length::Fixed(ROW_HEIGHT))
        .into()
    }

    pub(super) fn view(&self) -> Element<'_, Message> {
        let resolved_theme = current_resolved_theme();
        let row_colors = RowColors::from_theme(resolved_theme);
        let is_busy = self.is_loading || self.is_dispatching;

        let (status_text, status_bg) = if !self.enabled {
            (
                "Disabled",
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg),
            )
        } else if self.repo_is_cone {
            (
                "Enabled (Cone)",
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeSuccessBg),
            )
        } else {
            (
                "Enabled (Non-cone)",
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
            )
        };

        let mut refresh_btn =
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(13)).padding([4, 8]);
        if !is_busy {
            refresh_btn = refresh_btn.on_press(Message::Refresh);
        }

        let header_row = row![
            text(icons::SPARSE_CHECKOUT.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Sparse Checkout").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(self.working_dir.display().to_string())
                .size(13)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderPath
                )),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let status_row = row![
            text("Status:").size(13),
            badge_container(
                text(status_text).size(12).color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextOnBadge
                )),
                status_bg
            ),
            space::horizontal(),
            refresh_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mode_row = row![
            text("Mode:").size(13),
            radio(
                tr(self.lang, TextKey::SparseConeModeLabel),
                true,
                Some(self.is_cone),
                Message::ModeChanged,
            )
            .size(15)
            .text_size(13),
            radio(
                tr(self.lang, TextKey::SparseNonConeModeLabel),
                false,
                Some(self.is_cone),
                Message::ModeChanged,
            )
            .size(15)
            .text_size(13),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let filter_row = row![
            text("Filter:").size(13),
            text_input("Filter paths...", &self.filter_text)
                .on_input(Message::FilterChanged)
                .size(13)
                .padding([4, 8])
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut top_col = column![header_row, status_row, mode_row, filter_row].spacing(8);

        if self.has_custom_patterns {
            top_col = top_col.push(
                badge_container(
                    text(tr(self.lang, TextKey::SparseCustomPatternsWarning))
                        .size(12)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextOnBadge,
                        )),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .width(Length::Fill),
            );
        }

        if let Some(err) = &self.error_message {
            top_col = top_col.push(
                badge_container(
                    text(err).size(12).color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextOnBadge,
                    )),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }

        let center_elem: Element<'_, Message> = if self.is_loading {
            container(text(tr(self.lang, TextKey::LoadingLabel)).size(13).color(
                crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            ))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if self.nodes.is_empty() {
            container(
                text(tr(self.lang, TextKey::SparseEmptyTree))
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextMuted,
                    )),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if self.cached_rows.is_empty() {
            container(
                text(tr(self.lang, TextKey::SparseEmptyTree))
                    .size(13)
                    .color(row_colors.text_muted),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            let vp_h = self.viewport_height.max(100.0);
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                self.cached_rows.len(),
                ROW_HEIGHT,
                self.scroll_offset_y,
                vp_h,
                VIRTUAL_SCROLL_OVERSCAN,
            );

            let mut items: Vec<Element<'_, Message>> = Vec::with_capacity((end - start) + 2);
            // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾をまたいだ際の子インデックスズレを防ぐ。
            items.push(Space::new().height(top_spacer).into());
            for row_data in &self.cached_rows[start..end] {
                items.push(Self::render_flat_row(row_data, self.is_cone, &row_colors));
            }
            items.push(Space::new().height(bottom_spacer).into());

            scrollable(column(items).spacing(0).width(Length::Fill))
                .id(self.scroll_id.clone())
                .on_scroll(Message::ListScrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let selected_count = self.selected_count;
        let mut disable_btn =
            button(text(tr(self.lang, TextKey::DisableButton)).size(13)).padding([6, 14]);
        if !is_busy && self.enabled {
            disable_btn = disable_btn.on_press(Message::Disable);
        }
        let mut apply_btn =
            button(text(tr(self.lang, TextKey::ApplyButton)).size(13)).padding([6, 14]);
        if !is_busy {
            apply_btn = apply_btn.on_press(Message::Apply);
        }
        let close_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(13))
            .padding([6, 14])
            .on_press(Message::Close);

        let footer = row![
            text(format!("{selected_count} paths selected")).size(13),
            space::horizontal(),
            disable_btn,
            apply_btn,
            close_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let content = column![
            top_col,
            rule::horizontal(1),
            center_elem,
            rule::horizontal(1),
            footer,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}
