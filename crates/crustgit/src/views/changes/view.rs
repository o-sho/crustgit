//! Changes 画面の Elm `view` / `subscription`・各セクション描画・スタイル定義。

use std::borrow::Cow;

use iced::widget::{
    button, checkbox, column, container, mouse_area, row, rule, scrollable, space, stack, text,
    text_editor, text_input, Column, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{icons, ICON_FONT};
use crate::git::status::SpecialStatus;
use crate::i18n::{tr, TextKey};
use crate::views::{badge_container, icon_menu_button, store_last_cursor};

use super::data::FileChange;
use super::update::{
    is_dirty_only_submodule, is_unstaged_revertable, short_submodule_commit,
};
use super::{
    matches_filter, ActiveModal, ActiveTab, CachedRow, ChangesApp, ContextMenuState,
    ContextSection, Message, ResolveMode, HEADER_ROW_HEIGHT, HEADER_TOP_MARGIN,
    LIST_VERTICAL_PADDING, ROW_HEIGHT,
};

impl ChangesApp {
    /// キーボード修飾キー・マウス座標・ウィンドウイベントのサブスクリプション。
    ///
    /// 通常時の `CursorMoved` は最新座標を `LAST_CURSOR_PACKED` に保存するだけに留めて
    /// `update()` / `view()` 再構築を抑止し、スプリッタードラッグ中のみ `Message` として流します。
    pub fn subscription(&self) -> iced::Subscription<Message> {
        let events = if self.dragging_editor_splitter {
            iced::event::listen_with(listen_events_dragging)
        } else {
            iced::event::listen_with(listen_events_idle)
        };
        let close_sub = iced::window::close_requests().map(Message::WindowCloseRequested);
        iced::Subscription::batch([events, close_sub])
    }

    /// Elm `view` 関数（3層レイアウト + コンテキストメニュー + モーダル）。
    pub fn view(&self) -> Element<'_, Message> {
        // 画面の3層構造（ヘッダー / ファイル一覧 / フッター）を構築
        let header = self.view_header();
        let list = self.view_file_list();
        let mut main_col = column![header, list]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill);
        if self.active_tab != ActiveTab::Ignored {
            main_col = main_col.push(self.view_footer());
        }

        // ベース画面全体
        let base = container(main_col)
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill);

        // オーバーレイ層: コンテキストメニューとモーダルを必要に応じて重ねる
        let mut layers: Vec<Element<'_, Message>> = vec![base.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu));
        }
        if let Some(modal) = &self.active_modal {
            layers.push(self.view_modal(modal));
        }
        if self.busy {
            layers.push(crate::views::busy_overlay(
                tr(self.lang(), TextKey::RunningLabel),
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 画面上部のヘッダー領域（タイトル・ブランチ情報・特殊状態・フィルタ行）を描画します。
    fn view_header(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let resolved_theme = crate::theme::current_resolved_theme();

        // 1行目: アイコン・画面タイトル・リポジトリパス・ローディング表示
        let mut row1 = row![
            text(icons::GIT_BRANCH_STAGED_CHANGES.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Changes").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(self.working_dir_display.as_str())
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if self.loading || self.busy {
            row1 = row1.push(space::horizontal()).push(
                text(crate::i18n::tr(lang, crate::i18n::TextKey::LoadingLabel))
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
            );
        }

        // 2行目: 現在のブランチ名・Upstream・Ahead/Behind・Detached HEAD・Stash/Refresh ボタン
        let branch_label = if self.snapshot.branch.label.is_empty() {
            "HEAD"
        } else {
            self.snapshot.branch.label.as_str()
        };

        let mut row2 = row![
            text("Branch:").size(13),
            text(branch_label)
                .size(13)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::BranchCurrent)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(upstream) = &self.snapshot.branch.upstream_branch {
            let icon = container(
                text(icons::GLOBE.to_string())
                    .font(ICON_FONT)
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::GitRenamed,
                    )),
            )
            .center_x(22.0)
            .center_y(20.0);
            row2 = row2.push(crate::views::info_tooltip(icon, format!("Upstream: {upstream}")));
        }

        if let Some(badge) = crate::views::ahead_behind_badge(
            self.snapshot.branch.ahead as usize,
            self.snapshot.branch.behind as usize,
        ) {
            row2 = row2.push(badge);
        }

        if self.snapshot.branch.is_detached {
            row2 = row2.push(badge_container(
                row![
                    text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                    text("DETACHED HEAD").size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
        }

        let can_stash = !self.busy
            && self.snapshot.special_status.is_none()
            && self.snapshot.unmerged.is_empty()
            && (!self.snapshot.staged.is_empty() || !self.snapshot.unstaged.is_empty());
        let mut stash_btn = button(text("Stash...").size(12)).padding([3, 8]);
        if can_stash {
            stash_btn = stash_btn.on_press(Message::OpenStashTodo);
        }

        row2 = row2
            .push(space::horizontal())
            .push(stash_btn)
            .push(
                button(
                    text(format!("Stashes ({})", self.snapshot.stashes.len())).size(12),
                )
                .padding([3, 8])
                .on_press(Message::OpenStashManagerTodo),
            )
            .push(
                button(
                    row![
                        text(icons::LOG.to_string()).font(ICON_FONT).size(13),
                        text("Log").size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([3, 8])
                .on_press(Message::OpenLog),
            )
            .push(
                button(
                    text(icons::REFRESH.to_string()).font(ICON_FONT).size(13),
                )
                .padding([3, 8])
                .on_press(Message::Refresh),
            );

        let mut header_col = column![row1, row2].spacing(8);

        // 3行目（条件付き）: Merge/Rebase 等の特殊状態や index.lock 警告と操作ボタン
        if self.snapshot.special_status.is_some() || self.snapshot.index_lock_path.is_some() {
            let mut status_row = row![text("Status:").size(13)]
                .spacing(6)
                .align_y(Alignment::Center);

            if let Some(st) = self.snapshot.special_status {
                let label = match st {
                    SpecialStatus::Merging => "MERGING",
                    SpecialStatus::CherryPicking => "CHERRY-PICKING",
                    SpecialStatus::Reverting => "REVERTING",
                    SpecialStatus::Rebasing => "REBASING",
                };
                status_row = status_row
                    .push(badge_container(
                        row![
                            text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                            text(label).size(12),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                    ))
                    .push({
                        let mut abort_btn = button(text("Abort").size(12)).padding([2, 8]);
                        if !self.busy {
                            abort_btn = abort_btn.on_press(Message::RequestAbortSpecialState);
                        }
                        abort_btn
                    })
                    .push({
                        let mut continue_btn = button(text("Continue").size(12)).padding([2, 8]);
                        if self.snapshot.unmerged.is_empty() && !self.busy {
                            continue_btn = continue_btn.on_press(Message::ContinueSpecialState);
                        }
                        continue_btn
                    });
            }

            if self.snapshot.index_lock_path.is_some() {
                status_row = status_row
                    .push(badge_container(
                        row![
                            text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                            text("index.lock").size(12),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                    ))
                    .push({
                        let mut unlock_btn = button(
                            text(crate::i18n::tr(lang, crate::i18n::TextKey::UnlockButton)).size(12),
                        )
                        .padding([2, 6]);
                        if !self.busy {
                            unlock_btn = unlock_btn.on_press(Message::RequestRemoveIndexLock);
                        }
                        unlock_btn
                    });
            }

            header_col = header_col.push(status_row);
        }

        let row3 = self.view_header_filter_row();
        let tab_bar = self.view_tab_bar();
        header_col = header_col.push(row3).push(tab_bar);

        container(header_col)
            .width(Length::Fill)
            .into()
    }
}


impl ChangesApp {
    /// ヘッダーのファイルフィルタ入力欄を描画します。
    fn view_header_filter_row(&self) -> Element<'_, Message> {
        let lang = self.lang();
        row![
            // ファイルパス絞り込み用のテキスト入力欄
            text_input(tr(lang, TextKey::FilterFilesPlaceholder), &self.filter_text)
                .on_input(Message::FilterChanged)
                .width(Length::Fill)
                .size(13),
            // フィルタ入力のクリアボタン
            button(text("x").size(11))
                .padding([3, 6])
                .on_press(Message::FilterChanged(String::new())),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    /// `Ignored` タブの表示ラベルを返します（未取得: `(-)`、初回取得中: `(...)`、取得後: `(N)`）。
    pub(super) fn ignored_tab_label(&self) -> String {
        if self.ignored_fetched {
            format!("Ignored ({})", self.filtered_ignored_count)
        } else if self.ignored_loaded {
            "Ignored (...)".to_string()
        } else {
            "Ignored (-)".to_string()
        }
    }

    /// ヘッダー最下段のタブバー（`Unmerged` / `Staged/Unstaged` / `Ignored`）を描画します。
    fn view_tab_bar(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6).align_y(Alignment::Center);
        if !self.snapshot.unmerged.is_empty() {
            tabs = tabs.push(tab_button(
                icons::GIT_BRANCH_CONFLICTS,
                format!("Unmerged ({})", self.filtered_unmerged_count),
                self.active_tab == ActiveTab::Unmerged,
                Message::SwitchTab(ActiveTab::Unmerged),
            ));
        }
        tabs = tabs.push(tab_button(
            icons::GIT_BRANCH_STAGED_CHANGES,
            format!(
                "Staged/Unstaged ({})",
                self.filtered_staged_count + self.filtered_unstaged_count
            ),
            self.active_tab == ActiveTab::StagedUnstaged,
            Message::SwitchTab(ActiveTab::StagedUnstaged),
        ));
        tabs = tabs.push(tab_button(
            icons::DIFF_IGNORED,
            self.ignored_tab_label(),
            self.active_tab == ActiveTab::Ignored,
            Message::SwitchTab(ActiveTab::Ignored),
        ));
        tabs.into()
    }

    /// 仮想スクロール用のフラット行キャッシュ（`cached_rows`）を現在のタブ・スナップショット・フィルタ・折りたたみ状態から再構築します。
    pub(super) fn rebuild_cached_rows(&mut self) {
        self.cached_rows.clear();
        let filter = self.filter_text.as_str();
        let count_matching = |files: &[FileChange]| -> usize {
            files.iter().filter(|f| matches_filter(f, filter)).count()
        };
        let push_flat = |out: &mut Vec<CachedRow>, section: ContextSection, files: &[FileChange]| {
            let mut count = 0usize;
            for (index, f) in files.iter().enumerate() {
                if matches_filter(f, filter) {
                    out.push(CachedRow::File {
                        section,
                        index,
                        is_even: count.is_multiple_of(2),
                    });
                    count += 1;
                }
            }
            count
        };
        let push_section = |out: &mut Vec<CachedRow>,
                            section: ContextSection,
                            title: &'static str,
                            files: &[FileChange],
                            collapsed: bool| {
            let header_idx = out.len();
            out.push(CachedRow::Header {
                section,
                title,
                count: 0,
                total_count: files.len(),
                collapsed,
                has_top_margin: header_idx > 0,
            });
            let mut count = 0usize;
            let mut has_stageable = false;
            for (index, f) in files.iter().enumerate() {
                if section == ContextSection::Unstaged
                    && !has_stageable
                    && !is_dirty_only_submodule(f)
                {
                    has_stageable = true;
                }
                if matches_filter(f, filter) {
                    if !collapsed {
                        out.push(CachedRow::File {
                            section,
                            index,
                            is_even: count.is_multiple_of(2),
                        });
                    }
                    count += 1;
                }
            }
            if let CachedRow::Header { count: c, .. } = &mut out[header_idx] {
                *c = count;
            }
            (count, has_stageable)
        };

        match self.active_tab {
            ActiveTab::Unmerged => {
                self.filtered_unmerged_count =
                    push_flat(&mut self.cached_rows, ContextSection::Unmerged, &self.snapshot.unmerged);
                self.filtered_staged_count = count_matching(&self.snapshot.staged);
                self.filtered_unstaged_count = count_matching(&self.snapshot.unstaged);
                self.filtered_ignored_count = count_matching(&self.snapshot.ignored);
                self.has_stageable_unstaged = self
                    .snapshot
                    .unstaged
                    .iter()
                    .any(|f| !is_dirty_only_submodule(f));
            }
            ActiveTab::StagedUnstaged => {
                self.filtered_unmerged_count = count_matching(&self.snapshot.unmerged);
                self.filtered_ignored_count = count_matching(&self.snapshot.ignored);
                let (staged_count, _) = push_section(
                    &mut self.cached_rows,
                    ContextSection::Staged,
                    "Staged Changes",
                    &self.snapshot.staged,
                    self.collapsed_staged,
                );
                let (unstaged_count, has_stageable) = push_section(
                    &mut self.cached_rows,
                    ContextSection::Unstaged,
                    "Unstaged Changes",
                    &self.snapshot.unstaged,
                    self.collapsed_unstaged,
                );
                self.filtered_staged_count = staged_count;
                self.filtered_unstaged_count = unstaged_count;
                self.has_stageable_unstaged = has_stageable;
            }
            ActiveTab::Ignored => {
                self.filtered_unmerged_count = count_matching(&self.snapshot.unmerged);
                self.filtered_staged_count = count_matching(&self.snapshot.staged);
                self.filtered_unstaged_count = count_matching(&self.snapshot.unstaged);
                self.filtered_ignored_count =
                    push_flat(&mut self.cached_rows, ContextSection::Ignored, &self.snapshot.ignored);
                self.has_stageable_unstaged = self
                    .snapshot
                    .unstaged
                    .iter()
                    .any(|f| !is_dirty_only_submodule(f));
            }
        }
        self.row_offsets.clear();
        // Unmerged / Ignored タブはヘッダー行を含まず全行固定高さ（ROW_HEIGHT）なので、
        // 可変高さ用の累積オフセット配列（row_offsets）は StagedUnstaged タブのみ構築する。
        if self.active_tab == ActiveTab::StagedUnstaged {
            self.row_offsets.reserve(self.cached_rows.len() + 1);
            let mut y = 0.0_f32;
            self.row_offsets.push(y);
            for row in &self.cached_rows {
                y += match row {
                    CachedRow::Header { has_top_margin, .. } => {
                        HEADER_ROW_HEIGHT
                            + if *has_top_margin {
                                HEADER_TOP_MARGIN
                            } else {
                                0.0
                            }
                    }
                    CachedRow::File { .. } => ROW_HEIGHT,
                };
                self.row_offsets.push(y);
            }
        }
    }

    /// 仮想スクロール対応の変更ファイル一覧を描画します。
    pub(super) fn view_file_list(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let is_filtering = !self.filter_text.trim().is_empty();
        let resolved_theme = crate::theme::current_resolved_theme();
        let colors = FileRowColors::from_theme(resolved_theme);

        // 表示行が1件もない場合はプレースホルダーを中央表示
        if self.cached_rows.is_empty() {
            let key = if self.loading {
                TextKey::LoadingLabel
            } else if is_filtering {
                TextKey::NoMatchingItems
            } else {
                TextKey::NoChanges
            };
            return container(
                text(tr(lang, key))
                    .size(13)
                    .color(colors.text_muted),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(crate::views::panel_container_style)
            .into();
        }

        // 仮想スクロール:
        // - Unmerged / Ignored タブは全行固定高さ（ROW_HEIGHT）のため O(1) 算出を使用
        // - StagedUnstaged タブはヘッダー行を含むため累積 Y 座標配列から O(log N) で算出
        let overscan = 2usize;
        let max_effective =
            (self.total_cached_height() - self.viewport_height.max(100.0)).max(0.0);
        let effective_scroll = (self.scroll_offset_y - LIST_VERTICAL_PADDING)
            .max(0.0)
            .min(max_effective);
        let (start, end, top_spacer, bottom_spacer) = match self.active_tab {
            ActiveTab::Unmerged | ActiveTab::Ignored => {
                crate::views::compute_fixed_virtual_window(
                    self.cached_rows.len(),
                    ROW_HEIGHT,
                    effective_scroll,
                    self.viewport_height,
                    overscan,
                )
            }
            ActiveTab::StagedUnstaged => crate::views::compute_virtual_window_from_offsets(
                &self.row_offsets,
                effective_scroll,
                self.viewport_height,
                overscan,
            ),
        };
        let max_total_chars = ((self.window_size.width - 100.0).max(200.0) / 7.2) as usize;

        let mut content = Column::new().width(Length::Fill);
        // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界で
        // Column の子インデックスがズレてウィジェット状態キャッシュが無効化されるのを防ぐ。
        content = content.push(Space::new().height(top_spacer));

        for row_item in &self.cached_rows[start..end] {
            match row_item {
                // セクションヘッダー行（折りたたみトグル + 一括 Stage/Unstage ボタン + 下マージン 6px）
                CachedRow::Header {
                    section,
                    title,
                    count,
                    total_count,
                    collapsed,
                    has_top_margin,
                } => {
                    let arrow = if *collapsed { "▶" } else { "▼" };
                    let count_str = if is_filtering {
                        format!("{count} / {total_count}")
                    } else {
                        format!("{count}")
                    };
                    let mut left_row = row![
                        text(arrow).size(11).color(colors.text_primary),
                        text(format!("{title} ({count_str})"))
                            .size(13)
                            .font(crate::fonts::ui_bold_font())
                            .color(colors.text_primary),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);

                    if *section == ContextSection::Unmerged {
                        left_row = left_row.push(badge_container(
                            row![
                                text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                                text("Conflict").size(12),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                            colors.badge_error_bg,
                        ));
                    }

                    let header_text_color = colors.text_primary;
                    let toggle_btn = button(left_row)
                        .width(Length::Fill)
                        .height(22.0)
                        .padding([0, 4])
                        .style(move |_theme, _status| button::Style {
                            background: Some(Background::Color(Color::TRANSPARENT)),
                            text_color: header_text_color,
                            ..Default::default()
                        })
                        .on_press(Message::ToggleSection(*section));

                    let mut header_row = row![toggle_btn]
                        .width(Length::Fill)
                        .align_y(Alignment::Center);

                    if *section == ContextSection::Staged {
                        let mut btn = button(
                            text(icons::MINUS.to_string()).font(ICON_FONT).size(13),
                        )
                        .padding([0, 6])
                        .style(section_action_button_style);
                        if !self.busy && !is_filtering && !self.snapshot.staged.is_empty() {
                            btn = btn.on_press(Message::MenuUnstageAll);
                        }
                        header_row = header_row.push(btn);
                    } else if *section == ContextSection::Unstaged {
                        let mut btn = button(
                            text(icons::PLUS.to_string()).font(ICON_FONT).size(13),
                        )
                        .padding([0, 6])
                        .style(section_action_button_style);
                        if !self.busy && !is_filtering && self.has_stageable_unstaged {
                            btn = btn.on_press(Message::MenuStageAll);
                        }
                        header_row = header_row.push(btn);
                    }

                    let top_margin = if *has_top_margin {
                        HEADER_TOP_MARGIN
                    } else {
                        0.0
                    };
                    let mut header_block = Column::new()
                        .width(Length::Fill)
                        .height(HEADER_ROW_HEIGHT + top_margin);
                    if *has_top_margin {
                        header_block = header_block.push(Space::new().height(HEADER_TOP_MARGIN));
                    }
                    header_block = header_block
                        .push(
                            container(header_row)
                                .height(22.0)
                                .width(Length::Fill)
                                .align_y(Alignment::Center),
                        )
                        .push(Space::new().height(6.0));

                    content = content.push(header_block);
                }
                // 個別ファイル行
                CachedRow::File {
                    section,
                    index,
                    is_even,
                } => {
                    let fc = match section {
                        ContextSection::Unmerged => &self.snapshot.unmerged[*index],
                        ContextSection::Staged => &self.snapshot.staged[*index],
                        ContextSection::Unstaged => &self.snapshot.unstaged[*index],
                        ContextSection::Ignored => &self.snapshot.ignored[*index],
                    };
                    content = content.push(self.view_file_row(
                        *section,
                        *index,
                        fc,
                        *is_even,
                        max_total_chars,
                        &colors,
                    ));
                }
            }
        }

        content = content.push(Space::new().height(bottom_spacer));

        let scroll = scrollable(
            mouse_area(
                container(content)
                    .padding(iced::Padding {
                        top: LIST_VERTICAL_PADDING,
                        right: 14.0,
                        bottom: LIST_VERTICAL_PADDING,
                        left: 0.0,
                    })
                    .width(Length::Fill),
            )
            .on_press(Message::ClearSelection),
        )
        .id(self.current_scroll_id())
        .on_scroll(Message::ListScrolled)
        .width(Length::Fill)
        .height(Length::Fill);

        container(scroll)
            .padding([0, 4])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(crate::views::panel_container_style)
            .into()
    }
}


/// タブバー用の切り替えボタンを構築します（アクティブ状態に応じて背景色・枠線を変更）。
fn tab_button<'a>(
    icon: char,
    label: String,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![
            text(icon.to_string()).font(ICON_FONT).size(13),
            text(label).size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 14])
    .style(move |theme, status| {
        let bg = if active {
            crate::theme::ColorKey::TabActiveBg.from_iced(theme)
        } else {
            match status {
                button::Status::Hovered => crate::theme::ColorKey::TabHoverBg.from_iced(theme),
                _ => crate::theme::ColorKey::TabInactiveBg.from_iced(theme),
            }
        };
        let border_color = if active {
            crate::theme::ColorKey::TabActiveBorder.from_iced(theme)
        } else {
            crate::theme::ColorKey::TabInactiveBorder.from_iced(theme)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                crate::theme::ColorKey::TextPrimary.from_iced(theme)
            } else {
                crate::theme::ColorKey::TextSecondary.from_iced(theme)
            },
            border: Border {
                radius: 4.0.into(),
                width: 1.0,
                color: border_color,
            },
            ..Default::default()
        }
    })
    .on_press(on_press)
    .into()
}

/// 長いファイルパスの中央を `...` で省略します。省略不要な場合は `Cow::Borrowed` を返し、
/// 不要な `String` 確保を避けます。
pub(super) fn truncate_path_middle(path: &str, max_chars: usize) -> Cow<'_, str> {
    if max_chars < 10 {
        return Cow::Borrowed(path);
    }
    if path.is_ascii() {
        if path.len() <= max_chars {
            return Cow::Borrowed(path);
        }
        let keep_head = (max_chars - 3) / 2;
        let keep_tail = max_chars - 3 - keep_head;
        let head = &path[..keep_head];
        let tail = &path[path.len() - keep_tail..];
        return Cow::Owned(format!("{head}...{tail}"));
    }
    let total_chars = path.chars().count();
    if total_chars <= max_chars {
        return Cow::Borrowed(path);
    }
    let keep_head = (max_chars - 3) / 2;
    let keep_tail = max_chars - 3 - keep_head;
    let tail_start_char = total_chars - keep_tail;
    let mut head_end = 0usize;
    let mut tail_start = path.len();
    for (ci, (bi, _)) in path.char_indices().enumerate() {
        if ci == keep_head {
            head_end = bi;
        }
        if ci == tail_start_char {
            tail_start = bi;
            break;
        }
    }
    Cow::Owned(format!("{}...{}", &path[..head_end], &path[tail_start..]))
}

/// ファイルパスを `(親ディレクトリパス, ファイル名)` に分割します（ゼロアロケーション）。
///
/// ルート直下のファイルや単一ディレクトリ（例: `target/`）の場合は親ディレクトリを `None` とします。
pub(super) fn split_file_dir_and_name(path: &str) -> (Option<&str>, &str) {
    let trimmed = path.trim_end_matches('/');
    if let Some((dir, _)) = trimmed.rsplit_once('/') {
        let split_at = dir.len() + 1;
        (Some(&path[..split_at]), &path[split_at..])
    } else {
        (None, path)
    }
}

/// 連続相対パス表示用に `(省略後親ディレクトリ, 省略後ファイル名)` を算出します。
///
/// 利用可能文字数 `max_total_chars` を超える場合はファイル名を優先して残し、
/// 親ディレクトリ部分の中央を `...` で省略します。省略不要な場合は `Cow::Borrowed` で
/// 不要な `String` 確保を避けます。
pub(super) fn format_continuous_path_parts(
    path: &str,
    max_total_chars: usize,
) -> (Option<Cow<'_, str>>, Cow<'_, str>) {
    if path.is_ascii() && path.len() <= max_total_chars {
        let (dir_opt, file_name) = split_file_dir_and_name(path);
        return (dir_opt.map(Cow::Borrowed), Cow::Borrowed(file_name));
    }
    let (dir_opt, file_name) = split_file_dir_and_name(path);
    match dir_opt {
        None => {
            if file_name.chars().count() <= max_total_chars {
                (None, Cow::Borrowed(file_name))
            } else {
                (None, truncate_path_middle(file_name, max_total_chars))
            }
        }
        Some(dir) => {
            let dir_len = dir.chars().count();
            let name_len = file_name.chars().count();
            if dir_len + name_len <= max_total_chars {
                (Some(Cow::Borrowed(dir)), Cow::Borrowed(file_name))
            } else {
                let avail_for_dir = max_total_chars.saturating_sub(name_len);
                if avail_for_dir >= 10 {
                    (
                        Some(truncate_path_middle(dir, avail_for_dir)),
                        Cow::Borrowed(file_name),
                    )
                } else if max_total_chars >= 14 {
                    (
                        Some(Cow::Borrowed(".../")),
                        truncate_path_middle(file_name, max_total_chars - 4),
                    )
                } else {
                    (
                        Some(Cow::Borrowed(".../")),
                        truncate_path_middle(file_name, max_total_chars),
                    )
                }
            }
        }
    }
}


impl ChangesApp {
    /// ファイル一覧の 1 行分（ステータスコード・連続相対パス・リネーム元・Submodule 情報）を描画します。
    fn view_file_row<'a>(
        &'a self,
        section: ContextSection,
        index: usize,
        fc: &'a FileChange,
        is_even: bool,
        max_total_chars: usize,
        colors: &FileRowColors,
    ) -> Element<'a, Message> {
        let lang = self.lang();
        let selected = self.selected_section == Some(section)
            && !self.selected_paths.is_empty()
            && self.selected_paths.contains(fc.path.as_str());
        let code_color = status_code_color_with_colors(&fc.status_code, colors);

        let (dir_opt, display_name) = format_continuous_path_parts(&fc.path, max_total_chars);

        let mut path_row = row![].spacing(0).align_y(Alignment::Center);
        if let Some(dir) = dir_opt {
            path_row = path_row.push(
                crate::views::components::table_utils::cached_text(dir)
                    .size(13)
                    .color(colors.text_muted),
            );
        }
        path_row = path_row.push(
            crate::views::components::table_utils::cached_text(display_name)
                .size(13)
                .color(colors.text_primary),
        );

        let mut row_content = row![
            text(fc.status_code.trim())
                .size(13)
                .wrapping(text::Wrapping::None)
                .color(code_color)
                .width(28.0)
                .align_x(Alignment::Center),
            path_row,
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if let Some(old) = &fc.orig_path {
            let max_old_chars = (max_total_chars / 2).max(20);
            let display_old = truncate_path_middle(old, max_old_chars);
            row_content = row_content.push(
                crate::views::components::table_utils::cached_text(format!("[← {display_old}]"))
                    .size(13)
                    .color(colors.text_muted),
            );
        }
        if let Some(sub) = &fc.submodule_summary {
            let sub_color = colors.git_renamed;
            if sub.old_commit != sub.new_commit {
                let old_c = short_submodule_commit(sub.old_commit.as_deref());
                let new_c = short_submodule_commit(sub.new_commit.as_deref());
                row_content = row_content.push(
                    crate::views::components::table_utils::cached_text(format!(
                        "[Submodule: {old_c} → {new_c}]"
                    ))
                    .size(13)
                    .color(sub_color),
                );
            } else {
                if sub.has_modified_content {
                    row_content = row_content.push(
                        crate::views::components::table_utils::cached_text(format!(
                            "[{}]",
                            tr(lang, TextKey::SubmoduleModifiedContent)
                        ))
                        .size(13)
                        .color(sub_color),
                    );
                }
                if sub.has_untracked_content {
                    row_content = row_content.push(
                        crate::views::components::table_utils::cached_text(format!(
                            "[{}]",
                            tr(lang, TextKey::SubmoduleUntrackedContent)
                        ))
                        .size(13)
                        .color(sub_color),
                    );
                }
            }
        }

        let row_selected_bg = colors.row_selected_bg;
        let row_hover_bg = colors.row_hover_bg;
        let row_alt_bg = colors.row_alt_bg;
        let row_text_color = colors.text_primary;
        let row_btn = button(row_content)
            .width(Length::Fill)
            .height(ROW_HEIGHT)
            .padding([2, 6])
            .style(move |_theme, status| {
                let bg = if selected {
                    row_selected_bg
                } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    row_hover_bg
                } else if is_even {
                    row_alt_bg
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: row_text_color,
                    border: Border {
                        radius: 0.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .on_press(Message::RowClicked { section, index });

        mouse_area(row_btn)
            .on_right_press(Message::RowRightClicked { section, index })
            .into()
    }
}


impl ChangesApp {
    /// 画面下部のフッター領域（リサイズ用スプリッター・コミットメッセージ入力・Amend/New Branch/Commit ボタン）を描画します。
    fn view_footer(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let mut col = Column::new().spacing(6).width(Length::Fill);

        // コミットメッセージ履歴モーダルを開くボタン
        let history_btn = button(
            text(icons::HISTORY.to_string()).font(ICON_FONT).size(14),
        )
        .padding([4, 8])
        .on_press(Message::OpenCommitHistory);

        // エディタ高さ調整用の水平スプリッターハンドル
        let splitter = mouse_area(
            container(
                container(Space::new().width(36.0).height(2.0)).style(|theme| {
                    container::Style {
                        background: Some(Background::Color(crate::theme::ColorKey::SplitterHandle.from_iced(theme))),
                        border: Border {
                            radius: 1.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                }),
            )
            .width(Length::Fill)
            .height(8.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .on_press(Message::EditorSplitterPressed)
        .interaction(iced::mouse::Interaction::ResizingVertically);

        col = col.push(splitter);

        // 1行目: コミットタイトル（単一行）
        col = col.push(
            text_input(
                tr(lang, TextKey::CommitTitlePlaceholder),
                &self.commit_title,
            )
            .on_input(Message::CommitTitleChanged)
            .width(Length::Fill)
            .size(13),
        );

        // 複数行対応のコミットボディ入力欄（フッター内の残余高さを埋める Fill 要素）
        col = col.push(
            container(
                crate::views::components::multiline_editor::scrollable_text_editor(&self.commit_body)
                    .placeholder(tr(lang, TextKey::CommitMessagePlaceholder))
                    .on_action(Message::CommitBodyAction)
                    .size(13)
                    .style(|theme: &iced::Theme, status| {
                        let mut s = text_editor::default(theme, status);
                        s.border.width = 0.0;
                        s
                    }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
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

        let in_special = self.snapshot.special_status.is_some();
        let is_rebasing = self.snapshot.special_status == Some(SpecialStatus::Rebasing);
        let amend_checked = !in_special && self.amend;
        let mut amend_cb = checkbox(amend_checked)
            .label(tr(lang, TextKey::AmendLabel))
            .size(15)
            .text_size(13);
        if !in_special {
            amend_cb = amend_cb.on_toggle(Message::ToggleAmend);
        }

        let can_new_branch = !amend_checked && !in_special;
        let new_branch_checked = can_new_branch && self.new_branch;
        let mut new_branch_cb = checkbox(new_branch_checked)
            .label("New Branch")
            .size(15)
            .text_size(13);
        if can_new_branch {
            new_branch_cb = new_branch_cb.on_toggle(Message::ToggleNewBranch);
        }

        // フッター最下段: 履歴ボタン / Amend / New Branch / Commit / Commit & Push ボタン行
        let mut action_row = row![
            history_btn,
            amend_cb,
            new_branch_cb,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if new_branch_checked {
            action_row = action_row.push(
                text_input(
                    "Branch name",
                    &self.new_branch_name,
                )
                .on_input(Message::NewBranchNameChanged)
                .width(160.0)
                .size(13),
            );
        }

        let has_message = !self.commit_title.trim().is_empty();
        let is_merging = self.snapshot.special_status == Some(SpecialStatus::Merging);
        let can_commit = self.snapshot.unmerged.is_empty()
            && (!self.snapshot.staged.is_empty() || amend_checked || is_merging)
            && has_message
            && !is_rebasing
            && !self.busy;

        let mut commit_btn = button(text("Commit").size(13)).padding([5, 12]);
        let mut commit_push_btn = button(text("Commit & Push").size(13)).padding([5, 12]);
        if can_commit {
            commit_btn = commit_btn.on_press(Message::Commit { push_after: false });
            commit_push_btn = commit_push_btn.on_press(Message::Commit { push_after: true });
        }

        action_row = action_row
            .push(space::horizontal())
            .push(commit_btn)
            .push(commit_push_btn);

        col = col.push(action_row);

        container(col)
            .width(Length::Fill)
            .height(self.footer_height)
            .into()
    }
}


impl ChangesApp {
    /// 右クリックコンテキストメニューのオーバーレイを描画します（セクション種別・選択数に応じて項目を出し分け）。
    fn view_context_menu<'a>(&'a self, menu: &'a ContextMenuState) -> Element<'a, Message> {
        let mut items = Column::new().spacing(2).width(210.0);
        let mut item_count = 0usize;
        let mut sep_count = 0usize;

        let is_single = menu.paths.len() == 1;
        let single_path = if is_single { Some(menu.paths[0].clone()) } else { None };

        // 共通メニュー項目（Diff / Log / Open in Explorer / パスコピー）を追加するクロージャ
        let push_common_refs = |mut items: Column<'a, Message>, count: &mut usize| {
            if let Some(p) = single_path.clone() {
                if menu.can_diff {
                    items = items.push(icon_menu_button(
                        icons::DIFF,
                        "Diff",
                        Message::MenuDiff {
                            section: menu.section,
                            path: p.clone(),
                        },
                    ));
                    *count += 1;
                }
                if menu.section != ContextSection::Ignored
                    && !self
                        .find_file(menu.section, &p)
                        .is_some_and(|f| f.status_code.trim() == "??")
                {
                    items = items.push(icon_menu_button(
                        icons::LOG,
                        "Log",
                        Message::MenuLog(p.clone()),
                    ));
                    *count += 1;
                }
                items = items.push(icon_menu_button(
                    icons::FILE_DIRECTORY,
                    "Open in Explorer",
                    Message::MenuOpenInExplorer(p),
                ));
                *count += 1;
            }
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                "Copy Full Path",
                Message::MenuCopyFullPath(menu.paths.clone()),
            ));
            *count += 1;
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                "Copy Relative Path",
                Message::MenuCopyRelativePath(menu.paths.clone()),
            ));
            *count += 1;
            items
        };

        // セクション種別ごとにコンテキストメニュー項目を組み立て
        match menu.section {
            ContextSection::Unmerged => {
                let mut has_top_items = false;
                if let Some(p) = single_path.clone()
                    && menu.can_merge {
                        items = items.push(icon_menu_button(
                            icons::MERGE,
                            "Merge",
                            Message::MenuMerge(p),
                        ));
                        item_count += 1;
                        has_top_items = true;
                    }
                if !self.busy {
                    let is_rebasing =
                        self.snapshot.special_status == Some(SpecialStatus::Rebasing);
                    let ours_label = if is_rebasing {
                        "Resolve Ours (Upstream)"
                    } else {
                        "Resolve Ours"
                    };
                    let theirs_label = if is_rebasing {
                        "Resolve Theirs (Current)"
                    } else {
                        "Resolve Theirs"
                    };
                    items = items.push(icon_menu_button(
                        icons::ARROW_LEFT,
                        ours_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Ours,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::ARROW_RIGHT,
                        theirs_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Theirs,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::CHECK,
                        "Resolve Current",
                        Message::MenuResolve {
                            mode: ResolveMode::Current,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 3;
                    has_top_items = true;
                }
                if has_top_items {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
            }
            ContextSection::Staged => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::MINUS,
                        "Unstage",
                        Message::MenuUnstage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            "Delete",
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Unstaged => {
                if !self.busy {
                    let has_stageable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_none_or(|f| !is_dirty_only_submodule(f))
                    });
                    if has_stageable {
                        items = items.push(icon_menu_button(
                            icons::PLUS,
                            "Stage",
                            Message::MenuStage(menu.paths.clone()),
                        ));
                        item_count += 1;
                    }
                    let has_revertable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(is_unstaged_revertable)
                    });
                    if has_revertable {
                        items = items.push(icon_menu_button(
                            icons::REVERT,
                            "Revert",
                            Message::MenuRevert {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                    if has_stageable || has_revertable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                    }
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            "Delete",
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Ignored => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::PLUS,
                        tr(self.lang(), TextKey::StageForceAddLabel),
                        Message::MenuForceStage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                    items = items.push(icon_menu_button(
                        icons::TRASH,
                        "Delete",
                        Message::MenuDeleteConfirm {
                            section: menu.section,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 1;
                }
            }
        }

        // クリック位置にメニューカードを配置（画面端で見切れないようクランプ）し、背景クリックでメニューを閉じる
        let card = container(items)
            .padding(4)
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::MenuBg.from_iced(theme))),
                border: Border {
                    color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            });

        let menu_w = 218.0_f32;
        let menu_h = (item_count as f32) * 28.0 + (sep_count as f32) * 9.0 + 12.0;
        let max_x = (self.window_size.width - menu_w - 8.0).max(4.0);
        let max_y = (self.window_size.height - menu_h - 8.0).max(4.0);
        let x = menu.position.x.clamp(4.0, max_x);
        let y = menu.position.y.clamp(4.0, max_y);

        let positioned = column![
            Space::new().height(y),
            row![Space::new().width(x), card],
        ];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu)
        .on_right_press(Message::CloseContextMenu)
        .into()
    }
}


impl ChangesApp {
    /// 画面内モーダル（削除確認・Revert 確認・コミット履歴・エラー表示・Stash 作成）を描画します。
    fn view_modal<'a>(&'a self, modal: &'a ActiveModal) -> Element<'a, Message> {
        // モーダル種別ごとのカード中身を構築
        let card_content: Element<'a, Message> = match modal {
            ActiveModal::DeleteConfirm(state) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    "Confirm Delete",
                    text(format!(
                        "Delete selected {} file(s)?",
                        state.paths.len()
                    ))
                    .size(13),
                    420.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::DeleteButton)))
                            .on_press(Message::ConfirmDelete)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::RevertConfirm { paths, .. } => {
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmRevertMessage)).size(13),
                    text(format!("{} file(s)", paths.len())).size(12),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmRevertTitle),
                    body,
                    420.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::RevertButton)))
                            .on_press(Message::ConfirmRevert)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::RevertSubmoduleConfirm {
                paths,
                dirty_submodules,
                ..
            } => {
                let joined = dirty_submodules.join(", ");
                let msg = tr(self.lang(), TextKey::ConfirmRevertSubmoduleDiscard)
                    .replace("{path}", &joined);
                let body = column![
                    text(msg).size(13),
                    text(format!("{} file(s)", paths.len())).size(12),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmRevertTitle),
                    body,
                    500.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::RevertParentOnlyButton)))
                            .on_press(Message::ConfirmRevertSubmodule {
                                discard_inside: false,
                            })
                            .into(),
                        button(text(tr(self.lang(), TextKey::RevertDiscardBothButton)))
                            .on_press(Message::ConfirmRevertSubmodule {
                                discard_inside: true,
                            })
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::AbortConfirm(status) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmAbortTitle),
                    text(crate::i18n::tr_confirm_abort_special_status(
                        self.lang(),
                        *status,
                    ))
                    .size(13),
                    440.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::AbortButton)))
                            .on_press(Message::AbortSpecialState)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::RemoveIndexLockConfirm(path) => {
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmIndexLockExists)).size(13),
                    text(path.display().to_string())
                        .font(crate::fonts::mono_font())
                        .size(12),
                    text(tr(self.lang(), TextKey::ConfirmIndexLock)).size(13),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmIndexLockTitle),
                    body,
                    460.0,
                    Some(crate::views::ModalCopy {
                        tooltip_label: tr(self.lang(), TextKey::CopyButton),
                        on_press: Message::CopyError(path.display().to_string()),
                    }),
                    vec![
                        button(text(tr(self.lang(), TextKey::UnlockButton)))
                            .on_press(Message::RemoveIndexLock)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::AmendOverwriteConfirm(_) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmAmendOverwriteTitle),
                    text(tr(self.lang(), TextKey::ConfirmAmendOverwriteMessage)).size(13),
                    440.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::YesButton)))
                            .on_press(Message::ConfirmAmendOverwrite)
                            .into(),
                        button(text(tr(self.lang(), TextKey::NoButton)))
                            .on_press(Message::CancelAmendOverwrite)
                            .into(),
                    ],
                );
            }
            ActiveModal::CommitHistory => {
                let mut list = Column::new().spacing(4).width(Length::Fill);
                if self.settings.commit_message_history.is_empty() {
                    list = list.push(text(tr(self.lang(), TextKey::CommitHistoryEmpty)).size(13));
                } else {
                    for msg in &self.settings.commit_message_history {
                        let first_line = msg.lines().next().unwrap_or(msg).to_string();
                        let btn = button(text(first_line).size(13))
                            .width(Length::Fill)
                            .on_press(Message::SelectCommitHistory(msg.clone()));
                        list = list.push(crate::views::lazy_info_tooltip(btn, msg.as_str()));
                    }
                }
                column![
                    text(tr(self.lang(), TextKey::MessageHistoryButton)).size(16),
                    container(scrollable(list).height(Length::Shrink)).max_height(240.0),
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang(), TextKey::CloseButton))).on_press(Message::CloseModal),
                    ],
                ]
                .spacing(12)
                .width(480.0)
                .into()
            }
            ActiveModal::Error(err) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Error,
                    tr(self.lang(), TextKey::ErrorLabel),
                    container(scrollable(text(err.as_str()).size(13)).height(Length::Shrink))
                        .max_height(260.0),
                    440.0,
                    Some(crate::views::ModalCopy {
                        tooltip_label: tr(self.lang(), TextKey::CopyButton),
                        on_press: Message::CopyError(err.clone()),
                    }),
                    vec![
                        button(text(tr(self.lang(), TextKey::CloseButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::CreateStash(state) => {
                return crate::views::modal_backdrop(
                    state.view(self.lang()).map(Message::CreateStash),
                );
            }
            ActiveModal::SubmoduleConflictResolved(paths) => {
                let path_list = paths.join("\n");
                let body = column![
                    text(tr(self.lang(), TextKey::SubmoduleConflictResolvedHint)).size(13),
                    container(
                        scrollable(
                            text(path_list)
                                .font(crate::fonts::mono_font())
                                .size(12),
                        )
                        .height(Length::Shrink),
                    )
                    .max_height(160.0),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Info,
                    tr(self.lang(), TextKey::SubmoduleConflictResolvedTitle),
                    body,
                    460.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::SubmoduleUpdateRunButton)))
                            .on_press(Message::RunSubmoduleUpdateForResolved(paths.clone()))
                            .into(),
                        button(text(tr(self.lang(), TextKey::KeepAsIsButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
            ActiveModal::ResolveCurrentMarkersConfirm { marked_paths, .. } => {
                let path_list = marked_paths.join("\n");
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmResolveCurrentMarkersMessage)).size(13),
                    container(
                        scrollable(
                            text(path_list)
                                .font(crate::fonts::mono_font())
                                .size(12),
                        )
                        .height(Length::Shrink),
                    )
                    .max_height(200.0),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmResolveCurrentMarkersTitle),
                    body,
                    480.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::ResolveAnywayButton)))
                            .on_press(Message::ConfirmResolveCurrent)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                );
            }
        };

        let card = container(card_content)
            .padding(16)
            .style(crate::views::card_container_style);

        crate::views::modal_backdrop(card)
    }
}


/// ファイル一覧描画で共通利用する解決済みテーマカラー群（`view_file_list()` ごとに1回だけ算出）。
struct FileRowColors {
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    git_modified: Color,
    git_added: Color,
    git_deleted: Color,
    git_renamed: Color,
    git_conflict: Color,
    badge_error_bg: Color,
    row_selected_bg: Color,
    row_hover_bg: Color,
    row_alt_bg: Color,
}

impl FileRowColors {
    fn from_theme(theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            text_primary: crate::theme::color(theme, crate::theme::ColorKey::TextPrimary),
            text_secondary: crate::theme::color(theme, crate::theme::ColorKey::TextSecondary),
            text_muted: crate::theme::color(theme, crate::theme::ColorKey::TextMuted),
            git_modified: crate::theme::color(theme, crate::theme::ColorKey::GitModified),
            git_added: crate::theme::color(theme, crate::theme::ColorKey::GitAdded),
            git_deleted: crate::theme::color(theme, crate::theme::ColorKey::GitDeleted),
            git_renamed: crate::theme::color(theme, crate::theme::ColorKey::GitRenamed),
            git_conflict: crate::theme::color(theme, crate::theme::ColorKey::GitConflict),
            badge_error_bg: crate::theme::color(theme, crate::theme::ColorKey::BadgeErrorBg),
            row_selected_bg: crate::theme::color(theme, crate::theme::ColorKey::RowSelectedBg),
            row_hover_bg: crate::theme::color(theme, crate::theme::ColorKey::TableRowHoverBg),
            row_alt_bg: crate::theme::color(theme, crate::theme::ColorKey::TableRowAltBg),
        }
    }
}

/// 事前解決済みカラー群を使ってステータスコードに応じた表示色を返します。
#[inline]
fn status_code_color_with_colors(code: &str, colors: &FileRowColors) -> Color {
    match code.trim() {
        "M" | "T" => colors.git_modified,
        "A" => colors.git_added,
        "D" => colors.git_deleted,
        "R" | "C" => colors.git_renamed,
        "UU" | "AA" | "DD" | "AU" | "UA" | "DU" | "UD" => colors.git_conflict,
        _ => colors.text_secondary,
    }
}

/// ステータスコードに応じた表示色を返します。
#[cfg(test)]
pub(super) fn status_code_color(code: &str) -> Color {
    let colors = FileRowColors::from_theme(crate::theme::current_resolved_theme());
    status_code_color_with_colors(code, &colors)
}


/// 通常時（スプリッター非ドラッグ中）のイベントフィルタ。
/// `CursorMoved` は座標保存のみに留めて `None` を返し、画面全体の再構築を抑止します。
fn listen_events_idle(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

/// スプリッタードラッグ中のイベントフィルタ。
/// ドラッグ追従のため `CursorMoved` を `Message::CursorMoved` として流します。
fn listen_events_dragging(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

fn section_action_button_style(theme: &iced::Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (
            crate::theme::ColorKey::FlatButtonBg.from_iced(theme),
            crate::theme::ColorKey::TextSecondary.from_iced(theme),
        ),
        button::Status::Hovered => (
            crate::theme::ColorKey::FlatButtonHoverBg.from_iced(theme),
            crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Pressed => (
            crate::theme::ColorKey::FlatButtonPressedBg.from_iced(theme),
            crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Disabled => (
            crate::theme::ColorKey::FlatButtonDisabledBg.from_iced(theme),
            crate::theme::ColorKey::TextDisabled.from_iced(theme),
        ),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: iced::Border {
            radius: 4.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
