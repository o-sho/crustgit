//! Logs 画面の UI 描画・レイアウト計算・日付ヘルパー。

use std::borrow::Cow;

use iced::mouse;
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, mouse_area, pick_list, row,
    scrollable, space, stack, text, text_input,
};
use iced::{Alignment, Background, Border, Element, Length, Pixels};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::views::components::table_utils::{
    FilesColTarget, app_default_font, col_resize_handle, ellipsized_text, measure_text_width,
};
use crate::views::{badge_container, compute_fixed_virtual_window, info_tooltip};

use super::data::{CommitEntry, LogFileChange, RefBadge, SearchKind};
use super::update::resolve_log_diff_revisions;
use super::{
    COMMIT_ROW_HEIGHT, CommitSyncStatus, DragTarget, FILE_ROW_HEIGHT, FileSortColumn, LogsViewApp,
    Message, SortDirection, SpecialViewMode, TargetOption, VIRTUAL_OVERSCAN_ROWS,
};

/// ウィンドウ幅と同列要素の実測幅から、Target ドロップダウンの適切な幅（px）を算出します。
pub(super) fn compute_target_dropdown_width(
    window_width: f32,
    has_scope_checkbox: bool,
    scope_label: &str,
    in_special_mode: bool,
    exit_label: &str,
) -> f32 {
    let font = app_default_font();
    let header_padding_x = 24.0;
    let target_label_w = measure_text_width("Target:", font, Pixels(13.0));
    let mut used = header_padding_x + target_label_w + 8.0;

    if has_scope_checkbox {
        let cb_text_w = measure_text_width(scope_label, font, Pixels(13.0));
        // spacing(8) + checkbox(15) + inner_spacing(8) + text + 安全余白(8)
        used += 8.0 + 15.0 + 8.0 + cb_text_w + 8.0;
    }

    if in_special_mode {
        let exit_text_w = measure_text_width(exit_label, font, Pixels(12.0));
        // spacing(8) + button padding_x(16) + text + 安全余白(8)
        used += 8.0 + 16.0 + exit_text_w + 8.0;
    }

    let available = (window_width - used).max(120.0);
    let preferred_max = if has_scope_checkbox { 320.0 } else { 360.0 };
    if available < 180.0 {
        available
    } else {
        available.clamp(180.0, preferred_max)
    }
}

impl LogsViewApp {
    /// Logs 画面全体のルートビューを構築します。
    ///
    /// 上部固定ヘッダー + 3ペイン構成（コミット一覧 / 詳細 / 変更ファイル一覧）と、
    /// その上に重なるオーバーレイ（コンテキストメニュー / 日付ダイアログ / アクションモーダル / 通知ダイアログ）を `stack` で合成します。
    pub(super) fn view(&self) -> Element<'_, Message> {
        let header = self.view_header();

        // 上段（コミット一覧）と中段（詳細）の境界スプリッター（ドラッグで高さ調整）
        let splitter_top = mouse_area(
            container(Space::new().height(Length::Fixed(5.0)))
                .width(Length::Fill)
                .style(|theme| container::Style {
                    background: Some(Background::Color(
                        crate::theme::ColorKey::SplitterHandle.from_iced(theme),
                    )),
                    ..Default::default()
                }),
        )
        .interaction(mouse::Interaction::ResizingVertically)
        .on_press(Message::SplitterPressed(DragTarget::SplitTopMid));

        // 中段（詳細）と下段（変更ファイル一覧）の境界スプリッター（ドラッグで高さ調整）
        let splitter_mid = mouse_area(
            container(Space::new().height(Length::Fixed(5.0)))
                .width(Length::Fill)
                .style(|theme| container::Style {
                    background: Some(Background::Color(
                        crate::theme::ColorKey::SplitterHandle.from_iced(theme),
                    )),
                    ..Default::default()
                }),
        )
        .interaction(mouse::Interaction::ResizingVertically)
        .on_press(Message::SplitterPressed(DragTarget::SplitMidBottom));

        // ベースとなる縦積みレイアウト（ヘッダー + 3ペイン）
        let selected_commits = self.selected_commits_oldest_to_newest();
        let main_col = column![
            header,
            container(self.view_commits_pane())
                .height(Length::Fixed(self.top_pane_height))
                .width(Length::Fill),
            splitter_top,
            container(self.view_detail_pane(&selected_commits))
                .height(Length::Fixed(self.mid_pane_height))
                .width(Length::Fill),
            splitter_mid,
            container(self.view_files_pane(&selected_commits))
                .height(Length::Fill)
                .width(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        // 表示中のオーバーレイを上から順に重ねる
        let mut layers: Vec<Element<'_, Message>> = vec![main_col.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu));
        }
        if let Some(d) = &self.date_dialog {
            layers.push(self.view_date_dialog(d));
        }
        if let Some(modal) = self.action_ctrl.view_modal(self.lang) {
            layers.push(modal.map(Message::ActionMsg));
        }
        if let Some(res_modal) = &self.result_modal {
            layers.push(self.view_result_modal(res_modal));
        }
        if let Some(msg) = &self.notice_dialog {
            layers.push(self.view_notice_dialog(msg));
        }
        if self.is_busy() {
            layers.push(crate::views::busy_overlay(tr(
                self.lang,
                TextKey::RunningLabel,
            )));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 上部固定ヘッダー（タイトル・パス・現在ブランチ・Target 選択・検索・日付フィルタ）を構築します。
    fn view_header(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();

        let title_row = row![
            text(icons::LOG.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Logs").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(self.anchor_path_display.as_str())
                .size(14)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderPath
                )),
            space::horizontal(),
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(14))
                .padding([3, 8])
                .on_press(Message::Refresh),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut branch_row = Row::new().spacing(8).align_y(Alignment::Center);
        branch_row = branch_row.push(text("Branch:").size(13));
        if self.header.is_detached {
            branch_row = branch_row.push(badge_container(
                text("Detached HEAD").size(12).color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextOnBadge,
                )),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
        } else {
            let br_name = if self.header.current_branch.is_empty() {
                "(loading...)".to_string()
            } else {
                self.header.current_branch.clone()
            };
            branch_row = branch_row.push(text(br_name).size(13).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BranchCurrent,
            )));
            if let Some(upstream) = &self.header.upstream_branch {
                let icon = text(icons::GLOBE.to_string())
                    .font(ICON_FONT)
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::GitRenamed,
                    ));
                branch_row = branch_row.push(info_tooltip(icon, format!("Upstream: {upstream}")));
                if let Some(badge) =
                    crate::views::ahead_behind_badge(self.header.ahead, self.header.behind)
                {
                    branch_row = branch_row.push(badge);
                }
            }
        }

        if let Some(special) = &self.header.special_status {
            branch_row = branch_row.push(badge_container(
                text(format!("! {:?}", special))
                    .size(12)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextOnBadge,
                    )),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
            ));
        }

        let in_special_mode = self.special_mode != SpecialViewMode::Normal;
        let is_target_truncated = self.cached_selected_target.label != self.target_ref;

        let mut target_row = Row::new().spacing(8).align_y(Alignment::Center);
        target_row = target_row.push(text("Target:").size(13));
        let target_control: Element<'_, Message> = if in_special_mode {
            button(
                text(format!("{} v", self.cached_selected_target.label))
                    .size(13)
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fixed(self.target_dropdown_width))
            .padding([3, 6])
            .into()
        } else {
            pick_list(
                self.cached_target_options.clone(),
                Some(self.cached_selected_target.clone()),
                |opt: TargetOption| Message::TargetChanged(opt.value),
            )
            .width(Length::Fixed(self.target_dropdown_width))
            .text_size(13)
            .text_line_height(1.1)
            .padding([3, 6])
            .handle(pick_list::Handle::Arrow {
                size: Some(Pixels(10.0)),
            })
            .into()
        };
        let target_control = if is_target_truncated {
            info_tooltip(target_control, self.target_ref.as_str())
        } else {
            target_control
        };
        target_row = target_row.push(target_control);
        if !self.rel_anchor.is_empty() {
            let mut scope_cb = checkbox(self.show_out_of_scope)
                .label(tr(self.lang, TextKey::ShowOutOfScope))
                .size(15)
                .text_size(13);
            if !in_special_mode {
                scope_cb = scope_cb.on_toggle(Message::ShowOutOfScopeToggled);
            }
            target_row = target_row.push(scope_cb);
        }
        if in_special_mode {
            target_row = target_row.push(space::horizontal());
            target_row = target_row.push(
                button(text(tr(self.lang, TextKey::ExitFocusedView)).size(12))
                    .padding([3, 8])
                    .on_press(Message::BackToNormalLogs),
            );
        }

        let search_kind_widget: Element<'_, Message> = if in_special_mode {
            button(text(format!("{} v", self.search_kind)).size(13))
                .padding([3, 6])
                .into()
        } else {
            pick_list(
                vec![
                    SearchKind::Message,
                    SearchKind::Author,
                    SearchKind::Hash,
                    SearchKind::Path,
                ],
                Some(self.search_kind),
                Message::SearchKindChanged,
            )
            .text_size(13)
            .text_line_height(1.1)
            .padding([3, 6])
            .handle(pick_list::Handle::Arrow {
                size: Some(Pixels(10.0)),
            })
            .into()
        };
        let mut search_input = text_input("Search commits...", &self.search_query)
            .size(13)
            .padding(crate::views::TEXT_INPUT_PADDING)
            .width(Length::Fixed(260.0));
        if !in_special_mode {
            search_input = search_input
                .on_input(Message::SearchQueryChanged)
                .on_submit(Message::SearchSubmitted);
        }
        let mut search_row = row![
            text("Search:").size(13),
            search_kind_widget,
            search_input,
            button(text("x").size(12))
                .padding([3, 8])
                .on_press_maybe((!in_special_mode).then_some(Message::ClearSearch)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        if self.search_kind == SearchKind::Path {
            let icon = text(icons::INFO.to_string())
                .font(ICON_FONT)
                .size(13)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextSecondary,
                ));
            search_row = search_row.push(info_tooltip(
                icon,
                tr(self.lang, TextKey::LogPathSearchTooltip),
            ));
        }

        let date_label = if self.start_date.is_empty() && self.end_date.is_empty() {
            "(All dates)".to_string()
        } else {
            format!("{} ~ {}", self.start_date, self.end_date)
        };
        let date_row = row![
            text("Date:").size(13),
            container(text(date_label).size(12))
                .padding([3, 10])
                .style(|theme| container::Style {
                    background: Some(Background::Color(
                        crate::theme::ColorKey::TooltipBg.from_iced(theme)
                    )),
                    border: Border {
                        color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
            button(
                text(icons::CALENDAR_RANGE.to_string())
                    .font(ICON_FONT)
                    .size(13)
            )
            .padding([3, 8])
            .on_press_maybe((!in_special_mode).then_some(Message::OpenDateDialog)),
            button(text("x").size(12))
                .padding([3, 8])
                .on_press_maybe((!in_special_mode).then_some(Message::ClearDateFilter)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(
            column![
                title_row,
                branch_row,
                target_row,
                row![search_row, Space::new().width(16), date_row].align_y(Alignment::Center),
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfacePanelBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
                width: 1.0,
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }

    /// 上段ペイン（コミット一覧のサマリーバー・列ヘッダー・一覧本体）を構築します。
    fn view_commits_pane(&self) -> Element<'_, Message> {
        let summary_text =
            if let (Some(newest), Some(oldest)) = (self.commits.first(), self.commits.last()) {
                format!(
                    "{} ~ {} ({} commits)",
                    oldest.date,
                    newest.date,
                    self.commits.len()
                )
            } else {
                "0 commits".to_string()
            };

        let mut summary_row = Row::new().spacing(8).align_y(Alignment::Center);
        summary_row = summary_row.push(text(summary_text).size(12).color(crate::theme::color(
            crate::theme::current_resolved_theme(),
            crate::theme::ColorKey::TextSecondary,
        )));
        summary_row = summary_row.push(space::horizontal());
        if self.commits.len() >= self.limit && self.special_mode == SpecialViewMode::Normal {
            summary_row = summary_row.push(
                button(text(tr(self.lang, TextKey::LoadMoreCommits)).size(11))
                    .padding([2, 8])
                    .on_press_maybe((!self.is_loading_logs).then_some(Message::LoadMoreCommits)),
            );
        }

        let col_header = container(
            row![
                text("Date").size(13).width(Length::Fixed(155.0)),
                text("Hash").size(13).width(Length::Fixed(138.0)),
                text("Author").size(13).width(Length::Fixed(120.0)),
                text("Message").size(13).width(Length::Fill),
            ]
            .spacing(6)
            .padding([3, 8]),
        )
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme),
            )),
            ..Default::default()
        });

        let base: Element<'_, Message> = if self.commits.is_empty() {
            if self.is_loading_logs {
                Space::new().width(Length::Fill).height(Length::Fill).into()
            } else {
                container(text(tr(self.lang, TextKey::NoCommitsFound)).size(13))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
        } else {
            self.view_commits_list()
        };

        let body: Element<'_, Message> = if self.is_loading_logs {
            let loading_overlay = crate::views::modal_backdrop(
                container(text(tr(self.lang, TextKey::LoadingLabel)).size(13))
                    .padding([8, 16])
                    .style(crate::views::card_container_style),
            );

            stack![base, loading_overlay]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            base
        };

        column![
            container(summary_row).padding([3, 8]).width(Length::Fill),
            col_header,
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// コミット一覧のスクロール可能なテーブル本体を構築します。
    ///
    /// 各行は Date / Hash（マージ記号・HEAD ピン・リモート・タグアイコン・同期状態背景色）/ Author / Message で構成され、
    /// 左クリックで選択、右クリックでコンテキストメニューを表示します。
    /// 仮想スクロールにより可視範囲（前後オーバースキャン付き）の行のみを生成し、上下を `Space` で埋めます。
    fn view_commits_list(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        let pin_color = crate::theme::color(resolved_theme, crate::theme::ColorKey::LogPinIcon);
        let remote_color =
            crate::theme::color(resolved_theme, crate::theme::ColorKey::LogRemoteIcon);
        let tag_color = crate::theme::color(resolved_theme, crate::theme::ColorKey::LogTagIcon);
        let total = self.commits.len();
        let vp_h = self
            .commits_viewport_height
            .max(self.top_pane_height)
            .max(100.0);
        let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
            total,
            COMMIT_ROW_HEIGHT,
            self.commits_scroll_offset_y,
            vp_h,
            VIRTUAL_OVERSCAN_ROWS,
        );

        let mut list = Column::new()
            .width(Length::Fill)
            .push(Space::new().height(Length::Fixed(top_spacer)));

        for idx in start..end {
            let c = &self.commits[idx];
            let is_sel = self.commit_selection.selected.contains(&idx);
            let sync = self.sync_map.get(&c.full_hash).copied();

            let is_first_parent = self.first_parent_hashes.contains(&c.full_hash);
            let marker = match (is_first_parent, c.is_merge()) {
                (true, false) => icons::COMMIT_MAINLINE,
                (true, true) => icons::COMMIT_MERGE_MAINLINE,
                (false, false) => icons::COMMIT_MERGED,
                (false, true) => icons::COMMIT_MERGE_MERGED,
            };
            let has_tag = c.refs.iter().any(|r| matches!(r, RefBadge::Tag(_)));
            let has_remote = c.refs.iter().any(|r| matches!(r, RefBadge::Remote(_)));
            let is_head = self.header.head_commit_hash.as_deref() == Some(c.full_hash.as_str());

            let marker_icon = container(text(marker.to_string()).font(ICON_FONT).size(12))
                .width(Length::Fixed(14.0))
                .center_x(Length::Fixed(14.0));

            let mut hash_row = Row::new().spacing(3).align_y(Alignment::Center);
            hash_row = hash_row.push(marker_icon);
            hash_row = hash_row.push(text(&c.short_hash).font(crate::fonts::mono_font()).size(13));
            if is_head {
                hash_row = hash_row.push(
                    text(icons::PIN.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(pin_color),
                );
            }
            if has_remote {
                hash_row = hash_row.push(
                    text(icons::GLOBE.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(remote_color),
                );
            }
            if has_tag {
                hash_row = hash_row.push(
                    text(icons::TAG.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(tag_color),
                );
            }

            let hash_cell = container(hash_row)
                .width(Length::Fixed(138.0))
                .padding([0, 4])
                .style(move |theme: &iced::Theme| {
                    let (bg, text_color) = match sync {
                        Some(CommitSyncStatus::Unpushed) => (
                            Some(crate::theme::ColorKey::LogUnpushedBg.from_iced(theme)),
                            Some(crate::theme::ColorKey::DiffAddText.from_iced(theme)),
                        ),
                        Some(CommitSyncStatus::Unpulled) => (
                            Some(crate::theme::ColorKey::LogUnpulledBg.from_iced(theme)),
                            Some(crate::theme::ColorKey::DiffDelText.from_iced(theme)),
                        ),
                        None => (None, None),
                    };
                    container::Style {
                        background: bg.map(Background::Color),
                        text_color,
                        border: Border {
                            radius: 3.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });

            let row_content = row![
                text(c.date.as_str())
                    .size(13)
                    .width(Length::Fixed(155.0))
                    .wrapping(text::Wrapping::None),
                hash_cell,
                ellipsized_text(&c.author_name)
                    .size(13.0)
                    .width(Length::Fixed(120.0)),
                ellipsized_text(&c.subject).size(13.0).width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .padding([0, 8]);

            let row_box = container(row_content)
                .width(Length::Fill)
                .height(Length::Fixed(COMMIT_ROW_HEIGHT))
                .align_y(Alignment::Center)
                .style(move |theme| container::Style {
                    background: if is_sel {
                        Some(Background::Color(
                            crate::theme::ColorKey::RowSelectedBg.from_iced(theme),
                        ))
                    } else {
                        None
                    },
                    ..Default::default()
                });

            list = list.push(
                mouse_area(row_box)
                    .on_press(Message::CommitClicked(idx))
                    .on_right_press(Message::CommitRightClicked(idx)),
            );
        }

        list = list.push(Space::new().height(Length::Fixed(bottom_spacer)));

        scrollable(list)
            .id(self.commits_scroll_id.clone())
            .on_scroll(Message::CommitsScrolled)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 中段ペイン（選択中コミットの詳細情報：ハッシュ・作成者・タグ/リモート・メッセージ・マージ内訳）を構築します。
    fn view_detail_pane<'a>(&'a self, selected: &[&'a CommitEntry]) -> Element<'a, Message> {
        let content: Element<'_, Message> = if selected.is_empty() {
            container(text(tr(self.lang, TextKey::NoCommitSelected)).size(13))
                .padding(8)
                .into()
        } else if selected.len() > 1 {
            container(text(format!("{} commits selected", selected.len())).size(13))
                .padding(8)
                .into()
        } else {
            let resolved_theme = crate::theme::current_resolved_theme();
            let c = selected[0];
            let mut col = Column::new().spacing(4).padding(8).width(Length::Fill);
            col = col.push(
                row![
                    text("Hash: ").size(13),
                    text(&c.full_hash).font(crate::fonts::mono_font()).size(13),
                    text(format!(" ({})", c.date)).size(13),
                ]
                .align_y(Alignment::Center),
            );
            col =
                col.push(text(format!("Author: {} <{}>", c.author_name, c.author_email)).size(13));

            let tags: Vec<&str> = c
                .refs
                .iter()
                .filter_map(|r| match r {
                    RefBadge::Tag(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect();
            if !tags.is_empty() {
                col = col.push(text(format!("Tags: {}", tags.join(", "))).size(13).color(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::GitAdded),
                ));
            }

            let remotes: Vec<&str> = c
                .refs
                .iter()
                .filter_map(|r| match r {
                    RefBadge::Remote(rm) => Some(rm.as_str()),
                    _ => None,
                })
                .collect();
            if !remotes.is_empty() {
                col = col.push(
                    text(format!("Remotes: {}", remotes.join(", ")))
                        .size(13)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::GitRenamed,
                        )),
                );
            }

            let subject = crate::git::output::sanitize_display_text(&c.subject);
            col = col.push(text(subject).size(13).font(crate::fonts::ui_bold_font()));
            let body_trimmed = c.body.trim_end();
            if !body_trimmed.trim().is_empty() {
                let body = crate::git::output::sanitize_display_text(body_trimmed);
                col = col.push(Space::new().height(Length::Fixed(4.0)));
                col = col.push(text(body).size(13));
            }

            if c.is_merge() && !self.merged_sub_commits.is_empty() {
                let secondary =
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary);
                col = col.push(
                    text(format!(
                        "Merged Commits ({}):",
                        self.merged_sub_commits.len()
                    ))
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextPrimary,
                    )),
                );
                for sub in &self.merged_sub_commits {
                    col = col.push(
                        row![
                            text("  ").size(12),
                            text(&sub.short_hash)
                                .font(crate::fonts::mono_font())
                                .size(12)
                                .color(secondary),
                            text(format!(
                                " ({}) {} - {}",
                                sub.date, sub.author_name, sub.subject
                            ))
                            .size(12)
                            .color(secondary),
                        ]
                        .align_y(Alignment::Center),
                    );
                }
            }

            scrollable(col)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|theme| container::Style {
                background: Some(Background::Color(
                    crate::theme::ColorKey::SurfacePanelBg.from_iced(theme),
                )),
                ..Default::default()
            })
            .into()
    }

    /// 変更ファイル一覧の対象カラムについて、表示中アイテムの最大描画幅（px）を実測して返します。
    pub(super) fn measure_files_col_max_width(&self, target: FilesColTarget) -> f32 {
        let font = app_default_font();
        let size = Pixels(13.0);
        let header_label = match target {
            FilesColTarget::File => "File",
            FilesColTarget::Directory => "Directory",
            FilesColTarget::Changes => "Changes",
        };
        let mut max_w = measure_text_width(header_label, font, size);
        for &orig_idx in &self.cached_filtered_files {
            if let Some(f) = self.commit_files.get(orig_idx) {
                let (display_file, dir_name, changes_str) = format_file_row_fields(f);
                let s = match target {
                    FilesColTarget::File => display_file.as_ref(),
                    FilesColTarget::Directory => dir_name.as_ref(),
                    FilesColTarget::Changes => changes_str.as_ref(),
                };
                let w = measure_text_width(s, font, size);
                if w > max_w {
                    max_w = w;
                }
            }
        }
        (max_w.ceil() + 12.0).max(60.0)
    }

    /// 下段ペイン（変更ファイル一覧のフィルタバー・列ヘッダー・ファイルリスト）を構築します。
    ///
    /// 行の左クリックで選択（ダブルクリックで Diff 起動）、右クリックでファイル用コンテキストメニューを表示します。
    fn view_files_pane(&self, selected_commits: &[&CommitEntry]) -> Element<'_, Message> {
        let is_single_merge = selected_commits.len() == 1 && selected_commits[0].is_merge();

        let mut filter_row = Row::new().spacing(8).align_y(Alignment::Center);
        filter_row = filter_row.push(text("Filter:").size(13));
        let mut filter_input = text_input("Filter files...", &self.file_filter)
            .size(13)
            .padding([3, 8])
            .width(Length::Fixed(180.0));
        if !self.is_loading_files {
            filter_input = filter_input.on_input(Message::FileFilterChanged);
        }
        filter_row = filter_row.push(filter_input);
        filter_row = filter_row.push(
            button(text("x").size(12))
                .padding([3, 6])
                .on_press_maybe((!self.is_loading_files).then_some(Message::ClearFileFilter)),
        );
        let (range_text, range_color_key) = if let Some(revs) = resolve_log_diff_revisions(
            selected_commits,
            self.merge_manual_only,
            self.multi_include_parent,
        ) {
            (
                format!("{} ~ {}", revs.left_label, revs.right_label),
                crate::theme::ColorKey::TextSecondary,
            )
        } else {
            ("- ~ -".to_string(), crate::theme::ColorKey::TextMuted)
        };
        let resolved_theme = crate::theme::current_resolved_theme();
        let range_color = crate::theme::color(resolved_theme, range_color_key);
        filter_row = filter_row.push(
            container(
                text(range_text)
                    .font(crate::fonts::mono_font())
                    .size(13)
                    .color(range_color)
                    .wrapping(text::Wrapping::None),
            )
            .padding([3, 8])
            .style(crate::views::panel_container_style),
        );
        if is_single_merge {
            let mut cb = checkbox(self.merge_manual_only)
                .label(tr(self.lang, TextKey::MergeResolutionOnly))
                .size(15)
                .text_size(13);
            if !self.is_loading_files {
                cb = cb.on_toggle(Message::MergeManualOnlyToggled);
            }
            filter_row = filter_row.push(cb);
        } else if selected_commits.len() > 1 {
            let mut cb = checkbox(self.multi_include_parent)
                .label(tr(self.lang, TextKey::IncludeDiffFromPrevCommit))
                .size(15)
                .text_size(13);
            if !self.is_loading_files {
                cb = cb.on_toggle(Message::MultiIncludeParentToggled);
            }
            filter_row = filter_row.push(info_tooltip(
                cb,
                tr(self.lang, TextKey::IncludeDiffFromPrevCommitTooltip),
            ));
        }

        let (file_w, dir_w, changes_w) = self.files_table_cols.effective_widths(self.window_width);
        let file_len = Length::Fixed(file_w);
        let dir_len = Length::Fixed(dir_w);
        let changes_len = Length::Fixed(changes_w);
        let row_width = Length::Fixed(self.files_table_cols.row_total_width(self.window_width));

        let sort_header =
            |label: &'static str, col: FileSortColumn, width: Length| -> Element<'_, Message> {
                let icon_el: Option<Element<'_, Message>> = match self.file_sort {
                    Some((c, SortDirection::Asc)) if c == col => Some(
                        text(icons::CHEVRON_UP.to_string())
                            .font(ICON_FONT)
                            .size(12)
                            .into(),
                    ),
                    Some((c, SortDirection::Desc)) if c == col => Some(
                        text(icons::CHEVRON_DOWN.to_string())
                            .font(ICON_FONT)
                            .size(12)
                            .into(),
                    ),
                    _ => None,
                };
                let mut r = row![text(label).size(13).wrapping(text::Wrapping::None)]
                    .spacing(4)
                    .align_y(Alignment::Center);
                if let Some(ic) = icon_el {
                    r = r.push(ic);
                }
                let header_box = container(r).width(width).align_y(Alignment::Center);
                if self.is_loading_files {
                    header_box.into()
                } else {
                    mouse_area(header_box)
                        .interaction(mouse::Interaction::Pointer)
                        .on_press(Message::FilesSortClicked(col))
                        .into()
                }
            };

        let col_header_row = container(
            row![
                text("St")
                    .size(13)
                    .width(Length::Fixed(28.0))
                    .wrapping(text::Wrapping::None),
                Space::new().width(Length::Fixed(6.0)),
                sort_header("File", FileSortColumn::File, file_len),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::File)),
                sort_header("Directory", FileSortColumn::Directory, dir_len),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::Directory)),
                text("Changes")
                    .size(13)
                    .width(changes_len)
                    .wrapping(text::Wrapping::None),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::Changes)),
            ]
            .spacing(0)
            .align_y(Alignment::Center)
            .padding([3, 8]),
        )
        .width(row_width)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme),
            )),
            ..Default::default()
        });

        let col_header = scrollable(col_header_row)
            .id(self.files_table_cols.header_scroll_id.clone())
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .width(Length::Fill);

        let base: Element<'_, Message> = if self.is_loading_files
            && self.cached_filtered_files.is_empty()
        {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        } else if is_single_merge && self.merge_manual_only && self.cached_filtered_files.is_empty()
        {
            container(text(tr(self.lang, TextKey::NoMergeResolutionChanges)).size(13))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else {
            let total = self.cached_filtered_files.len();
            let est_files_pane_h =
                (self.window_height - 150.0 - self.top_pane_height - self.mid_pane_height - 10.0)
                    .max(100.0);
            let vp_h = self.files_viewport_height.max(est_files_pane_h);
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                total,
                FILE_ROW_HEIGHT,
                self.files_scroll_offset_y,
                vp_h,
                VIRTUAL_OVERSCAN_ROWS,
            );

            let mut list = Column::new()
                .width(row_width)
                .push(Space::new().height(Length::Fixed(top_spacer)));

            let secondary_color =
                crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary);

            for &orig_idx in &self.cached_filtered_files[start..end] {
                let f = &self.commit_files[orig_idx];
                let is_sel = self.file_selection.selected.contains(&orig_idx);
                let (display_file, dir_name, changes_str) = format_file_row_fields(f);

                let row_content = row![
                    text(f.status.as_str())
                        .size(13)
                        .width(Length::Fixed(28.0))
                        .wrapping(text::Wrapping::None),
                    ellipsized_text(display_file).size(13.0).width(file_len),
                    ellipsized_text(dir_name)
                        .size(13.0)
                        .width(dir_len)
                        .color(secondary_color),
                    ellipsized_text(changes_str).size(13.0).width(changes_len),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .padding([0, 8]);

                let row_box = container(row_content)
                    .width(row_width)
                    .height(Length::Fixed(FILE_ROW_HEIGHT))
                    .align_y(Alignment::Center)
                    .style(move |theme| container::Style {
                        background: if is_sel {
                            Some(Background::Color(
                                crate::theme::ColorKey::RowSelectedBg.from_iced(theme),
                            ))
                        } else {
                            None
                        },
                        ..Default::default()
                    });

                list = list.push(
                    mouse_area(row_box)
                        .on_press(Message::FileClicked(orig_idx))
                        .on_right_press(Message::FileRightClicked(orig_idx)),
                );
            }

            list = list.push(Space::new().height(Length::Fixed(bottom_spacer)));

            scrollable(list)
                .id(self.files_scroll_id.clone())
                .direction(scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::default(),
                    horizontal: scrollable::Scrollbar::default(),
                })
                .on_scroll(Message::FilesScrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let body: Element<'_, Message> = if self.is_loading_files {
            let loading_overlay = crate::views::modal_backdrop(
                container(text(tr(self.lang, TextKey::LoadingLabel)).size(13))
                    .padding([8, 16])
                    .style(crate::views::card_container_style),
            );

            stack![base, loading_overlay]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            base
        };

        column![
            container(filter_row).padding([4, 8]).width(Length::Fill),
            col_header,
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

/// 変更ファイル一覧の1行分の表示文字列（表示ファイル名, ディレクトリ名, 変更数）を生成します。
///
/// 不要な `String` 確保を避けるため、借用または静的文字列で済む項目は `Cow::Borrowed` を返します。
pub(super) fn format_file_row_fields(
    f: &LogFileChange,
) -> (Cow<'_, str>, Cow<'_, str>, Cow<'_, str>) {
    let (file_name, dir_name) = match f.path.rsplit_once('/') {
        Some((d, _)) => {
            let split_at = d.len() + 1;
            (&f.path[split_at..], Cow::Borrowed(&f.path[..split_at]))
        }
        None => (f.path.as_str(), Cow::Borrowed("")),
    };
    let display_file = if let Some(old) = &f.old_path {
        Cow::Owned(format!("{file_name} [<- {old}]"))
    } else {
        Cow::Borrowed(file_name)
    };
    let changes_str = if f.is_submodule {
        Cow::Borrowed("Submodule")
    } else if f.is_binary {
        Cow::Borrowed("Binary")
    } else {
        Cow::Owned(format!(
            "+{} / -{}",
            f.added.unwrap_or(0),
            f.deleted.unwrap_or(0)
        ))
    };
    (display_file, dir_name, changes_str)
}

pub(super) use super::date_modal::{parse_ymd, today_ym};
