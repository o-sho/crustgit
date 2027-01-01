//! 内蔵 Blame 画面の UI 描画（3 層固定レイアウト・仮想スクロール・ツールチップ・右クリックメニュー）。
//!
//! 大きなファイルでも描画負荷を抑えるため、表示中ウィンドウの前後 `OVERSCAN_ROWS` 行のみを
//! ウィジェットとして生成する固定行高の仮想スクロールを採用している。
//! また、ツールチップ文字列・行番号文字列は `Ready` 遷移時に生成したキャッシュを再利用する。

use std::collections::HashMap;

use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, rule, scrollable, stack, text,
    text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, mouse};

use crate::encoding::LineEnding;
use crate::fonts::{ICON_FONT, icons, mono_font};
use crate::i18n::{Lang, TextKey, tr};
use crate::theme::ColorKey;
use crate::views::components::styles::icon_menu_button;
use crate::views::components::table_utils::select_shaping;
use crate::views::components::tooltip::lazy_info_tooltip;
use crate::views::components::virtual_scroll::compute_fixed_virtual_window;

use super::{
    BlameCommitMeta, BlameContextMenuState, BlameLine, BlameViewApp, Message, ROW_HEIGHT,
    ViewState, parse_line_jump,
};

/// 仮想スクロール時にビューポート上下へ余分に描画する行数（スクロール時のチラつき防止）。
const OVERSCAN_ROWS: usize = 8;
/// 左端の経過時間ヒートマップバーの幅（px）。
const HEAT_BAR_WIDTH: f32 = 4.0;
/// 短縮コミットハッシュ列の固定幅（px）。
const HASH_COL_WIDTH: f32 = 68.0;
/// 行番号列の固定幅（px）。
const LINE_NO_COL_WIDTH: f32 = 54.0;
/// 等幅フォント 1 セルあたりの概算幅（px）。厳密な文字計測を避けて横スクロール幅を決めるために使用。
const CODE_CHAR_WIDTH: f32 = 7.4;
/// 右クリックコンテキストメニューの固定幅（px）。
const MENU_WIDTH: f32 = 230.0;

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

    /// 上部ツールバー（履歴操作・対象パス・文字コード/改行バッジ）と検索バーを描画します。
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
            .map(|r| {
                if r.len() == 40 && r.bytes().all(|b| b.is_ascii_hexdigit()) {
                    r[..7].to_string()
                } else {
                    r.to_string()
                }
            })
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
        let count_text =
            if self.find.query.trim().is_empty() || parse_line_jump(&self.find.query).is_some() {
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

    /// 現在の `ViewState` に応じて読み込み中・スキップ・エラー・Blame 一覧を描画します。
    fn view_body(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        match &self.state {
            ViewState::Loading => container(text(tr(self.lang, TextKey::LoadingLabel)).size(13))
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::SkippedLargeFile => container(crate::views::badge_container(
                text(tr(self.lang, TextKey::LargeFileSkipMessage)).size(13),
                crate::theme::color(resolved_theme, ColorKey::BadgeWarningBg),
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
            ViewState::SkippedBinary => container(crate::views::badge_container(
                text(tr(self.lang, TextKey::BinaryFileSkipMessage)).size(13),
                crate::theme::color(resolved_theme, ColorKey::BadgeWarningBg),
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
            ViewState::SkippedOversizedLine => container(crate::views::badge_container(
                text(tr(self.lang, TextKey::BlameLineTooLongSkipMessage)).size(13),
                crate::theme::color(resolved_theme, ColorKey::BadgeWarningBg),
            ))
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into(),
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
                tooltip_cache,
                line_no_cache,
                ..
            } => self.view_blame_list(
                lines,
                commits,
                heat_buckets,
                *max_chars,
                tooltip_cache,
                line_no_cache,
            ),
        }
    }

    /// 固定行高の仮想スクロール領域内に可視範囲の Blame 行のみを構築します。
    fn view_blame_list<'a>(
        &'a self,
        lines: &'a [BlameLine],
        commits: &'a HashMap<String, BlameCommitMeta>,
        heat_buckets: &'a HashMap<String, u8>,
        max_chars: usize,
        tooltip_cache: &'a HashMap<String, String>,
        line_no_cache: &'a [String],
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
        let current_match_line = self.find.match_lines.get(self.find.active_cursor).copied();

        // 非 ASCII を幅 2 として数えた概算値からコード列幅を決定し、短いファイルでも最小幅 520px を確保する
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
            let is_match = self.find.match_lines.binary_search(&idx).is_ok();
            let is_current_match = current_match_line == Some(idx);
            let heat_bucket = heat_buckets.get(&line.commit_hash).copied();
            let tip = tooltip_cache
                .get(&line.commit_hash)
                .map(String::as_str)
                .unwrap_or("");
            let line_no = line_no_cache.get(idx).map(String::as_str).unwrap_or("");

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
                tip,
                line_no,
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

    /// 1 行分の Blame 表示（ヒートバー・短縮ハッシュ・行番号・コード本文）を構築します。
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
        tip: &'a str,
        line_no: &'a str,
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
        let hash_with_tip = lazy_info_tooltip(hash_cell, tip);

        let line_no_cell = container(text(line_no).size(12).font(mono_font()).style(
            |theme: &iced::Theme| text::Style {
                color: Some(ColorKey::TextMuted.from_iced(theme)),
            },
        ))
        .width(LINE_NO_COL_WIDTH)
        .height(ROW_HEIGHT)
        .padding(Padding::from([0, 6]))
        .align_x(Alignment::End)
        .align_y(Alignment::Center);

        let code_cell = container(
            text(&line.text)
                .size(12)
                .font(mono_font())
                .shaping(select_shaping(&line.text))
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

    /// 下部フッター（選択中コミット表示・親遡り・差分・Logs・閉じる）を描画します。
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

    /// 右クリック座標付近にコンテキストメニューをオーバーレイ描画します。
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

        let mut items = Column::new().spacing(2).width(MENU_WIDTH);
        let mut item_count: usize = 1; // CopyLine is always present
        if can_blame_parent {
            item_count += 1;
            items = items.push(icon_menu_button(
                icons::ARROW_LEFT,
                tr(self.lang, TextKey::BlameMenuPreviousCommit),
                Message::BlameParent,
            ));
        }
        if can_commit_actions {
            item_count += 3;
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

        // ウィンドウ外にはみ出さないようメニュー高さを概算して表示座標をクランプする
        let estimated_menu_height = item_count as f32 * 30.0 + 16.0;
        let menu_x = menu
            .pos
            .x
            .clamp(0.0, (self.window_width - MENU_WIDTH - 12.0).max(0.0));
        let menu_y = menu.pos.y.clamp(
            0.0,
            (self.window_height - estimated_menu_height - 12.0).max(0.0),
        );

        let positioned = column![
            Space::new().height(menu_y),
            row![Space::new().width(menu_x), menu_box],
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        mouse_area(positioned)
            .on_press(Message::CloseContextMenu)
            .on_right_press(Message::CloseContextMenu)
            .into()
    }
}

/// コミットメタ情報をハッシュ列ツールチップ向けの複数行テキストへ整形します。
pub(super) fn format_commit_tooltip_text(lang: Lang, meta: &BlameCommitMeta) -> String {
    if meta.is_uncommitted {
        return tr(lang, TextKey::BlameNotCommittedYet).to_string();
    }
    let dt = format_unix_timestamp(meta.author_time, meta.author_tz);
    if meta.summary.is_empty() {
        format!(
            "Commit: {}\nAuthor: {}\nDate: {}",
            meta.hash, meta.author, dt
        )
    } else {
        format!(
            "Commit: {}\nAuthor: {}\nDate: {}\n\n{}",
            meta.hash, meta.author, dt, meta.summary
        )
    }
}

/// Unix 秒とタイムゾーンオフセット（秒）から `YYYY/MM/DD HH:MM:SS` 形式の文字列を生成します。
///
/// `ts <= 0` の場合は日時不明とみなして `"-"` を返す。
pub(super) fn format_unix_timestamp(ts: i64, tz_offset_secs: i32) -> String {
    if ts <= 0 {
        return "-".to_string();
    }
    let local_ts = ts + tz_offset_secs as i64;
    let secs_per_day = 86_400_i64;
    let days = local_ts.div_euclid(secs_per_day);
    let rem = local_ts.rem_euclid(secs_per_day);
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}/{month:02}/{day:02} {hour:02}:{min:02}:{sec:02}")
}

/// Unix エポック（1970-01-01）からの経過日数をグレゴリオ暦の `(year, month, day)` に変換します。
///
/// 外部クレート（chrono 等）に依存せず日付計算を行うため、Howard Hinnant の `civil_from_days` を使用している。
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
