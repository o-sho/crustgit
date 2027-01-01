//! 内蔵 Blame 画面の UI 描画（3 層固定レイアウト・仮想スクロール・ツールチップ・右クリックメニュー）。
//!
//! 大きなファイルでも描画負荷を抑えるため、表示中ウィンドウの前後 `OVERSCAN_ROWS` 行のみを
//! ウィジェットとして生成する固定行高の仮想スクロールを採用している。
//! また、ツールチップ文字列・行番号文字列は `Ready` 遷移時に生成したキャッシュを再利用する。

use std::collections::HashMap;

use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, rule, scrollable, space, stack,
    text, text_input,
};
use iced::{Alignment, Background, Element, Length, Padding, mouse};

use crate::fonts::{ICON_FONT, icons, mono_font};
use crate::i18n::{Lang, TextKey, tr};
use crate::theme::ColorKey;
use crate::views::components::modal::{ModalSeverity, message_modal};
use crate::views::components::styles::icon_menu_button;
use crate::views::components::table_utils::select_shaping;
use crate::views::components::tooltip::{info_tooltip, lazy_info_tooltip};
use crate::views::components::virtual_scroll::compute_fixed_virtual_window;

use super::{
    BlameCommitMeta, BlameContextMenuState, BlameLine, BlameViewApp, CODE_FONT_SIZE, Message,
    ROW_HEIGHT, ViewState, parse_line_jump,
};

/// 仮想スクロール時にビューポート上下へ余分に描画する行数（スクロール時のチラつき防止）。
const OVERSCAN_ROWS: usize = 8;
/// 左端の経過時間ヒートマップバーの幅（px）。
const HEAT_BAR_WIDTH: f32 = 4.0;
/// 短縮コミットハッシュ列の固定幅（px）。
const HASH_COL_WIDTH: f32 = 74.0;
/// 行番号列の固定幅（px）。
const LINE_NO_COL_WIDTH: f32 = 58.0;
/// 右クリックコンテキストメニューの固定幅（px）。
const MENU_WIDTH: f32 = 230.0;

impl BlameViewApp {
    /// 3 層固定レイアウト（2 行ヘッダー / 本体ペイン[固定検索バー + 仮想スクロール一覧] / 下部フッター）を描画します。
    pub fn view(&self) -> Element<'_, Message> {
        let header = self.view_header();
        let find_bar = self.view_find_bar();
        let body = self.view_body();
        let footer = self.view_footer();

        let base = column![
            header,
            rule::horizontal(1),
            find_bar,
            body,
            rule::horizontal(1),
            footer
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        let mut root = stack![base].width(Length::Fill).height(Length::Fill);
        if let Some(menu) = &self.context_menu {
            root = root.push(self.view_context_menu(menu));
        }
        if let Some(msg) = &self.notice_dialog {
            let ok_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(12))
                .padding([6, 16])
                .on_press(Message::DismissNotice);
            let modal = message_modal(
                ModalSeverity::Error,
                tr(self.lang, TextKey::ErrorLabel),
                text(msg.clone()).size(12),
                420.0,
                None,
                vec![ok_btn.into()],
            );
            root = root.push(modal);
        }
        root.into()
    }

    /// 2 行構成のヘッダー（1 行目: アイコン・タイトル・パス、2 行目: メタ情報＋履歴ナビゲーション）を描画します。
    fn view_header(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        let top_bar = row![
            text(icons::BLAME.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, ColorKey::HeaderIcon)),
            text("Blame").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                ColorKey::HeaderSeparator
            )),
            text(&self.rel_path)
                .size(14)
                .color(crate::theme::color(resolved_theme, ColorKey::TextSecondary)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let rev_label = self
            .rev
            .as_deref()
            .map(|r| {
                if matches!(r.len(), 40 | 64) && r.bytes().all(|b| b.is_ascii_hexdigit()) {
                    r[..7].to_string()
                } else {
                    r.to_string()
                }
            })
            .unwrap_or_else(|| "Working Tree".to_string());

        let mut meta_row = row![].spacing(6).align_y(Alignment::Center);
        if let ViewState::Ready { format, .. } = &self.state {
            let enc = format.encoding_display_name();
            let eol = format.line_ending.display_label();
            let bg = crate::theme::color(resolved_theme, ColorKey::BadgeNeutralBg);
            meta_row = meta_row.push(crate::views::badge_container(text(enc).size(11), bg));
            meta_row = meta_row.push(crate::views::badge_container(text(eol).size(11), bg));
        }

        let separator = text("|").size(14).style(|theme: &iced::Theme| text::Style {
            color: Some(ColorKey::HeaderSeparator.from_iced(theme)),
        });
        let rev_text = text(format!("@ {rev_label}"))
            .size(12)
            .font(mono_font())
            .color(crate::theme::color(resolved_theme, ColorKey::TextSecondary));

        let back_btn = info_tooltip(
            button(text(icons::ARROW_LEFT).font(ICON_FONT).size(13))
                .padding([3, 8])
                .on_press_maybe((!self.back_stack.is_empty()).then_some(Message::GoBack)),
            tr(self.lang, TextKey::BlameBackTooltip),
        );
        let forward_btn = info_tooltip(
            button(text(icons::ARROW_RIGHT).font(ICON_FONT).size(13))
                .padding([3, 8])
                .on_press_maybe((!self.forward_stack.is_empty()).then_some(Message::GoForward)),
            tr(self.lang, TextKey::BlameForwardTooltip),
        );
        let reload_btn = info_tooltip(
            button(text(icons::REFRESH).font(ICON_FONT).size(13))
                .padding([3, 8])
                .on_press(Message::Reload),
            tr(self.lang, TextKey::BlameReloadTooltip),
        );

        meta_row = meta_row
            .push(separator)
            .push(rev_text)
            .push(space::horizontal())
            .push(back_btn)
            .push(forward_btn)
            .push(reload_btn);

        container(column![top_bar, meta_row].spacing(6))
            .padding([8, 12])
            .width(Length::Fill)
            .into()
    }

    /// 本体ペイン上部に固定配置する検索バーを描画します。
    fn view_find_bar(&self) -> Element<'_, Message> {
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

        let prev_btn = button(text(icons::CHEVRON_UP).font(ICON_FONT).size(12))
            .padding([3, 7])
            .on_press_maybe((match_count > 0).then_some(Message::FindPrev));
        let next_btn = button(text(icons::CHEVRON_DOWN).font(ICON_FONT).size(12))
            .padding([3, 7])
            .on_press_maybe((match_count > 0).then_some(Message::FindNext));
        let clear_btn = button(text(icons::CLOSE).font(ICON_FONT).size(12))
            .padding([3, 7])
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

        container(find_bar)
            .padding([6, 12])
            .width(Length::Fill)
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
                max_code_width,
                tooltip_cache,
                line_no_cache,
                ..
            } => self.view_blame_list(
                lines,
                commits,
                heat_buckets,
                *max_code_width,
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
        max_code_width: f32,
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

        // 固定ガター幅＋実測最大コード幅＋右余白を算出し、下限は実ビューポート幅に合わせる
        let gutter_width = HEAT_BAR_WIDTH + HASH_COL_WIDTH + LINE_NO_COL_WIDTH;
        let total_row_width = (gutter_width + max_code_width + 24.0).max(self.viewport_width);
        let code_width = (total_row_width - gutter_width).max(0.0);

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
        let hash_cell = container(
            text(hash_label)
                .size(CODE_FONT_SIZE)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
                .style(move |theme: &iced::Theme| text::Style {
                    color: Some(if is_uncommitted {
                        ColorKey::TextMuted.from_iced(theme)
                    } else {
                        ColorKey::TextSecondary.from_iced(theme)
                    }),
                }),
        )
        .width(HASH_COL_WIDTH)
        .height(ROW_HEIGHT)
        .padding(Padding::from([0, 6]))
        .align_y(Alignment::Center);
        let hash_with_tip = lazy_info_tooltip(hash_cell, tip);

        let line_no_cell = container(
            text(line_no)
                .size(CODE_FONT_SIZE)
                .font(mono_font())
                .wrapping(text::Wrapping::None)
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
                .size(CODE_FONT_SIZE)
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

        let parent_btn = button(text(tr(self.lang, TextKey::BlameParentButton)).size(13))
            .padding([5, 10])
            .on_press_maybe(can_blame_parent.then_some(Message::BlameParent));
        let diff_btn = button(text(tr(self.lang, TextKey::BlameViewDiffButton)).size(13))
            .padding([5, 10])
            .on_press_maybe(has_committed.then_some(Message::ViewCommitDiff));
        let logs_btn = button(text(tr(self.lang, TextKey::BlameOpenInLogsButton)).size(13))
            .padding([5, 10])
            .on_press_maybe(has_committed.then_some(Message::OpenCommitInLogs));
        let close_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(13))
            .padding([5, 12])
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
        .into()
    }

    /// 右クリック座標付近にコンテキストメニューをオーバーレイ描画します。
    fn view_context_menu(&self, menu: &BlameContextMenuState) -> Element<'_, Message> {
        let (commit_hash, commit_info, is_uncommitted, has_previous) = match &self.state {
            ViewState::Ready { lines, commits, .. } => match lines.get(menu.line_idx) {
                Some(line) => {
                    let meta = commits.get(&line.commit_hash);
                    (
                        line.commit_hash.clone(),
                        meta.map(format_commit_info_text).unwrap_or_default(),
                        meta.is_some_and(|m| m.is_uncommitted),
                        meta.is_some_and(|m| m.previous.is_some()),
                    )
                }
                None => return Space::new().into(),
            },
            _ => return Space::new().into(),
        };

        if is_uncommitted {
            return Space::new().into();
        }

        let can_blame_parent = has_previous;

        let mut items = Column::new().spacing(2).width(MENU_WIDTH);
        let mut item_count: usize = 0;
        if can_blame_parent {
            item_count += 1;
            items = items.push(icon_menu_button(
                icons::ARROW_LEFT,
                tr(self.lang, TextKey::BlameMenuPreviousCommit),
                Message::BlameParent,
            ));
        }
        item_count += 4;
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
        items = items.push(icon_menu_button(
            icons::CONTENT_COPY,
            tr(self.lang, TextKey::MenuCopyCommitInfo),
            Message::CopyCommitInfo(commit_info),
        ));

        let menu_box = container(items)
            .padding(4)
            .style(crate::views::components::styles::menu_container_style);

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

/// コミットメタ情報をクリップボードコピー向けの複数行テキストへ整形します。
fn format_commit_info_text(meta: &BlameCommitMeta) -> String {
    let dt = format_unix_timestamp(meta.author_time, meta.author_tz);
    if meta.summary.is_empty() {
        format!(
            "Commit: {}\nAuthor: {}\nDate: {}",
            meta.hash, meta.author, dt
        )
    } else {
        format!(
            "Commit: {}\nAuthor: {}\nDate: {}\nMessage: {}",
            meta.hash, meta.author, dt, meta.summary
        )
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
    let (year, month, day) = crate::views::components::table_utils::civil_from_days(days);
    format!("{year:04}/{month:02}/{day:02} {hour:02}:{min:02}:{sec:02}")
}
