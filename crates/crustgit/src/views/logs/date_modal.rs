//! Logs 画面の日付範囲指定モーダルおよびカレンダー型日付ピッカー描画・日付計算ヘルパー。

use iced::widget::{Space, button, column, container, row, space, text, text_input};
use iced::{Alignment, Background, Border, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};

use super::{DatePickerState, DatePickerTarget, DateRangeDialogState, LogsViewApp, Message};

impl LogsViewApp {
    /// 日付範囲指定モーダルダイアログ（From / To 入力欄とカレンダーピッカー起動ボタン）を構築します。
    pub(super) fn view_date_dialog(&self, d: &DateRangeDialogState) -> Element<'_, Message> {
        let placeholder = tr(self.lang, TextKey::DateRangePlaceholder);
        let card = container(
            column![
                text(tr(self.lang, TextKey::DateRangeDialogTitle)).size(16),
                row![
                    text("From:").size(13).width(Length::Fixed(48.0)),
                    text_input(placeholder, &d.start_date)
                        .on_input(Message::DateDialogStartChanged)
                        .size(13)
                        .padding(6),
                    button(text(icons::CALENDAR.to_string()).font(ICON_FONT).size(13))
                        .padding([5, 8])
                        .on_press(Message::DatePickerOpen(DatePickerTarget::Start)),
                    button(text("x").size(12))
                        .padding([5, 8])
                        .on_press(Message::DateDialogStartClear),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    text("To:").size(13).width(Length::Fixed(48.0)),
                    text_input(placeholder, &d.end_date)
                        .on_input(Message::DateDialogEndChanged)
                        .size(13)
                        .padding(6),
                    button(text(icons::CALENDAR.to_string()).font(ICON_FONT).size(13))
                        .padding([5, 8])
                        .on_press(Message::DatePickerOpen(DatePickerTarget::End)),
                    button(text("x").size(12))
                        .padding([5, 8])
                        .on_press(Message::DateDialogEndClear),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    space::horizontal(),
                    button(text(tr(self.lang, TextKey::DateRangeApply)).size(13))
                        .padding([6, 14])
                        .on_press(Message::DateDialogApply),
                    button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                        .padding([6, 12])
                        .on_press(Message::DateDialogClose),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .width(380),
        )
        .padding(16)
        .style(crate::views::card_container_style);

        // 画面外クリックで意図せず入力内容が破棄されないよう、背景クリックでは閉じない
        let base_modal = crate::views::modal_backdrop(card);

        if let Some(p) = &d.picker {
            let picker_modal = crate::views::modal_backdrop_on_press(
                self.view_date_picker(p),
                Message::DatePickerClose,
            );
            iced::widget::stack![base_modal, picker_modal].into()
        } else {
            base_modal
        }
    }

    /// カレンダー型日付ピッカー（年月切り替えヘッダー・曜日ヘッダー・日付グリッド）を構築します。
    fn view_date_picker(&self, p: &DatePickerState) -> Element<'_, Message> {
        let header = row![
            button(text("<").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerPrevMonth),
            space::horizontal(),
            text(format!("{:04} / {:02}", p.year, p.month)).size(14),
            space::horizontal(),
            button(text(">").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerNextMonth),
            button(text("x").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerClose),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let muted_color = crate::theme::color(
            crate::theme::current_resolved_theme(),
            crate::theme::ColorKey::TextMuted,
        );
        let weekdays = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
        let mut weekday_row = row![].spacing(2);
        for w in weekdays {
            weekday_row = weekday_row.push(
                container(text(w).size(11).color(muted_color))
                    .width(Length::Fixed(32.0))
                    .center_x(Length::Fixed(32.0)),
            );
        }

        let first_wd = weekday_sunday_zero(p.year, p.month, 1);
        let max_day = days_in_month(p.year, p.month);
        let mut grid = column![].spacing(2);
        let mut day = 1u32;
        for week in 0..6 {
            if day > max_day {
                break;
            }
            let mut week_row = row![].spacing(2);
            for wd in 0..7 {
                if (week == 0 && wd < first_wd) || day > max_day {
                    week_row = week_row.push(Space::new().width(32).height(26));
                } else {
                    let cur_day = day;
                    let is_sel = p.selected == Some((p.year, p.month, cur_day));
                    let btn = button(
                        container(text(format!("{cur_day}")).size(12))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fixed(32.0))
                    .height(Length::Fixed(26.0))
                    .padding(2)
                    .style(move |theme, status| {
                        let mut st = button::primary(theme, status);
                        if !is_sel {
                            st = button::secondary(theme, status);
                        }
                        st
                    })
                    .on_press(Message::DatePickerSelectDay(p.year, p.month, cur_day));
                    week_row = week_row.push(btn);
                    day += 1;
                }
            }
            grid = grid.push(week_row);
        }

        container(
            column![header, weekday_row, grid]
                .spacing(8)
                .width(Length::Fixed(236.0)),
        )
        .padding(12)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::MenuBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .into()
    }
}

/// `YYYY/MM/DD` または `YYYY-MM-DD` 形式の文字列を `(year, month, day)` にパースします。
pub(super) fn parse_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let normalized = raw.trim().replace('-', "/");
    let mut parts = normalized.split('/');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) {
        return None;
    }
    let max_d = days_in_month(y, m);
    if !(1..=max_d).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// 現在日時（UTC 基準）から `(year, month)` を算出します。
pub(super) fn today_ym() -> (i32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i32) + (era as i32) * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m)
}

/// 指定年がうるう年かどうかを判定します。
fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// 指定年月の日数（28〜31）を返します。
pub(super) fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// ツェラーの公式を用いて、指定年月日の曜日（0=日曜 .. 6=土曜）を返します。
pub(super) fn weekday_sunday_zero(year: i32, month: u32, day: u32) -> u32 {
    let mut y = year;
    let mut m = month as i32;
    if m < 3 {
        m += 12;
        y -= 1;
    }
    let k = y % 100;
    let j = y / 100;
    let h = (day as i32 + (13 * (m + 1)) / 5 + k + k / 4 + j / 4 + 5 * j) % 7;
    // Zeller: 0=Saturday, 1=Sunday, ..., 6=Friday -> convert to 0=Sunday..6=Saturday
    ((h + 6) % 7) as u32
}
