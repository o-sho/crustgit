//! Branch / Tag 画面の UI 描画（`view` および関連ウィジェット・スタイル）。

use std::borrow::Cow;

use iced::widget::{
    Column, Space, button, checkbox, column, container, mouse_area, row, rule, scrollable, space,
    stack, text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{
    Lang, TextKey, tr, tr_behind_warning, tr_delete_branch_confirm, tr_fetch_all_branches_confirm,
    tr_force_delete_branch_confirm, tr_merge_into_branch, tr_use_upstream_latest,
};
use crate::views::components::table_utils::ellipsized_text;
use crate::views::{badge_container, icon_menu_button};

use super::{
    ActiveTab, BranchTagView, ContextMenuState, CreateBranchDialogState, DeleteConfirmKind,
    FlatRow, HEADER_ROW_HEIGHT, HEADER_TOP_MARGIN, ICON_CARET_DOWN, ICON_CARET_RIGHT, ICON_CHECK,
    ICON_CLOUD_DOWNLOAD, ICON_GIT_BRANCH, ICON_GLOBE, ICON_INFO, ICON_REFRESH, ICON_TAG,
    ICON_WARNING, LIST_VERTICAL_PADDING, Message, ROW_HEIGHT, RefItem, RefSection,
    RenameDialogState,
};

impl BranchTagView {
    /// 画面全体の UI ツリーを構築します。
    ///
    /// ベース層（ヘッダー・仮想スクロールリスト・フッター）の上に、
    /// 右クリックコンテキストメニューや各種モーダルダイアログを `stack` で重ねて描画します。
    pub(super) fn view(&self) -> Element<'_, Message> {
        let locked = self.snapshot.repo_warning.is_some();
        let local_count = self.filtered_local.len();
        let remote_count = self.filtered_remote.len();
        let tag_count = self.filtered_tags.len();

        // 1. 上部固定ヘッダー（タイトル、検索バー、Fetch/Refresh、状態バナー、タブバー）
        let header = self.view_header(local_count + remote_count, tag_count, locked);

        // 2. 中央可変リスト（仮想スクロールによるブランチ/タグ一覧）
        let central = self.view_list();

        // 3. 下部固定フッター（ローディング表示または現在の表示件数）
        let status_text = if self.loading {
            text(tr(self.lang, TextKey::LoadingLabel))
                .size(12)
                .color(crate::theme::color(
                    crate::theme::current_resolved_theme(),
                    crate::theme::ColorKey::TextSecondary,
                ))
        } else {
            text(match self.active_tab {
                ActiveTab::Branches => format!("Local: {local_count} / Remote: {remote_count}"),
                ActiveTab::Tags => format!("Tags: {tag_count}"),
            })
            .size(12)
            .color(crate::theme::color(
                crate::theme::current_resolved_theme(),
                crate::theme::ColorKey::TextMuted,
            ))
        };

        let footer = row![status_text].spacing(8).align_y(Alignment::Center);

        // ベースパネル（背景色・パディング付き）
        let main_content = container(
            column![header, central, footer]
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfacePanelBg.from_iced(theme),
            )),
            ..Default::default()
        });

        // オーバーレイレイヤーの積み上げ（ベース -> コンテキストメニュー -> モーダル）
        let mut layers: Vec<Element<'_, Message>> = vec![main_content.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu, locked));
        }

        if let Some(d) = &self.create_dialog {
            layers.push(self.view_create_modal(d));
        } else if let Some(d) = &self.rename_dialog {
            layers.push(self.view_rename_modal(d));
        } else if let Some(d) = &self.delete_dialog {
            layers.push(self.view_delete_modal(d));
        }
        if let Some(err) = &self.error_dialog {
            layers.push(self.view_error_modal(err));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 画面上部のヘッダー領域を構築します。
    ///
    /// - タイトル行（ブランチアイコン + "Branch / Tag" + リポジトリパス）
    /// - 検索・アクション行（フィルタ入力欄、Clearボタン、Fetchボタン、Refreshボタン）
    /// - 状態警告バナー（マージ/リベース中等のロック警告、または Detached HEAD 警告）
    /// - タブバー（Branches / Tags 切り替え）
    fn view_header(
        &self,
        branches_count: usize,
        tags_count: usize,
        locked: bool,
    ) -> Element<'_, Message> {
        // タイトル行
        let title_row = row![
            text(ICON_GIT_BRANCH)
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    crate::theme::current_resolved_theme(),
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Branch / Tag").size(16),
            text("|").size(14).color(crate::theme::color(
                crate::theme::current_resolved_theme(),
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(&self.working_dir_display)
                .size(14)
                .color(crate::theme::color(
                    crate::theme::current_resolved_theme(),
                    crate::theme::ColorKey::HeaderPath
                )),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let fetch_btn = {
            let b = button(
                row![
                    text(ICON_CLOUD_DOWNLOAD).font(ICON_FONT).size(12),
                    text("Fetch").size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 8]);
            if locked || self.loading {
                b
            } else {
                b.on_press(Message::FetchRepo)
            }
        };

        let refresh_btn = {
            let b = button(text(ICON_REFRESH).font(ICON_FONT).size(13)).padding([3, 8]);
            if self.loading {
                b
            } else {
                b.on_press(Message::Refresh)
            }
        };

        let search_row = row![
            text_input("Filter branches / tags...", &self.search_query)
                .on_input(Message::SearchChanged)
                .width(Length::Fill)
                .size(13),
            button(text("x").size(12))
                .padding([3, 6])
                .on_press(Message::ClearSearch),
            fetch_btn,
            refresh_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut col = column![title_row, search_row]
            .spacing(8)
            .width(Length::Fill);

        if let Some(warn) = self.snapshot.repo_warning {
            let banner = row![
                badge_container(
                    row![
                        text(ICON_WARNING).font(ICON_FONT).size(12),
                        text(warn).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(
                        crate::theme::current_resolved_theme(),
                        crate::theme::ColorKey::BadgeWarningBg
                    ),
                ),
                button(text("Open Changes").size(12))
                    .padding([3, 8])
                    .on_press(Message::OpenChanges),
                text(tr(self.lang, TextKey::SpecialStatusLocked))
                    .size(12)
                    .color(crate::theme::color(
                        crate::theme::current_resolved_theme(),
                        crate::theme::ColorKey::TextWarning
                    )),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            col = col.push(banner);
        } else if let Some(detached) = &self.snapshot.detached_head_label {
            let banner = row![
                badge_container(
                    row![
                        text(ICON_WARNING).font(ICON_FONT).size(12),
                        text(format!("Detached HEAD ({detached})")).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(
                        crate::theme::current_resolved_theme(),
                        crate::theme::ColorKey::BadgeWarningBg
                    ),
                ),
                button(text("Create branch here...").size(12))
                    .padding([3, 8])
                    .on_press(Message::OpenCreateBranch {
                        base_ref: "HEAD".to_string(),
                        behind_upstream: None,
                        force_no_track: false,
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            col = col.push(banner);
        }

        if let Some(remote) = &self.snapshot.single_branch_remote {
            let resolved_theme = crate::theme::current_resolved_theme();
            let badge = crate::views::info_tooltip(
                badge_container(
                    row![
                        text(ICON_INFO).font(ICON_FONT).size(12),
                        text(format!("Single-branch ({remote})")).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                ),
                tr(self.lang, TextKey::SingleBranchTooltip),
            );
            let fetch_all_btn = {
                let b = button(text("Fetch all branches").size(12)).padding([3, 8]);
                if locked || self.loading {
                    b
                } else {
                    b.on_press(Message::RequestFetchAllBranches(remote.clone()))
                }
            };
            let banner = row![badge, fetch_all_btn]
                .spacing(8)
                .align_y(Alignment::Center);
            col = col.push(banner);
        }

        let branches_tab = tab_button(
            ICON_GIT_BRANCH,
            format!("Branches ({branches_count})"),
            self.active_tab == ActiveTab::Branches,
            Message::SwitchTab(ActiveTab::Branches),
        );
        let tags_tab = tab_button(
            ICON_TAG,
            format!("Tags ({tags_count})"),
            self.active_tab == ActiveTab::Tags,
            Message::SwitchTab(ActiveTab::Tags),
        );

        let tab_bar = row![branches_tab, tags_tab, space::horizontal()]
            .spacing(6)
            .align_y(Alignment::Center);
        col = col.push(tab_bar);

        col.into()
    }

    /// 中央の仮想スクロールリストを構築します。
    ///
    /// キャッシュ済みの `cached_rows` を直接スライス参照し、
    /// スクロール位置とビューポート高さから可視範囲（前後バッファ含む）のみをウィジェット化して
    /// 上下を `Space` で埋めることで大量のブランチ/タグでも高速に描画します。
    fn view_list(&self) -> Element<'_, Message> {
        let total = self.cached_rows.len();
        if total == 0 {
            return mouse_area(
                container(
                    text(tr(self.lang, TextKey::NoMatchingItems))
                        .size(13)
                        .color(crate::theme::color(
                            crate::theme::current_resolved_theme(),
                            crate::theme::ColorKey::TextMuted,
                        )),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(crate::views::panel_container_style),
            )
            .on_press(Message::ClearSelection)
            .into();
        }

        let vp_h = self.list_viewport_height.max(100.0);
        let scroll_offset = self.current_scroll_offset();
        let max_effective = (self.total_cached_height() - vp_h).max(0.0);
        let effective_scroll = (scroll_offset - LIST_VERTICAL_PADDING)
            .max(0.0)
            .min(max_effective);
        let (first_idx, last_idx, top_spacer, bottom_spacer) = match self.active_tab {
            // タグタブは全行が固定高さ（ROW_HEIGHT）なので O(1) の固定高さ算出を使う
            ActiveTab::Tags => crate::views::compute_fixed_virtual_window(
                total,
                ROW_HEIGHT,
                effective_scroll,
                vp_h,
                2,
            ),
            ActiveTab::Branches => crate::views::compute_virtual_window_from_offsets(
                &self.row_offsets,
                effective_scroll,
                vp_h,
                2,
            ),
        };

        let resolved_theme = crate::theme::current_resolved_theme();
        let colors = ListRowColors::from_theme(resolved_theme);

        let mut content = Column::new().width(Length::Fill);
        // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾をまたいだ際に
        // Column の子インデックスがズレて EllipsizedText のキャッシュが無効化されるのを防ぐ。
        content = content.push(Space::new().height(top_spacer));

        for row_item in &self.cached_rows[first_idx..last_idx] {
            match row_item {
                FlatRow::SectionHeader(section) => {
                    let (title, open, msg) = match section {
                        RefSection::Local => (
                            format!("Local Branches ({})", self.filtered_local.len()),
                            self.local_open,
                            Message::ToggleLocal,
                        ),
                        RefSection::Remote => (
                            format!("Remote Branches ({})", self.filtered_remote.len()),
                            self.remote_open,
                            Message::ToggleRemote,
                        ),
                        RefSection::Tag => continue,
                    };
                    content = content.push(section_header(
                        title,
                        open,
                        *section == RefSection::Remote,
                        msg,
                    ));
                }
                FlatRow::Item(section, idx, is_even) => match section {
                    RefSection::Local => {
                        content = content.push(self.view_local_row(
                            *idx,
                            &self.snapshot.local[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                    RefSection::Remote => {
                        content = content.push(self.view_remote_row(
                            *idx,
                            &self.snapshot.remote[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                    RefSection::Tag => {
                        content = content.push(self.view_tag_row(
                            *idx,
                            &self.snapshot.tags[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                },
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

    /// ローカルブランチ行の UI を構築します。
    ///
    /// 左側: チェックアイコン（現在ブランチのみ） / ブランチ名 / `remote deleted` バッジ /
    ///       アップストリームツールチップ付き地球アイコン / ahead・behind バッジ
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_local_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Local, name)) if name == &item.name);

        let icon_el: Element<'a, Message> = if item.is_current {
            container(
                text(ICON_CHECK)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.branch_current),
            )
            .width(18.0)
            .center_x(18.0)
            .into()
        } else {
            Space::new().width(18.0).into()
        };

        let name_text = ellipsized_text(&item.name)
            .size(13.0)
            .width(Length::Fill)
            .color(if item.is_current {
                colors.branch_current
            } else {
                colors.text_primary
            });

        let mut left = row![icon_el, name_text]
            .spacing(6)
            .width(Length::Fill)
            .align_y(Alignment::Center);

        if item.is_gone {
            left = left.push(badge_container(
                text("remote deleted").size(11),
                colors.badge_warning_bg,
            ));
        } else if let Some(upstream) = &item.upstream {
            let globe_icon = container(
                text(ICON_GLOBE)
                    .font(ICON_FONT)
                    .size(12)
                    .color(colors.git_renamed),
            )
            .width(20.0)
            .height(ROW_HEIGHT)
            .center_x(20.0)
            .center_y(ROW_HEIGHT);
            left = left.push(crate::views::lazy_info_tooltip(
                globe_icon,
                format!("Upstream: {upstream}"),
            ));
            if let Some(badge) =
                crate::views::ahead_behind_badge(item.ahead as usize, item.behind as usize)
            {
                left = left.push(badge);
            }
        }

        ref_row_container(
            row![left, row_meta(item, colors)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            is_selected,
            is_even,
            RefSection::Local,
            idx,
        )
    }

    /// リモート追跡ブランチ行の UI を構築します。
    ///
    /// 左側: 地球アイコン / リモートブランチ名
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_remote_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Remote, name)) if name == &item.name);

        let left = row![
            container(
                text(ICON_GLOBE)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.git_renamed),
            )
            .width(18.0)
            .center_x(18.0),
            ellipsized_text(&item.name)
                .size(13.0)
                .width(Length::Fill)
                .color(colors.text_primary),
        ]
        .spacing(6)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        ref_row_container(
            row![left, row_meta(item, colors)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            is_selected,
            is_even,
            RefSection::Remote,
            idx,
        )
    }

    /// タグ行の UI を構築します。
    ///
    /// 左側: タグアイコン / タグ名 / 注釈付きタグの場合は `i` アイコン（ホバーでツールチップ表示） / 未プッシュタグの場合は `local only` バッジ
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_tag_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Tag, name)) if name == &item.name);

        let mut left = row![
            container(
                text(ICON_TAG)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.text_warning),
            )
            .width(18.0)
            .center_x(18.0),
            ellipsized_text(&item.name)
                .size(13.0)
                .width(Length::Fill)
                .color(colors.text_primary),
        ]
        .spacing(6)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        if let Some(annotation) = &item.annotation {
            let info_icon = container(
                text(ICON_INFO)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.text_muted),
            )
            .width(22.0)
            .height(ROW_HEIGHT)
            .center_x(22.0)
            .center_y(ROW_HEIGHT);
            left = left.push(crate::views::lazy_info_tooltip(
                info_icon,
                annotation.as_str(),
            ));
        }

        if item.is_unpushed_tag {
            left = left.push(badge_container(
                text("local only").size(11),
                colors.badge_neutral_bg,
            ));
        }

        let row_content: Element<'a, Message> = row![left, row_meta(item, colors)]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into();

        ref_row_container(row_content, is_selected, is_even, RefSection::Tag, idx)
    }

    /// 右クリックコンテキストメニューのオーバーレイ UI を構築します。
    ///
    /// `menu.section`（Local / Remote / Tag）に応じて利用可能な操作項目を動的に組み立て、
    /// ウィンドウ端からはみ出さないように座標をクランプして配置します。
    /// メニュー外クリックで閉じるための透明 `mouse_area` で画面全体を覆います。
    fn view_context_menu<'a>(
        &'a self,
        menu: &'a ContextMenuState,
        locked: bool,
    ) -> Element<'a, Message> {
        let busy = locked || self.loading;
        let mut items = Column::new().spacing(2).width(300.0);

        if locked {
            items = items
                .push(
                    container(
                        text(tr(self.lang, TextKey::SpecialStatusLocked))
                            .size(12)
                            .color(crate::theme::color(
                                crate::theme::current_resolved_theme(),
                                crate::theme::ColorKey::TextWarning,
                            )),
                    )
                    .padding([4, 8]),
                )
                .push(rule::horizontal(1));
        }

        let current_branch = self
            .snapshot
            .local
            .iter()
            .find(|b| b.is_current)
            .map(|b| b.name.as_str());

        match menu.section {
            RefSection::Local => {
                if let Some(item) = self
                    .snapshot
                    .local
                    .iter()
                    .find(|b| b.name == menu.item_name)
                {
                    let can_switch = !item.is_current && !busy;
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        tr(self.lang, TextKey::MenuSwitch),
                        can_switch.then(|| Message::SwitchLocal(item.name.clone())),
                    ));

                    let behind_upstream = if item.behind >= 1 {
                        item.upstream.as_ref().map(|u| (u.clone(), item.behind))
                    } else {
                        None
                    };
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        tr(self.lang, TextKey::MenuCreateNewBranch),
                        (!busy).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/heads/{}", item.name),
                            behind_upstream,
                            force_no_track: false,
                        }),
                    ));

                    let can_pull = item.is_current && item.upstream.is_some() && !busy;
                    items = items.push(menu_item(
                        icons::DOWNLOAD,
                        tr(self.lang, TextKey::MenuPull),
                        can_pull.then_some(Message::OpenPullDialog),
                    ));

                    let can_ff = !item.is_current
                        && item.upstream.is_some()
                        && item.ahead == 0
                        && item.behind >= 1
                        && !busy;
                    items = items.push(menu_item(
                        icons::DOWNLOAD,
                        tr(self.lang, TextKey::FastForwardPull),
                        can_ff.then(|| Message::FastForwardPull(item.name.clone())),
                    ));

                    let can_push = can_push_local_branch(item, busy);
                    let push_msg = if !can_push {
                        None
                    } else if item.is_current {
                        Some(Message::OpenPushDialog)
                    } else {
                        Some(Message::PushLocalBranch(item.name.clone()))
                    };
                    items = items.push(menu_item(
                        icons::CLOUD_UPLOAD,
                        tr(self.lang, TextKey::MenuPush),
                        push_msg,
                    ));

                    let merge_label = merge_into_label(self.lang, current_branch);
                    let can_merge = !item.is_current && current_branch.is_some() && !busy;
                    items = items.push(menu_item(
                        icons::MERGE,
                        merge_label,
                        can_merge.then(|| Message::OpenMerge(format!("refs/heads/{}", item.name))),
                    ));

                    items = items.push(menu_item(
                        icons::LOG,
                        tr(self.lang, TextKey::MenuLog),
                        (!busy).then(|| Message::OpenLog(item.name.clone())),
                    ));

                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyName),
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyCommitInfo),
                        Some(Message::CopyCommitInfo(format!("refs/heads/{}", item.name))),
                    ));

                    items = items.push(rule::horizontal(1));

                    let can_rename = item.name != "main"
                        && item.name != "master"
                        && (item.upstream.is_none() || item.is_gone)
                        && !busy;
                    items = items.push(menu_item(
                        icons::PENCIL,
                        tr(self.lang, TextKey::MenuRename),
                        can_rename.then(|| Message::OpenRenameBranch(item.name.clone())),
                    ));

                    let can_delete = !item.is_current && !busy;
                    items = items.push(menu_item(
                        icons::TRASH,
                        tr(self.lang, TextKey::DeleteButton),
                        can_delete.then(|| Message::RequestDeleteLocalBranch(item.name.clone())),
                    ));
                }
            }
            RefSection::Remote => {
                if let Some(item) = self
                    .snapshot
                    .remote
                    .iter()
                    .find(|b| b.name == menu.item_name)
                {
                    let local_short = item
                        .name
                        .split_once('/')
                        .map(|(_, b)| b)
                        .unwrap_or(&item.name);
                    let already_tracked_or_exists = self.snapshot.local.iter().any(|b| {
                        b.upstream.as_deref() == Some(item.name.as_str()) || b.name == local_short
                    });

                    let can_track = !already_tracked_or_exists && !busy;
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        tr(self.lang, TextKey::MenuSwitchCreateLocalTrack),
                        can_track.then(|| Message::SwitchRemote(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        tr(self.lang, TextKey::CreateLocalBranchNoSwitch),
                        can_track.then(|| {
                            Message::CreateLocalBranch(local_short.to_string(), item.name.clone())
                        }),
                    ));
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        tr(self.lang, TextKey::MenuCreateNewBranch),
                        (!busy).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/remotes/{}", item.name),
                            behind_upstream: None,
                            force_no_track: true,
                        }),
                    ));

                    let merge_label = merge_into_label(self.lang, current_branch);
                    items = items.push(menu_item(
                        icons::MERGE,
                        merge_label,
                        (current_branch.is_some() && !busy)
                            .then(|| Message::OpenMerge(format!("refs/remotes/{}", item.name))),
                    ));

                    items = items.push(menu_item(
                        icons::LOG,
                        tr(self.lang, TextKey::MenuLog),
                        (!busy).then(|| Message::OpenLog(item.name.clone())),
                    ));

                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyName),
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyCommitInfo),
                        Some(Message::CopyCommitInfo(format!(
                            "refs/remotes/{}",
                            item.name
                        ))),
                    ));

                    items = items.push(rule::horizontal(1));

                    let branch_part = item
                        .name
                        .split_once('/')
                        .map(|(_, b)| b)
                        .unwrap_or(&item.name);
                    let is_init_default = self
                        .snapshot
                        .init_default_branch
                        .as_deref()
                        .is_some_and(|d| d == branch_part);
                    let is_protected = self.snapshot.protected_remote_branches.contains(&item.name);
                    let can_delete_remote = !item.name.ends_with("/HEAD")
                        && branch_part != "main"
                        && branch_part != "master"
                        && !is_init_default
                        && !is_protected
                        && !busy;
                    items = items.push(menu_item(
                        icons::TRASH,
                        tr(self.lang, TextKey::DeleteButton),
                        can_delete_remote.then(|| Message::DeleteRemoteBranch(item.name.clone())),
                    ));
                }
            }
            RefSection::Tag => {
                if let Some(item) = self.snapshot.tags.iter().find(|t| t.name == menu.item_name) {
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        tr(self.lang, TextKey::MenuCreateNewBranch),
                        (!busy).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/tags/{}", item.name),
                            behind_upstream: None,
                            force_no_track: false,
                        }),
                    ));
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        tr(self.lang, TextKey::SwitchDetachedPreview),
                        (!busy).then(|| Message::SwitchTag(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CLOUD_UPLOAD,
                        tr(self.lang, TextKey::MenuPushToRemote),
                        (item.is_unpushed_tag && !busy)
                            .then(|| Message::PushTag(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyName),
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyCommitInfo),
                        Some(Message::CopyCommitInfo(format!("refs/tags/{}", item.name))),
                    ));
                    items = items.push(rule::horizontal(1));
                    items = items.push(menu_item(
                        icons::TRASH,
                        tr(self.lang, TextKey::DeleteButton),
                        (!busy).then(|| {
                            Message::RequestDeleteTag(item.name.clone(), item.is_unpushed_tag)
                        }),
                    ));
                }
            }
        }

        let card = container(items).padding(4).style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::MenuBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        });

        let menu_height_est = match menu.section {
            RefSection::Local => 380.0,
            RefSection::Remote => 290.0,
            RefSection::Tag => 200.0,
        } + if locked { 35.0 } else { 0.0 };
        let x = menu
            .position
            .x
            .min((self.window_size.width - 316.0).max(8.0))
            .max(8.0);
        let y = menu
            .position
            .y
            .min((self.window_size.height - menu_height_est).max(8.0))
            .max(8.0);

        let positioned = column![Space::new().height(y), row![Space::new().width(x), card],];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu)
        .on_right_press(Message::CloseContextMenu)
        .into()
    }

    /// 新規ブランチ作成モーダルダイアログの UI を構築します。
    ///
    /// ベース参照名、アップストリーム遅延警告（該当時）、ブランチ名入力欄、
    /// 作成後すぐ切り替えるかのチェックボックス、Create / Cancel ボタンを配置します。
    fn view_create_modal<'a>(&'a self, d: &'a CreateBranchDialogState) -> Element<'a, Message> {
        let can_ok = !d.name.trim().is_empty();
        let ok_btn = button(text(tr(self.lang, TextKey::CreateButton)).size(13)).padding([6, 14]);
        let ok_btn = if can_ok {
            ok_btn.on_press(Message::ConfirmCreateBranch)
        } else {
            ok_btn
        };

        let base_display = d
            .base_ref
            .strip_prefix("refs/heads/")
            .or_else(|| d.base_ref.strip_prefix("refs/remotes/"))
            .or_else(|| d.base_ref.strip_prefix("refs/tags/"))
            .unwrap_or(&d.base_ref);

        let resolved_theme = crate::theme::current_resolved_theme();
        let base_label: Element<'a, Message> = {
            let label = row![
                text(format!("Base: {base_display}"))
                    .size(12)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextSecondary,
                    )),
                text(ICON_INFO)
                    .font(ICON_FONT)
                    .size(12)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextSecondary,
                    )),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            if let Some(tip) = &d.base_tooltip {
                crate::views::info_tooltip(label, tip.as_str())
            } else {
                label.into()
            }
        };

        let mut col = column![
            text(tr(self.lang, TextKey::CreateNewBranchTitle)).size(16),
            base_label,
        ]
        .spacing(10)
        .width(440);

        if let Some((upstream, behind)) = &d.behind_upstream {
            col = col.push(badge_container(
                row![
                    text(ICON_WARNING).font(ICON_FONT).size(12),
                    text(tr_behind_warning(self.lang, base_display, *behind)).size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
            col = col.push(
                checkbox(d.use_upstream)
                    .label(tr_use_upstream_latest(self.lang, upstream))
                    .on_toggle(Message::CreateBranchUseUpstreamToggled)
                    .size(15)
                    .text_size(13),
            );
        }

        col = col.push(
            row![
                text(tr(self.lang, TextKey::BranchNameLabel)).size(13),
                text_input("New branch name", &d.name)
                    .on_input(Message::CreateBranchNameChanged)
                    .on_submit(Message::ConfirmCreateBranch)
                    .size(13)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        col = col.push(
            checkbox(d.switch_after_create)
                .label(tr(self.lang, TextKey::SwitchAfterCreate))
                .on_toggle(Message::CreateBranchSwitchToggled)
                .size(15)
                .text_size(13),
        );
        col = col.push(
            row![
                space::horizontal(),
                ok_btn,
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::CancelCreateBranch),
            ]
            .spacing(8),
        );

        modal_backdrop(col)
    }

    /// ブランチリネームモーダルダイアログの UI を構築します。
    fn view_rename_modal<'a>(&'a self, d: &'a RenameDialogState) -> Element<'a, Message> {
        let can_ok = !d.new_name.trim().is_empty() && d.new_name.trim() != d.old_name;
        let ok_btn = button(text(tr(self.lang, TextKey::RenameButton)).size(13)).padding([6, 14]);
        let ok_btn = if can_ok {
            ok_btn.on_press(Message::ConfirmRenameBranch)
        } else {
            ok_btn
        };

        modal_backdrop(
            column![
                text(tr(self.lang, TextKey::RenameBranchTitle)).size(16),
                text(format!("From: {}", d.old_name))
                    .size(12)
                    .color(crate::theme::color(
                        crate::theme::current_resolved_theme(),
                        crate::theme::ColorKey::TextSecondary
                    )),
                row![
                    text(tr(self.lang, TextKey::NewNameLabel)).size(13),
                    text_input("New branch name", &d.new_name)
                        .on_input(Message::RenameNewNameChanged)
                        .on_submit(Message::ConfirmRenameBranch)
                        .size(13)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    space::horizontal(),
                    ok_btn,
                    button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(Message::CancelRenameBranch),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .width(420),
        )
    }

    /// ブランチ / タグ削除確認モーダルダイアログの UI を構築します。
    ///
    /// 通常削除（`-d`）、強制削除（`-D`）、タグ削除（リモート同時削除チェック付き）の
    /// 3パターンを切り替えて表示します。
    fn view_delete_modal<'a>(&'a self, d: &'a DeleteConfirmKind) -> Element<'a, Message> {
        let mut col = Column::new().spacing(12).width(440);
        match d {
            DeleteConfirmKind::FetchAllBranches(remote) => {
                col = col.push(text(tr(self.lang, TextKey::FetchAllBranchesTitle)).size(16));
                col = col.push(text(tr_fetch_all_branches_confirm(self.lang, remote)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(
                            text(tr(self.lang, TextKey::FetchAllBranchesConfirmButton)).size(13)
                        )
                        .padding([6, 14])
                        .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::LocalBranchSafe(branch) => {
                col = col.push(text(tr(self.lang, TextKey::DeleteBranchTitle)).size(16));
                col = col.push(text(tr_delete_branch_confirm(self.lang, branch)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::LocalBranchForce(branch) => {
                col = col.push(
                    text(tr(self.lang, TextKey::ForceDeleteBranchTitle))
                        .size(16)
                        .color(crate::theme::color(
                            crate::theme::current_resolved_theme(),
                            crate::theme::ColorKey::TextError,
                        )),
                );
                col = col.push(text(tr_force_delete_branch_confirm(self.lang, branch)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::ForceDeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::Tag {
                name,
                can_delete_remote,
                remote_name,
                delete_remote,
            } => {
                col = col.push(text(tr(self.lang, TextKey::DeleteTagTitle)).size(16));
                col = col.push(
                    text(tr(self.lang, TextKey::ConfirmDeleteTag).replace("{name}", name)).size(13),
                );
                if *can_delete_remote {
                    let r_label = remote_name.as_deref().unwrap_or("origin");
                    col = col.push(
                        checkbox(*delete_remote)
                            .label(
                                tr(self.lang, TextKey::DeleteTagAlsoRemote)
                                    .replace("{remote}", r_label),
                            )
                            .on_toggle(Message::DeleteTagRemoteToggled)
                            .size(15)
                            .text_size(13),
                    );
                }
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
        }
        modal_backdrop(col)
    }

    /// エラーメッセージ表示用モーダルダイアログの UI を構築します（Copy / Close ボタン付き）。
    fn view_error_modal<'a>(&'a self, err: &'a str) -> Element<'a, Message> {
        crate::views::message_modal(
            crate::views::ModalSeverity::Error,
            tr(self.lang, TextKey::OperationFailedTitle),
            scrollable(text(err).size(13)).height(Length::Fixed(120.0)),
            460.0,
            Some(crate::views::ModalCopy {
                tooltip_label: tr(self.lang, TextKey::CopyButton),
                on_press: Message::CopyError,
            }),
            vec![
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .padding([6, 16])
                    .on_press(Message::DismissError)
                    .into(),
            ],
        )
    }
}

/// タブバー用の切り替えボタンを構築します（アクティブ状態に応じて背景色・枠線を変更）。
fn tab_button<'a>(
    icon: &'static str,
    label: String,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![text(icon).font(ICON_FONT).size(13), text(label).size(13),]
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

/// コンテキストメニューの1項目を構築します。`on_press` が `None` の場合は無効状態（グレーアウト）で描画します。
fn menu_item<'a>(
    icon: char,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if let Some(msg) = on_press {
        icon_menu_button(icon, label, msg)
    } else {
        let icon_box = container(text(icon.to_string()).font(ICON_FONT).size(13).color(
            crate::theme::color(
                crate::theme::current_resolved_theme(),
                crate::theme::ColorKey::TextDisabled,
            ),
        ))
        .width(22.0)
        .center_x(22.0);
        let label_text = text(label.into()).size(13).color(crate::theme::color(
            crate::theme::current_resolved_theme(),
            crate::theme::ColorKey::TextDisabled,
        ));

        container(
            row![icon_box, label_text]
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([4, 8])
        .into()
    }
}

/// 折りたたみ可能なセクションヘッダー行（Local Branches / Remote Branches）を構築します。
fn section_header<'a>(
    title: String,
    open: bool,
    has_top_margin: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    let icon = if open {
        ICON_CARET_DOWN
    } else {
        ICON_CARET_RIGHT
    };
    let toggle_btn = button(
        row![
            text(icon).font(ICON_FONT).size(11),
            text(title).size(13).font(crate::fonts::ui_bold_font()),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(22.0)
    .padding([0, 4])
    .style(|theme, _status| button::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ..Default::default()
    })
    .on_press(on_toggle);

    let top_margin = if has_top_margin {
        HEADER_TOP_MARGIN
    } else {
        0.0
    };
    let mut header_col = Column::new()
        .width(Length::Fill)
        .height(HEADER_ROW_HEIGHT + top_margin);
    if has_top_margin {
        header_col = header_col.push(Space::new().height(HEADER_TOP_MARGIN));
    }
    header_col
        .push(
            container(toggle_btn)
                .height(22.0)
                .width(Length::Fill)
                .align_y(Alignment::Center),
        )
        .push(Space::new().height(6.0))
        .into()
}

/// リスト行描画で共通利用する解決済みテーマカラー群（`view_list()` ごとに1回だけ算出）。
struct ListRowColors {
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    text_warning: Color,
    branch_current: Color,
    git_renamed: Color,
    badge_warning_bg: Color,
    badge_neutral_bg: Color,
}

impl ListRowColors {
    fn from_theme(resolved_theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            text_primary: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary),
            text_secondary: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::TextSecondary,
            ),
            text_muted: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            text_warning: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextWarning),
            branch_current: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BranchCurrent,
            ),
            git_renamed: crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed),
            badge_warning_bg: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeWarningBg,
            ),
            badge_neutral_bg: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeNeutralBg,
            ),
        }
    }
}

/// 各行の右端に配置するメタ情報（短縮コミットハッシュ + コミット日時）を構築します。
fn row_meta<'a>(item: &'a RefItem, colors: &ListRowColors) -> Element<'a, Message> {
    row![
        text(&item.short_hash)
            .font(crate::fonts::mono_font())
            .size(13)
            .wrapping(text::Wrapping::None)
            .color(colors.text_secondary),
        container(
            text(&item.date)
                .size(13)
                .wrapping(text::Wrapping::None)
                .color(colors.text_muted),
        )
        .width(155.0)
        .align_x(Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// ローカルブランチの `Push...` メニュー項目が活性かどうかを判定します。
/// カレントブランチ、未追跡ブランチ、またはリモートで削除されたブランチ（`[gone]`）の場合に有効です。
pub(super) fn can_push_local_branch(item: &RefItem, locked: bool) -> bool {
    (item.is_current || item.upstream.is_none() || item.is_gone) && !locked
}

/// コンテキストメニューの「Merge into '<current>'」ラベルを生成します（長いブランチ名は中央省略）。
fn merge_into_label(lang: Lang, current_branch: Option<&str>) -> String {
    match current_branch {
        Some(cb) => tr_merge_into_branch(lang, &middle_ellipsis(cb, 22)),
        None => tr(lang, TextKey::MenuMergeIntoCurrent).to_string(),
    }
}

/// 参照行の共通コンテナを構築します。選択状態・ホバー・ゼブラ背景と左クリック/右クリックイベントを付与します。
fn ref_row_container<'a>(
    content: impl Into<Element<'a, Message>>,
    selected: bool,
    is_even: bool,
    section: RefSection,
    idx: usize,
) -> Element<'a, Message> {
    let row_btn = button(content)
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([2, 6])
        .style(move |theme, status| {
            crate::views::table_row_button_style(theme, status, selected, is_even)
        })
        .on_press(Message::RowClicked(section, idx));
    mouse_area(row_btn)
        .on_right_press(Message::RowRightClicked(section, idx))
        .into()
}

/// モーダルダイアログ用の共通背景オーバーレイ（半透明バックドロップ＋中央カード）を構築します。
fn modal_backdrop<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let card = container(content)
        .padding(18)
        .style(crate::views::card_container_style);

    crate::views::modal_backdrop(card)
}

/// 指定文字数を超える文字列を中央省略（`head...tail`）形式に整形します。
pub(super) fn middle_ellipsis(s: &str, max_chars: usize) -> Cow<'_, str> {
    // UTF-8 の文字数は常にバイト長以下であるため、s.len() <= max_chars なら全文字走査不要
    if max_chars < 5 || s.len() <= max_chars {
        return Cow::Borrowed(s);
    }
    let char_count = s.chars().count();
    if char_count <= max_chars {
        return Cow::Borrowed(s);
    }
    let keep = (max_chars - 3) / 2;
    let head_end = s.char_indices().nth(keep).map_or(s.len(), |(idx, _)| idx);
    let tail_start = s
        .char_indices()
        .nth(char_count - keep)
        .map_or(s.len(), |(idx, _)| idx);
    Cow::Owned(format!("{}...{}", &s[..head_end], &s[tail_start..]))
}
