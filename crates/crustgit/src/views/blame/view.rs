//! 内蔵 Blame 画面の UI 描画（3 層固定レイアウト・仮想スクロール・ツールチップ・右クリックメニュー）。

use std::collections::{HashMap, HashSet};

use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, rule, scrollable, stack, text,
    text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, mouse};

use crate::encoding::LineEnding;
use crate::fonts::{ICON_FONT, icons, mono_font};
use crate::i18n::{TextKey, tr};
use crate::theme::ColorKey;
use crate::views::components::styles::icon_menu_button;
use crate::views::components::tooltip::lazy_info_tooltip;
use crate::views::components::virtual_scroll::compute_fixed_virtual_window;

use super::{
    BlameCommitMeta, BlameContextMenuState, BlameLine, BlameViewApp, Message, ROW_HEIGHT, ViewState,
};

const OVERSCAN_ROWS: usize = 8;
const HEAT_BAR_WIDTH: f32 = 4.0;
const HASH_COL_WIDTH: f32 = 68.0;
const LINE_NO_COL_WIDTH: f32 = 54.0;
const CODE_CHAR_WIDTH: f32 = 7.4;

impl BlameViewApp {
    /// 3 層固定レイアウト（上部ツールバー＋検索バー / 中央仮想スクロール一覧 / 下部フッター）を描画します。
    pub fn view(&self) -> Element<'_, Message> {
        let header = self.view_header();
        let body = self.view_body();
        let footer = self.view_footer();

        let base = column![header, body, footer]
            .width(Length::Fill)
            .height(Length::Fill);

        if let Some(menu) = &self.context_menu {
            stack![base, self.view_context_menu(menu)].into()
        } else {
            base.into()
        }
    }

    fn view_header(&self) -> Element<'_, Message> {
        let back_btn = button(text(icons::ARROW_LEFT).font(ICON_FONT).size(13))
            .padding([3, 8])
            .on_press_maybe((!self.back_stack.is_empty()).then_some(Message::GoBack));
        let forward_btn = button(text(icons::ARROW_RIGHT).font(ICON_FONT).size(13))
            .padding([3, 8])
            .on_press_maybe((!self.forward_stack.is_empty()).then_some(Message::GoForward));
        let reload_btn = button(text(icons::REFRESH).font(ICON_FONT).size(13))
            .padding([3, 8])
            .on_press(Message::Reload);

        let rev_label = self
            .rev
            .as_deref()
            .map(|r| r.chars().take(7).collect::<String>())
            .unwrap_or_else(|| "Working Tree".to_string());
        let title_text = text(format!("{} @ {}", self.rel_path, rev_label))
            .size(13)
            .font(mono_font())
            .width(Length::Fill);

        let mut toolbar = row![back_btn, forward_btn, reload_btn, title_text]
            .spacing(6)
            .align_y(Alignment::Center);

        if let ViewState::Ready { format, .. } = &self.state {
            let enc = format.encoding.name();
            let eol = match format.line_ending {
                LineEnding::Lf => "LF",
                LineEnding::CrLf => "CRLF",
                LineEnding::Mixed => "MIXED",
                LineEnding::None => "-",
            };
            let badge_style = |theme: &iced::Theme| container::Style {
                background: Some(Background::Color(ColorKey::BadgeNeutralBg.from_iced(theme))),
                border: Border {
                    radius: 3.0.into(),
                    ..Default::default()
                },
                ..Default::default()
            };
            toolbar = toolbar.push(
                container(text(enc).size(11))
                    .padding([2, 6])
                    .style(badge_style),
            );
            toolbar = toolbar.push(
                container(text(eol).size(11))
                    .padding([2, 6])
                    .style(badge_style),
            );
        }

        let match_count = self.find.match_lines.len();
        let count_text = if self.find.query.trim().is_empty() {
            String::new()
        } else if match_count == 0 {
            "0 / 0".to_string()
        } else {
            format!("{} / {}", self.find.active_cursor + 1, match_count)
        };

        let find_input = text_input(
            tr(self.lang, TextKey::BlameSearchPlaceholder),
            &self.find.query,
        )
        .id(self.find_input_id.clone())
        .on_input(Message::FindQueryChanged)
        .on_submit(Message::FindSubmit)
        .size(12)
        .padding([3, 6])
        .width(Length::Fill);

        let prev_btn = button(text("▲").size(10))
            .padding([3, 7])
            .on_press_maybe((match_count > 0).then_some(Message::FindPrev));
        let next_btn = button(text("▼").size(10))
            .padding([3, 7])
            .on_press_maybe((match_count > 0).then_some(Message::FindNext));
        let clear_btn = button(text("×").size(12))
            .padding([2, 7])
            .on_press_maybe((!self.find.query.is_empty()).then_some(Message::FindClear));

        let find_bar = row![
            text(tr(self.lang, TextKey::BlameFindLabel)).size(12),
            find_input,
            text(count_text).size(11).font(mono_font()),
            prev_btn,
            next_btn,
            clear_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(column![toolbar, find_bar].spacing(6))
            .padding([8, 12])
            .width(Length::Fill)
            .style(|theme: &iced::Theme| container::Style {
                background: Some(Background::Color(ColorKey::SurfacePanelBg.from_iced(theme))),
                border: Border {
                    color: ColorKey::TooltipBorder.from_iced(theme),
                    width: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    fn view_body(&self) -> Element<'_, Message> {
        match &self.state {
            ViewState::Loading => container(text("Loading blame...").size(13))
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::SkippedLargeFile => {
                container(text("Skipped: file exceeds 5 MB limit.").size(13))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
            ViewState::SkippedBinary => container(text("Skipped: binary file.").size(13))
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::SkippedOversizedLine => {
                container(text(tr(self.lang, TextKey::BlameLineTooLongSkipMessage)).size(13))
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
            ViewState::Error(msg) => container(text(msg).size(13))
                .padding(16)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::Ready {
                lines,
                commits,
                heat_buckets,
                max_chars,
                ..
            } => self.view_blame_list(lines, commits, heat_buckets, *max_chars),
        }
    }

    fn view_blame_list<'a>(
        &'a self,
        lines: &'a [BlameLine],
        commits: &'a HashMap<String, BlameCommitMeta>,
        heat_buckets: &'a HashMap<String, u8>,
        max_chars: usize,
    ) -> Element<'a, Message> {
        let total = lines.len();
        let (start, end, top_pad, bottom_pad) = compute_fixed_virtual_window(
            total,
            ROW_HEIGHT,
            self.scroll_offset_y,
            self.viewport_height,
            OVERSCAN_ROWS,
        );

        let selected_hash = self
            .selected_line
            .and_then(|idx| lines.get(idx))
            .map(|l| l.commit_hash.as_str());
        let match_set: HashSet<usize> = self.find.match_lines.iter().copied().collect();
        let current_match_line = self.find.match_lines.get(self.find.active_cursor).copied();

        let code_width = (max_chars as f32 * CODE_CHAR_WIDTH + 32.0).max(520.0);
        let total_row_width =
            HEAT_BAR_WIDTH + HASH_COL_WIDTH + LINE_NO_COL_WIDTH + code_width + 24.0;

        let mut col = Column::new().width(total_row_width);
        if top_pad > 0.0 {
            col = col.push(Space::new().height(top_pad));
        }

        for (idx, line) in lines.iter().enumerate().take(end).skip(start) {
            let meta = commits.get(&line.commit_hash);
            let is_uncommitted = meta.is_some_and(|m| m.is_uncommitted);
            let is_selected = self.selected_line == Some(idx);
            let is_same_commit = selected_hash == Some(line.commit_hash.as_str());
            let is_match = match_set.contains(&idx);
            let is_current_match = current_match_line == Some(idx);
            let heat_bucket = heat_buckets.get(&line.commit_hash).copied();

            let row_el = self.view_blame_row(
                idx,
                line,
                meta,
                is_uncommitted,
                is_selected,
                is_same_commit,
                is_match,
                is_current_match,
                heat_bucket,
                code_width,
            );
            col = col.push(row_el);
        }

        if bottom_pad > 0.0 {
            col = col.push(Space::new().height(bottom_pad));
        }

        scrollable(col)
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

    #[allow(clippy::too_many_arguments)]
    fn view_blame_row<'a>(
        &'a self,
        idx: usize,
        line: &'a BlameLine,
        meta: Option<&'a BlameCommitMeta>,
        is_uncommitted: bool,
        is_selected: bool,
        is_same_commit: bool,
        is_match: bool,
        is_current_match: bool,
        heat_bucket: Option<u8>,
        code_width: f32,
    ) -> Element<'a, Message> {
        let heat_bar = container(Space::new().width(HEAT_BAR_WIDTH).height(ROW_HEIGHT)).style(
            move |theme: &iced::Theme| container::Style {
                background: heat_bucket.map(|b| {
                    let key = match b {
                        0 => ColorKey::BlameAge0,
                        1 => ColorKey::BlameAge1,
                        2 => ColorKey::BlameAge2,
                        3 => ColorKey::BlameAge3,
                        _ => ColorKey::BlameAge4,
                    };
                    Background::Color(key.from_iced(theme))
                }),
                ..Default::default()
            },
        );

        let hash_label = if line.is_group_head {
            if is_uncommitted {
                "0000000"
            } else {
                meta.map(|m| m.short_hash.as_str()).unwrap_or("")
            }
        } else {
            ""
        };
        let tip_text = self.format_commit_tooltip(meta, is_uncommitted);
        let hash_cell = container(text(hash_label).size(12).font(mono_font()).style(
            move |theme: &iced::Theme| text::Style {
                color: Some(if is_uncommitted {
                    ColorKey::TextMuted.from_iced(theme)
                } else {
                    ColorKey::TextSecondary.from_iced(theme)
                }),
            },
        ))
        .width(HASH_COL_WIDTH)
        .height(ROW_HEIGHT)
        .padding(Padding::from([0, 6]))
        .align_y(Alignment::Center);
        let hash_with_tip = lazy_info_tooltip(hash_cell, tip_text);

        let line_no_cell = container(
            text(line.final_line.to_string())
                .size(12)
                .font(mono_font())
                .style(|theme: &iced::Theme| text::Style {
                    color: Some(ColorKey::TextMuted.from_iced(theme)),
                }),
        )
        .width(LINE_NO_COL_WIDTH)
        .height(ROW_HEIGHT)
        .padding(Padding::from([0, 6]))
        .align_x(Alignment::End)
        .align_y(Alignment::Center);

        let code_cell = container(
            text(&line.text)
                .size(12)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .style(move |theme: &iced::Theme| text::Style {
                    color: Some(if is_uncommitted {
                        ColorKey::TextMuted.from_iced(theme)
                    } else {
                        ColorKey::TextPrimary.from_iced(theme)
                    }),
                }),
        )
        .width(code_width)
        .height(ROW_HEIGHT)
        .padding(Padding::from([0, 8]))
        .align_y(Alignment::Center);

        let bg_container = container(
            row![heat_bar, hash_with_tip, line_no_cell, code_cell]
                .align_y(Alignment::Center)
                .height(ROW_HEIGHT),
        )
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .style(move |theme: &iced::Theme| {
            let bg = if is_current_match {
                Some(ColorKey::BlameSearchCurrentBg.from_iced(theme))
            } else if is_match {
                Some(ColorKey::BlameSearchMatchBg.from_iced(theme))
            } else if is_selected || is_same_commit {
                Some(ColorKey::BlameSameCommitBg.from_iced(theme))
            } else {
                None
            };
            container::Style {
                background: bg.map(Background::Color),
                ..Default::default()
            }
        });

        mouse_area(bg_container)
            .on_press(Message::LineSelected(idx))
            .on_right_press(Message::LineRightClicked(idx))
            .interaction(mouse::Interaction::Pointer)
            .into()
    }

    fn format_commit_tooltip(
        &self,
        meta: Option<&BlameCommitMeta>,
        is_uncommitted: bool,
    ) -> String {
        if is_uncommitted {
            return tr(self.lang, TextKey::BlameNotCommittedYet).to_string();
        }
        let Some(m) = meta else {
            return String::new();
        };
        let dt = format_unix_timestamp(m.author_time);
        if m.summary.is_empty() {
            format!("Commit: {}\nAuthor: {}\nDate: {}", m.hash, m.author, dt)
        } else {
            format!(
                "Commit: {}\nAuthor: {}\nDate: {}\n\n{}",
                m.hash, m.author, dt, m.summary
            )
        }
    }

    fn view_footer(&self) -> Element<'_, Message> {
        let selected_meta = self.selected_commit();
        let has_committed = selected_meta.is_some_and(|m| !m.is_uncommitted);
        let can_blame_parent =
            selected_meta.is_some_and(|m| !m.is_uncommitted && m.previous.is_some());

        let selected_label = match selected_meta {
            Some(m) if m.is_uncommitted => format!(
                "{} {}",
                tr(self.lang, TextKey::BlameSelectedLabel),
                tr(self.lang, TextKey::BlameNotCommittedYet)
            ),
            Some(m) => format!(
                "{} {}",
                tr(self.lang, TextKey::BlameSelectedLabel),
                m.short_hash
            ),
            None => format!("{} -", tr(self.lang, TextKey::BlameSelectedLabel)),
        };

        let parent_btn = button(text(tr(self.lang, TextKey::BlameParentButton)).size(12))
            .padding([4, 10])
            .on_press_maybe(can_blame_parent.then_some(Message::BlameParent));
        let diff_btn = button(text(tr(self.lang, TextKey::BlameViewDiffButton)).size(12))
            .padding([4, 10])
            .on_press_maybe(has_committed.then_some(Message::ViewCommitDiff));
        let logs_btn = button(text(tr(self.lang, TextKey::BlameOpenInLogsButton)).size(12))
            .padding([4, 10])
            .on_press_maybe(has_committed.then_some(Message::OpenCommitInLogs));
        let close_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(12))
            .padding([4, 12])
            .on_press(Message::CloseRequested);

        container(
            row![
                text(selected_label).size(12).font(mono_font()),
                Space::new().width(Length::Fill),
                parent_btn,
                diff_btn,
                logs_btn,
                close_btn,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(|theme: &iced::Theme| container::Style {
            background: Some(Background::Color(ColorKey::SurfacePanelBg.from_iced(theme))),
            border: Border {
                color: ColorKey::TooltipBorder.from_iced(theme),
                width: 1.0,
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }

    fn view_context_menu(&self, menu: &BlameContextMenuState) -> Element<'_, Message> {
        let (line_text, commit_hash, is_uncommitted, has_previous) = match &self.state {
            ViewState::Ready { lines, commits, .. } => match lines.get(menu.line_idx) {
                Some(line) => {
                    let meta = commits.get(&line.commit_hash);
                    (
                        line.text.clone(),
                        line.commit_hash.clone(),
                        meta.is_some_and(|m| m.is_uncommitted),
                        meta.is_some_and(|m| m.previous.is_some()),
                    )
                }
                None => return Space::new().into(),
            },
            _ => return Space::new().into(),
        };

        let can_commit_actions = !is_uncommitted;
        let can_blame_parent = !is_uncommitted && has_previous;

        let mut items = Column::new().spacing(2).width(230);
        if can_blame_parent {
            items = items.push(icon_menu_button(
                icons::ARROW_LEFT,
                tr(self.lang, TextKey::BlameMenuPreviousCommit),
                Message::BlameParent,
            ));
        }
        if can_commit_actions {
            items = items.push(icon_menu_button(
                icons::DIFF,
                tr(self.lang, TextKey::BlameMenuViewCommitDiff),
                Message::ViewCommitDiff,
            ));
            items = items.push(icon_menu_button(
                icons::LOG,
                tr(self.lang, TextKey::BlameMenuOpenCommitInLogs),
                Message::OpenCommitInLogs,
            ));
            items = items.push(rule::horizontal(1));
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                tr(self.lang, TextKey::BlameMenuCopyCommitHash),
                Message::CopyCommitHash(commit_hash),
            ));
        }
        items = items.push(icon_menu_button(
            icons::CONTENT_COPY,
            tr(self.lang, TextKey::BlameMenuCopyLine),
            Message::CopyLine(line_text),
        ));

        let menu_box = container(items)
            .padding(4)
            .style(|theme: &iced::Theme| container::Style {
                background: Some(Background::Color(ColorKey::SurfacePanelBg.from_iced(theme))),
                border: Border {
                    color: ColorKey::TooltipBorder.from_iced(theme),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                shadow: iced::Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                    offset: iced::Vector::new(0.0, 2.0),
                    blur_radius: 8.0,
                },
                ..Default::default()
            });

        let positioned = column![
            Space::new().height(menu.pos.y.max(0.0)),
            row![Space::new().width(menu.pos.x.max(0.0)), menu_box],
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        mouse_area(positioned)
            .on_press(Message::CloseContextMenu)
            .on_right_press(Message::CloseContextMenu)
            .into()
    }
}

fn format_unix_timestamp(ts: i64) -> String {
    if ts <= 0 {
        return "-".to_string();
    }
    let secs_per_day = 86_400_i64;
    let days = ts.div_euclid(secs_per_day);
    let rem = ts.rem_euclid(secs_per_day);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02} UTC")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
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
