//! 内蔵簡易 Merge ビューアの UI 描画・サブコンポーネント・テーマカラーキャッシュ。

use iced::widget::{
    Column, Space, button, column, container, row, scrollable, space, stack, text, text_editor,
    tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::encoding::LineEnding;
use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::views::badge_container;
use crate::views::components::table_utils::cached_text;

use super::{
    CONFLICT_HEADER_HEIGHT, CONFLICT_MANUAL_EDITOR_HEIGHT, CONFLICT_SECTION_TITLE_HEIGHT,
    ConflictResolution, ConflictResolutionKind, MergeChunk, MergeViewApp, MergeVisualItem, Message,
    NORMAL_LINE_HEIGHT, SanitizedLineOverrides,
};

/// 競合カード全体の描画高さを確定値として算出します。
pub(super) fn compute_conflict_card_height(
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

impl MergeViewApp {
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
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Merge").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(&self.rel_path).size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderPath
            )),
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
                text(&self.encoding_badge)
                    .font(crate::fonts::mono_font())
                    .size(11.5),
                badge_bg,
            ));
        }

        let counter_bg = if unresolved_count == 0 && total_conflicts > 0 {
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeSuccessBg)
        } else {
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg)
        };
        let counter_badge = badge_container(
            text(format!(
                "Unresolved: {unresolved_count} / {total_conflicts}"
            ))
            .size(12),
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
            header_right = header_right.push(tooltip(
                button(text(tr(self.lang, TextKey::ReloadWithZdiff3)).size(12))
                    .padding([4, 8])
                    .on_press(Message::RequestReloadZdiff3),
                container(text(tr(self.lang, TextKey::ReloadZdiff3Tooltip)).size(12))
                    .padding([6, 8])
                    .style(|theme| container::Style {
                        background: Some(Background::Color(
                            crate::theme::ColorKey::TooltipBg.from_iced(theme),
                        )),
                        border: Border {
                            width: 1.0,
                            color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
                tooltip::Position::Bottom,
            ));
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
                background: Some(Background::Color(
                    crate::theme::ColorKey::SurfacePanelBg.from_iced(theme),
                )),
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
        let mut save_btn =
            button(text(tr(self.lang, TextKey::SaveAndStage)).size(13)).padding([6, 14]);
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
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfacePanelBg.from_iced(theme),
            )),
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
                    crate::theme::color(
                        crate::theme::current_resolved_theme(),
                        crate::theme::ColorKey::BadgeWarningBg,
                    ),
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
            return container(text(err).size(13).color(crate::theme::color(
                crate::theme::current_resolved_theme(),
                crate::theme::ColorKey::TextError,
            )))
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

        let mut elements: Vec<Element<'_, Message>> =
            Vec::with_capacity(end.saturating_sub(start) + 2);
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
                        && let Some(line_text) = lines.get(line_idx)
                    {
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
                tr(self.lang, TextKey::OperationFailedTitle),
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
                        crate::views::components::multiline_editor::scrollable_text_editor(
                            editor_content,
                        )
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
            let ours_title = display_cache
                .map(|c| c.ours_title.as_str())
                .unwrap_or("Ours");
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
pub(super) fn sanitize_display_line(line: &str) -> std::borrow::Cow<'_, str> {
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
pub(super) fn compute_visible_line_range(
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
