//! Logs 画面の UI 描画・レイアウト計算・日付ヘルパー。

use std::borrow::Cow;

use iced::mouse;
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, mouse_area, pick_list, row, rule,
    scrollable, space, stack, text, text_input,
};
use iced::{Alignment, Background, Border, Element, Length, Pixels};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::settings::DiffMergeToolKind;
use crate::views::components::table_utils::{
    FilesColTarget, app_default_font, col_resize_handle, ellipsized_text, measure_text_width,
};
use crate::views::{
    badge_container, compute_fixed_virtual_window, icon_menu_button, info_tooltip,
    lazy_info_tooltip,
};

use super::actions::{ActionResultStatus, ActionStepStatus};
use super::data::{CommitEntry, LogFileChange, RefBadge, SearchKind};
use super::update::resolve_log_diff_revisions;
use super::{
    COMMIT_ROW_HEIGHT, CommitSyncStatus, ContextMenuState, DatePickerState, DatePickerTarget,
    DateRangeDialogState, DragTarget, FILE_ROW_HEIGHT, FileSortColumn, LogsViewApp, Message,
    ResultModalState, SortDirection, SpecialViewMode, TargetOption, VIRTUAL_OVERSCAN_ROWS,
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
                container(text("Loading commits...").size(13))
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
                container(text("Loading files...").size(13))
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

    /// コミット行またはファイル行の右クリック時に表示するコンテキストメニューを構築します。
    ///
    /// 選択数・マージコミット有無・ロック状態（リベース中等）に応じて表示項目を動的に切り替えます。
    /// メニュー外をクリックすると `Message::CloseContextMenu` で閉じます。
    fn view_context_menu(&self, menu: &ContextMenuState) -> Element<'_, Message> {
        let mut items = Column::new().spacing(2).width(270);
        let pos = match menu {
            ContextMenuState::Commit { pos } => {
                let selected = self.selected_commits_oldest_to_newest();
                let is_single = selected.len() == 1;
                let busy = self.action_ctrl.is_busy();
                let locked = self.header.special_status.is_some() || busy;
                let is_head_branch =
                    self.target_ref == "HEAD" || self.target_ref == self.header.current_branch;
                let can_cherry_pick = !locked
                    && !selected.iter().any(|c| c.is_merge())
                    && self.action_ctrl.is_ancestor_cache_ready()
                    && !self.action_ctrl.cached_any_ancestor();

                if is_single {
                    let c = selected[0];
                    let mut has_git_ops = false;
                    if !locked {
                        has_git_ops = true;
                        if can_cherry_pick {
                            items = items.push(icon_menu_button(
                                icons::GIT_COMMIT,
                                "Cherry-pick",
                                Message::OpenActionCherryPick,
                            ));
                        }
                        items = items.push(icon_menu_button(
                            icons::GIT_BRANCH,
                            "Create new branch...",
                            Message::OpenActionCreateBranch,
                        ));
                        if is_head_branch && self.action_ctrl.cached_all_ancestors() {
                            items = items.push(icon_menu_button(
                                icons::REVERT,
                                "Revert",
                                Message::OpenActionRevert,
                            ));
                        }
                        if is_head_branch && self.action_ctrl.cached_single_on_first_parent() {
                            items = items.push(icon_menu_button(
                                icons::BACKUP_RESTORE,
                                "Reset",
                                Message::OpenActionReset,
                            ));
                        }
                        if is_head_branch
                            && self.action_ctrl.cached_all_ancestors()
                            && self.action_ctrl.cached_single_on_first_parent()
                            && !c.is_merge()
                        {
                            items = items.push(icon_menu_button(
                                icons::PENCIL,
                                "Edit Message",
                                Message::OpenActionEditMessage,
                            ));
                        }
                    }
                    if !busy {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::TAG,
                            "Create Tag",
                            Message::OpenActionCreateTag,
                        ));
                        if c.refs.iter().any(|r| matches!(r, RefBadge::Tag(_))) {
                            items = items.push(icon_menu_button(
                                icons::TRASH,
                                "Delete Tag",
                                Message::OpenActionDeleteTag,
                            ));
                        }
                    }

                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }

                    items = items.push(icon_menu_button(
                        icons::LOG,
                        "Show surrounding commits",
                        Message::ShowSurrounding(c.full_hash.clone()),
                    ));
                    if c.is_merge() {
                        items = items.push(icon_menu_button(
                            icons::MERGE,
                            "Show merged commits",
                            Message::ShowMergedCommits(c.full_hash.clone()),
                        ));
                    }
                    if c.parents.len() == 1 {
                        let p = &c.parents[0];
                        let short: String = p.chars().take(7).collect();
                        items = items.push(icon_menu_button(
                            icons::ARROW_LEFT,
                            format!("Move to Parent ({short})"),
                            Message::MoveToParentCommit(p.clone()),
                        ));
                    } else {
                        for (idx, p) in c.parents.iter().enumerate() {
                            let short: String = p.chars().take(7).collect();
                            let label = if idx == 0 {
                                format!("Move to Mainline Parent ({short})")
                            } else if idx == 1 && c.parents.len() == 2 {
                                format!("Move to Merged Parent ({short})")
                            } else {
                                format!("Move to Merged Parent {idx} ({short})")
                            };
                            items = items.push(icon_menu_button(
                                icons::ARROW_LEFT,
                                label,
                                Message::MoveToParentCommit(p.clone()),
                            ));
                        }
                    }

                    items = items.push(rule::horizontal(1));

                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Hash",
                        Message::CopyHash(c.full_hash.clone()),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Details",
                        Message::CopyDetailsSelected,
                    ));
                } else if !selected.is_empty() {
                    let mut has_git_ops = false;
                    if can_cherry_pick {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::GIT_COMMIT,
                            "Cherry-pick",
                            Message::OpenActionCherryPick,
                        ));
                    }
                    if !locked
                        && is_head_branch
                        && self.action_ctrl.cached_all_ancestors()
                        && !selected.iter().any(|c| c.is_merge())
                    {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::REVERT,
                            "Revert",
                            Message::OpenActionRevert,
                        ));
                    }
                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }
                    let hashes: Vec<&str> = selected.iter().map(|c| c.full_hash.as_str()).collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Hash",
                        Message::CopyHash(hashes.join("\n")),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Details",
                        Message::CopyDetailsSelected,
                    ));
                }
                *pos
            }
            ContextMenuState::File { pos } => {
                let locked = self.header.special_status.is_some() || self.action_ctrl.is_busy();
                let selected_files: Vec<(usize, &LogFileChange)> = self
                    .file_selection
                    .selected
                    .iter()
                    .filter_map(|&idx| self.commit_files.get(idx).map(|f| (idx, f)))
                    .collect();

                if !selected_files.is_empty() {
                    let is_single = selected_files.len() == 1;
                    let is_builtin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn;
                    let can_diff = is_single && (!is_builtin || !selected_files[0].1.is_binary);
                    let can_blame = is_single
                        && !selected_files[0].1.is_deleted()
                        && !selected_files[0].1.is_submodule;
                    let has_restorable_file = selected_files
                        .iter()
                        .any(|(_, f)| !f.is_deleted() && !f.is_submodule);

                    let mut has_primary_group = false;
                    if can_diff {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::DIFF,
                            "Diff",
                            Message::FileDoubleClicked(selected_files[0].0),
                        ));
                    }
                    if !locked && has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::BACKUP_RESTORE,
                            "Restore",
                            Message::OpenActionRestoreFiles,
                        ));
                    }
                    if has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::EXPORT,
                            "Export...",
                            Message::ExportSelectedFiles,
                        ));
                    }

                    let has_secondary_group = is_single;
                    if has_primary_group && has_secondary_group {
                        items = items.push(rule::horizontal(1));
                    }

                    if is_single {
                        items = items.push(icon_menu_button(
                            icons::LOG,
                            "Log",
                            Message::OpenFileHistory(selected_files[0].1.path.clone()),
                        ));
                    }
                    if can_blame {
                        items = items.push(icon_menu_button(
                            icons::BLAME,
                            "Blame",
                            Message::BlameSelectedFile(selected_files[0].1.path.clone()),
                        ));
                    }
                    if is_single {
                        items = items.push(icon_menu_button(
                            icons::FILE_DIRECTORY,
                            "Open in Explorer",
                            Message::OpenContainingFolder,
                        ));
                    }

                    if has_primary_group || has_secondary_group {
                        items = items.push(rule::horizontal(1));
                    }

                    let rel_paths: Vec<&str> = selected_files
                        .iter()
                        .map(|(_, f)| f.path.as_str())
                        .collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Relative Path",
                        Message::CopyHash(rel_paths.join("\n")),
                    ));
                    let full_paths: Vec<String> = selected_files
                        .iter()
                        .map(|(_, f)| {
                            self.working_dir
                                .join(&f.path)
                                .to_string_lossy()
                                .into_owned()
                        })
                        .collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Full Path",
                        Message::CopyHash(full_paths.join("\n")),
                    ));
                }
                *pos
            }
        };

        let menu_box = container(items).padding(4).style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::MenuBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        });

        let positioned = column![
            Space::new().height(Length::Fixed(pos.y.min(440.0))),
            row![
                Space::new().width(Length::Fixed(
                    pos.x.min((self.window_width - 236.0).max(0.0))
                )),
                menu_box
            ],
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        mouse_area(positioned)
            .on_press(Message::CloseContextMenu)
            .on_right_press(Message::CloseContextMenu)
            .into()
    }

    /// 日付範囲指定モーダルダイアログ（From / To 入力欄とカレンダーピッカー起動ボタン）を構築します。
    fn view_date_dialog(&self, d: &DateRangeDialogState) -> Element<'_, Message> {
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

    /// ステップ別操作結果モーダル（詳細出力・コピー・`[Changes を開く]` 付き）を構築します。
    ///
    /// `modal_backdrop`（`ModalBlocker`）でラップすることで、背面 Logs 画面へのイベント貫通を遮断します。
    fn view_result_modal<'a>(&self, state: &'a ResultModalState) -> Element<'a, Message> {
        use crate::theme::{ColorKey, color};

        let resolved = crate::theme::current_resolved_theme();
        let summary = &state.summary;
        let (title_key, badge_bg, badge_icon, badge_text) = match summary.status {
            ActionResultStatus::Success => (
                ColorKey::TextSuccess,
                ColorKey::BadgeSuccessBg,
                icons::CHECK,
                TextKey::ResultStatusSuccess,
            ),
            ActionResultStatus::Conflict => (
                ColorKey::TextWarning,
                ColorKey::BadgeWarningBg,
                icons::WARNING,
                TextKey::ResultStatusConflict,
            ),
            ActionResultStatus::Partial => (
                ColorKey::TextWarning,
                ColorKey::BadgeWarningBg,
                icons::WARNING,
                TextKey::ResultStatusPartial,
            ),
            ActionResultStatus::Failed => (
                ColorKey::TextError,
                ColorKey::BadgeErrorBg,
                icons::WARNING,
                TextKey::ResultStatusFailed,
            ),
            ActionResultStatus::Info => (
                ColorKey::TextPrimary,
                ColorKey::BadgeInfoBg,
                icons::INFO,
                TextKey::ResultStatusInfo,
            ),
        };

        let title_row = row![
            text(summary.title.as_str())
                .size(16)
                .color(color(resolved, title_key)),
            badge_container(
                row![
                    text(badge_icon.to_string()).font(ICON_FONT).size(11),
                    text(tr(self.lang, badge_text)).size(11),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                color(resolved, badge_bg),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let modal_width = (self.window_width - 48.0).clamp(360.0, 520.0);
        let summary_box = container(
            scrollable(
                container(
                    text(summary.summary_line.as_str())
                        .size(13)
                        .wrapping(text::Wrapping::WordOrGlyph),
                )
                .width(Length::Fill)
                .padding(iced::Padding {
                    top: 0.0,
                    right: 12.0,
                    bottom: 2.0,
                    left: 0.0,
                }),
            )
            .width(Length::Fill)
            .height(Length::Shrink),
        )
        .width(Length::Fill)
        .max_height(140.0);

        let mut content = Column::new()
            .spacing(10)
            .width(Length::Fill)
            .push(summary_box);

        if !summary.steps.is_empty() {
            content = content.push(self.view_result_steps(&summary.steps));
        }
        if let Some(detail) = summary
            .detail_output
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            content = content.push(self.view_result_detail(detail, state.details_expanded));
        }

        let scroll_body = container(
            scrollable(content)
                .width(Length::Fill)
                .height(Length::Shrink),
        )
        .width(Length::Fill)
        .max_height((self.window_height - 140.0).max(160.0));

        let mut body = Column::new()
            .spacing(10)
            .width(Length::Fixed(modal_width))
            .push(title_row)
            .push(scroll_body);

        let mut footer = Row::new().spacing(8).align_y(Alignment::Center);
        let copy_btn = if state.copied {
            let copied_label = tr(self.lang, TextKey::CopiedLabel);
            let success_color = color(resolved, ColorKey::TextSuccess);
            let btn = button(
                text(icons::CHECK.to_string())
                    .font(ICON_FONT)
                    .size(14)
                    .color(success_color),
            )
            .padding([5, 10])
            .style(button::secondary)
            .on_press(Message::CopyResultSummary);
            iced::widget::tooltip(
                btn,
                container(text(copied_label).size(12))
                    .padding([4, 8])
                    .style(crate::views::components::styles::tooltip_container_style),
                iced::widget::tooltip::Position::Top,
            )
            .into()
        } else {
            crate::views::copy_icon_button(
                tr(self.lang, TextKey::CopyButton),
                Message::CopyResultSummary,
            )
        };
        footer = footer.push(copy_btn);
        if state.copied {
            footer = footer.push(
                text(tr(self.lang, TextKey::CopiedLabel))
                    .size(12)
                    .color(color(resolved, ColorKey::TextSuccess)),
            );
        }
        footer = footer.push(space::horizontal());
        if summary.offer_open_changes {
            footer = footer.push(
                button(text(tr(self.lang, TextKey::OpenChangesButton)).size(13))
                    .padding([6, 14])
                    .style(button::primary)
                    .on_press(Message::OpenChangesFromResult),
            );
        }
        footer = footer.push(
            button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                .padding([6, 14])
                .on_press(Message::CloseResultModal),
        );
        body = body.push(footer);

        let card = container(body)
            .padding(16)
            .style(crate::views::card_container_style);

        crate::views::modal_backdrop(card)
    }

    fn view_result_steps<'a>(
        &self,
        steps: &'a [super::actions::ActionStepResult],
    ) -> Element<'a, Message> {
        use crate::theme::{ColorKey, color};

        let resolved = crate::theme::current_resolved_theme();
        let mut step_list = Column::new()
            .spacing(4)
            .padding(iced::Padding {
                top: 8.0,
                right: 14.0,
                bottom: 8.0,
                left: 8.0,
            })
            .width(Length::Fill);
        for step in steps {
            let (bg_key, fg_key) = match step.status {
                ActionStepStatus::Succeeded => (ColorKey::BadgeSuccessBg, ColorKey::TextPrimary),
                ActionStepStatus::Conflict => (ColorKey::BadgeWarningBg, ColorKey::TextPrimary),
                ActionStepStatus::Failed => (ColorKey::BadgeErrorBg, ColorKey::TextPrimary),
                ActionStepStatus::Pending => (ColorKey::BadgeNeutralBg, ColorKey::TextMuted),
            };
            let mut r = Row::new()
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .push(
                    badge_container(
                        text(step.status.label(self.lang)).size(11),
                        color(resolved, bg_key),
                    )
                    .width(Length::Fixed(82.0))
                    .center_x(Length::Fixed(82.0)),
                );
            if !step.id.is_empty() {
                r = r.push(
                    text(step.id.as_str())
                        .font(crate::fonts::mono_font())
                        .size(12)
                        .color(color(resolved, fg_key)),
                );
            }
            let label_text = ellipsized_text(step.label.as_str())
                .size(12.0)
                .width(Length::Fill)
                .color(color(resolved, fg_key));
            r = r.push(lazy_info_tooltip(label_text, step.label.as_str()));
            step_list = step_list.push(r);
        }
        container(
            scrollable(step_list)
                .width(Length::Fill)
                .height(Length::Shrink),
        )
        .width(Length::Fill)
        .max_height(180.0)
        .style(crate::views::panel_container_style)
        .into()
    }

    fn view_result_detail<'a>(&self, detail: &'a str, expanded: bool) -> Element<'a, Message> {
        use crate::theme::{ColorKey, color};

        let resolved = crate::theme::current_resolved_theme();
        let toggle_label = if expanded {
            format!("▼ {}", tr(self.lang, TextKey::ResultHideDetails))
        } else {
            format!("▶ {}", tr(self.lang, TextKey::ResultShowDetails))
        };
        let mut col = Column::new().spacing(6).push(
            button(text(toggle_label).size(12))
                .padding([3, 8])
                .style(crate::views::components::styles::flat_button_style)
                .on_press(Message::ToggleResultDetails),
        );
        if expanded {
            col = col.push(
                container(
                    scrollable(
                        container(
                            text(detail)
                                .font(crate::fonts::mono_font())
                                .size(12)
                                .wrapping(text::Wrapping::WordOrGlyph)
                                .color(color(resolved, ColorKey::ConsoleDefaultText)),
                        )
                        .width(Length::Fill)
                        .padding(iced::Padding {
                            top: 0.0,
                            right: 14.0,
                            bottom: 4.0,
                            left: 0.0,
                        }),
                    )
                    .width(Length::Fill)
                    .height(Length::Shrink),
                )
                .padding(8)
                .width(Length::Fill)
                .max_height(160.0)
                .style(|theme| container::Style {
                    background: Some(Background::Color(ColorKey::ConsoleBg.from_iced(theme))),
                    border: Border {
                        color: ColorKey::ConsoleBorder.from_iced(theme),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
            );
        }
        col.into()
    }

    /// 通知・エラーメッセージ表示用のモーダルダイアログ（コピーボタン・閉じるボタン付き）を構築します。
    fn view_notice_dialog<'a>(&self, msg: &'a str) -> Element<'a, Message> {
        crate::views::message_modal(
            crate::views::ModalSeverity::Warning,
            tr(self.lang, TextKey::NoticeTitle),
            container(scrollable(text(msg).size(13)).height(Length::Shrink)).max_height(240.0),
            420.0,
            Some(crate::views::ModalCopy {
                tooltip_label: tr(self.lang, TextKey::CopyButton),
                on_press: Message::CopyNotice,
            }),
            vec![
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .padding([6, 16])
                    .on_press(Message::CloseNotice)
                    .into(),
            ],
        )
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
fn weekday_sunday_zero(year: i32, month: u32, day: u32) -> u32 {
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
