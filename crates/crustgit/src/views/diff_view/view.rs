//! Diff ビューアの Elm `view` 実装・サブコンポーネント描画・カラー/行番号キャッシュ。

use iced::widget::{Id, Space, button, column, container, row, scrollable, space, text};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::views::components::table_utils::cached_text;

use super::{
    DiffLineKind, DiffRow, DiffViewApp, HeaderCellStyle, Message, PaneFormatBadges, ViewState,
};

/// Diff 行表示専用のテーマカラーキャッシュ（`render_diff_table()` ごとに 1 回解決）。
#[derive(Debug, Clone, Copy)]
struct DiffViewColors {
    equal_fg: Color,
    del_bg: Color,
    del_fg: Color,
    add_bg: Color,
    add_fg: Color,
    line_number: Color,
}

impl DiffViewColors {
    fn from_theme(resolved_theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            equal_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffEqualText),
            del_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelBg),
            del_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelText),
            add_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddBg),
            add_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddText),
            line_number: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::DiffLineNumber,
            ),
        }
    }
}

/// 5 桁右寄せ行番号の固定幅単一バッファキャッシュ（1..=99,999 をアロケーションゼロで借用）。
///
/// `100,000` 行以上の行番号は `format_line_no()` にフォールバックします。
pub(super) struct LineNumberCache {
    pub(super) max_cached: usize,
    pub(super) buf: String,
}

impl LineNumberCache {
    pub(super) const MAX_CACHED_LINE_NO: usize = 99_999;
    const WIDTH: usize = 5;

    pub(super) fn from_rows(rows: &[DiffRow]) -> Self {
        let max_line_no = rows
            .iter()
            .filter_map(|r| match (r.left_line_no, r.right_line_no) {
                (Some(l), Some(ri)) => Some(l.max(ri)),
                (Some(l), None) => Some(l),
                (None, Some(ri)) => Some(ri),
                (None, None) => None,
            })
            .max()
            .unwrap_or(0);
        Self::from_max(max_line_no)
    }

    fn from_max(max_line_no: usize) -> Self {
        use std::fmt::Write as _;

        let max_cached = max_line_no.min(Self::MAX_CACHED_LINE_NO);
        let mut buf = String::with_capacity(max_cached * Self::WIDTH);
        for n in 1..=max_cached {
            let _ = write!(&mut buf, "{n:>5}");
        }
        Self { max_cached, buf }
    }

    #[inline]
    pub(super) fn get<'a>(
        &'a self,
        line_no: Option<usize>,
        show_dash_when_none: bool,
    ) -> std::borrow::Cow<'a, str> {
        match line_no {
            Some(n) if n >= 1 && n <= self.max_cached => {
                let start = (n - 1) * Self::WIDTH;
                std::borrow::Cow::Borrowed(&self.buf[start..start + Self::WIDTH])
            }
            _ => format_line_no(line_no, show_dash_when_none),
        }
    }
}

impl DiffViewApp {
    /// Diff ビューア全体の UI（ヘッダー・ボディ・フッター）を構築します。
    pub fn view(&self) -> Element<'_, Message> {
        // リネーム時は "新パス [← 旧パス]" 形式で表示
        let path_label = if let Some(old) = &self.req.old_path {
            format!("{} [← {}]", self.req.path, old)
        } else {
            self.req.path.clone()
        };

        // エンコード・改行コードバッジ（読み込み完了時または行数超過スキップ時のみ存在）
        let badges = match &self.state {
            ViewState::Ready { badges, .. } => Some(badges),
            ViewState::SkippedLargeFile { badges } => badges.as_ref(),
            _ => None,
        };

        // ハンク（変更箇所）件数バッジと Prev / Next ナビゲーションボタンの構築
        let hunk_count = self.hunk_indices.len();
        let has_hunks = hunk_count > 0;
        let hunk_badge_text = if has_hunks {
            format!("Changes: {} / {}", self.active_hunk_cursor + 1, hunk_count)
        } else {
            "Changes: 0".to_string()
        };
        let resolved_theme = crate::theme::current_resolved_theme();
        let hunk_badge = crate::views::badge_container(
            text(hunk_badge_text).size(12),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg),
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
        // 変更箇所が存在する場合のみボタンを有効化（on_press 未設定時は無効状態になる）
        if has_hunks {
            prev_btn = prev_btn.on_press(Message::PrevHunk);
            next_btn = next_btn.on_press(Message::NextHunk);
        }

        // --- 1. ヘッダー部: トップバー（アイコン + タイトル + パス + ハンク操作）+ 左右カラムヘッダー ---
        let top_bar = row![
            text(icons::DIFF.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Diff").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(path_label).size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::TextSecondary
            )),
            space::horizontal(),
            hunk_badge,
            prev_btn,
            next_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let header = column![
            top_bar,
            render_pane_column_headers(&self.req.left_label, &self.req.right_label, badges),
        ]
        .spacing(8)
        .padding([8, 12]);

        // --- 2. ボディ部: 現在の ViewState に応じたメインコンテンツ ---
        let body: Element<'_, Message> = match &self.state {
            ViewState::Loading => container(text(tr(self.lang, TextKey::LoadingLabel)).size(14))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::SkippedLargeFile { .. } => container(
                crate::views::badge_container(
                    text(tr(self.lang, TextKey::LargeFileSkipMessage)).size(13),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([6, 10]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::BinarySkipped => container(
                crate::views::badge_container(
                    text(tr(self.lang, TextKey::BinaryFileSkipMessage)).size(13),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([6, 10]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::Error(msg) => container(text(msg).size(13).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::TextError,
            )))
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::Ready {
                rows,
                line_no_cache,
                max_chars,
                left_empty,
                right_empty,
                ..
            } => render_diff_table(
                rows,
                line_no_cache,
                *max_chars,
                *left_empty,
                *right_empty,
                self.scroll_offset_y,
                self.viewport_height,
                self.scroll_id.clone(),
                resolved_theme,
            ),
        };

        // --- 3. フッター部: 右寄せの Close ボタン ---
        let footer = container(
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .on_press(Message::CloseRequested),
            ]
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill);

        // 全体を縦積み（ヘッダー / ボディ / フッター）で配置
        column![header, body, footer]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// 単一の双方向仮想スクロール（`scrollable::Direction::Both`）で Unified Diff を描画します。
/// 子要素の幅には `Length::Shrink` を指定し、水平方向の `Fill` 伝播を回避します。
#[allow(clippy::too_many_arguments)]
fn render_diff_table<'a>(
    rows: &'a [DiffRow],
    line_no_cache: &'a LineNumberCache,
    max_chars: usize,
    left_empty: bool,
    right_empty: bool,
    scroll_offset_y: f32,
    viewport_height: f32,
    scroll_id: Id,
    resolved_theme: crate::theme::ResolvedTheme,
) -> Element<'a, Message> {
    const ROW_HEIGHT: f32 = 22.0;
    let total_rows = rows.len();
    // 仮想スクロールの可視範囲を計算（スクロール時のちらつき防止のため前後 5 行を余分に描画）
    let overscan = 5usize;
    let first_visible = (scroll_offset_y / ROW_HEIGHT).floor().max(0.0) as usize;
    let visible_count = (viewport_height / ROW_HEIGHT).ceil().max(1.0) as usize;
    let start = first_visible.saturating_sub(overscan).min(total_rows);
    let end = (first_visible + visible_count + overscan).min(total_rows);

    // 未描画領域の高さを上下のスペーサーで補い、スクロールバーの全体長を正しく維持する
    let top_spacer = start as f32 * ROW_HEIGHT;
    let bottom_spacer = total_rows.saturating_sub(end) as f32 * ROW_HEIGHT;

    let visible_count_actual = end.saturating_sub(start);
    // 最長行の文字数から横幅を概算（最低 900px を確保）
    let row_width = (140.0 + max_chars as f32 * 8.0).max(900.0);

    let mono = crate::fonts::mono_font();
    let colors = DiffViewColors::from_theme(resolved_theme);

    let mut row_elements: Vec<Element<'a, Message>> = Vec::with_capacity(visible_count_actual + 2);
    if top_spacer > 0.0 {
        row_elements.push(Space::new().height(top_spacer).into());
    }
    for r in &rows[start..end] {
        row_elements.push(render_unified_diff_row(
            r,
            line_no_cache,
            ROW_HEIGHT,
            row_width,
            left_empty,
            right_empty,
            mono,
            colors,
        ));
    }
    if bottom_spacer > 0.0 {
        row_elements.push(Space::new().height(bottom_spacer).into());
    }

    let content = column(row_elements)
        .spacing(0)
        .width(Length::Shrink)
        .height(Length::Shrink);

    // 縦横両方向のスクロールを有効化し、スクロール位置の変化を Message::Scrolled で受け取る
    scrollable(content)
        .id(scroll_id)
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .on_scroll(Message::Scrolled)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Unified Diff の 1 行分 `[旧行番号(5桁) | 新行番号(5桁) | +/- マーカー | コード本文]` を描画します。
#[allow(clippy::too_many_arguments)]
fn render_unified_diff_row<'a>(
    row_data: &'a DiffRow,
    line_no_cache: &'a LineNumberCache,
    row_height: f32,
    row_width: f32,
    left_empty: bool,
    right_empty: bool,
    mono: iced::Font,
    colors: DiffViewColors,
) -> Element<'a, Message> {
    let (bg, fg, marker) = match row_data.kind {
        DiffLineKind::Equal => (None, colors.equal_fg, " "),
        DiffLineKind::Delete => (Some(Background::Color(colors.del_bg)), colors.del_fg, "-"),
        DiffLineKind::Insert => (Some(Background::Color(colors.add_bg)), colors.add_fg, "+"),
    };

    let ln_color = match row_data.kind {
        DiffLineKind::Equal => colors.line_number,
        DiffLineKind::Delete | DiffLineKind::Insert => fg,
    };

    let left_ln = line_no_cache.get(row_data.left_line_no, left_empty);
    let right_ln = line_no_cache.get(row_data.right_line_no, right_empty);

    let left_ln_widget = cached_text(left_ln).font(mono).size(13.0).color(ln_color);
    let right_ln_widget = cached_text(right_ln).font(mono).size(13.0).color(ln_color);
    let marker_widget = cached_text(marker).font(mono).size(13.0).color(fg);
    let code_widget = cached_text(row_data.text.as_str())
        .font(mono)
        .size(13.0)
        .color(fg);

    container(
        row![left_ln_widget, right_ln_widget, marker_widget, code_widget]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .width(Length::Fixed(row_width))
    .height(row_height)
    .center_y(row_height)
    .padding([1, 6])
    .style(move |_theme| container::Style {
        background: bg,
        ..Default::default()
    })
    .into()
}

/// 行番号セルの表示文字列（5桁右寄せ）を生成します。
/// `line_no` が `None` の場合、ファイル新規追加・削除時（`show_dash_when_none == true`）のみ `-` を表示し、
/// 通常の Diff では何も表示しません（桁位置を揃えるため 5 文字の空白を返します）。
pub(super) fn format_line_no(
    line_no: Option<usize>,
    show_dash_when_none: bool,
) -> std::borrow::Cow<'static, str> {
    match line_no {
        Some(n) => std::borrow::Cow::Owned(format!("{n:>5}")),
        None if show_dash_when_none => std::borrow::Cow::Borrowed("    -"),
        None => std::borrow::Cow::Borrowed("     "),
    }
}

/// 50% : 50% 均等分割による `[リビジョンラベル | エンコード | 改行コード]` 形式のカラムヘッダーを描画します。
fn render_pane_column_headers<'a>(
    left_label: &str,
    right_label: &str,
    badges: Option<&PaneFormatBadges>,
) -> Element<'a, Message> {
    let left = render_single_pane_header(
        &format!("Left: {left_label}"),
        badges.map(|b| {
            (
                b.left_enc.as_str(),
                b.left_enc_style,
                b.left_eol.as_str(),
                b.left_eol_style,
            )
        }),
    );
    let right = render_single_pane_header(
        &format!("Right: {right_label}"),
        badges.map(|b| {
            (
                b.right_enc.as_str(),
                b.right_enc_style,
                b.right_eol.as_str(),
                b.right_eol_style,
            )
        }),
    );

    row![left, right].spacing(4).width(Length::Fill).into()
}

/// 片側ペインのカラムヘッダー（`| ラベル | エンコード | 改行コード |`）を描画します。
fn render_single_pane_header<'a>(
    label: &str,
    format_info: Option<(&str, HeaderCellStyle, &str, HeaderCellStyle)>,
) -> Element<'a, Message> {
    let (enc_text, enc_style, eol_text, eol_style) =
        format_info.unwrap_or(("-", HeaderCellStyle::Normal, "-", HeaderCellStyle::Normal));

    let label_el = container(text(label.to_string()).size(12.5))
        .width(Length::Fill)
        .padding([3, 6]);

    let enc_el = render_header_meta_cell(enc_text, enc_style, 88.0);
    let eol_el = render_header_meta_cell(eol_text, eol_style, 56.0);

    container(
        row![label_el, enc_el, eol_el]
            .spacing(2)
            .align_y(Alignment::Center),
    )
    .width(Length::FillPortion(1))
    .style(|theme| container::Style {
        background: Some(Background::Color(
            crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme),
        )),
        border: Border {
            color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
            width: 1.0,
            radius: 3.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// カラムヘッダー内のメタデータセル（エンコード / 改行コード）を描画します。
fn render_header_meta_cell<'a>(
    label: &str,
    style: HeaderCellStyle,
    width: f32,
) -> Element<'a, Message> {
    let resolved_theme = crate::theme::current_resolved_theme();
    let (bg, fg) = match style {
        HeaderCellStyle::Normal => (
            None,
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary),
        ),
        HeaderCellStyle::Diff => (
            Some(Background::Color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeWarningBg,
            ))),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge),
        ),
        HeaderCellStyle::Mixed => (
            Some(Background::Color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeErrorBg,
            ))),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge),
        ),
    };

    container(
        text(label.to_string())
            .font(crate::fonts::mono_font())
            .size(11.5)
            .color(fg),
    )
    .width(width)
    .center_x(width)
    .padding([3, 4])
    .style(move |theme| container::Style {
        background: bg,
        border: Border {
            color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
            width: 1.0,
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}
