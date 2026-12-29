//! Stash Manager の Elm `view` 実装・サブコンポーネント描画関数・スタイル定義。

use iced::widget::{
    Column, Space, button, column, container, mouse_area, row, rule, scrollable, space, stack,
    text, text_input,
};
use iced::{Alignment, Background, Border, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{Lang, TextKey, tr};
use crate::views::{badge_container, icon_menu_button};

use super::{
    FILE_ROW_HEIGHT, STASH_ROW_HEIGHT, StashContextMenu, StashContextTarget, StashManagerApp,
    StashManagerAppMsg, StashManagerMsg, StashManagerState, VIRTUAL_OVERSCAN,
};

impl StashManagerState {
    /// モーダル UI を描画します。
    pub fn view(&self, lang: Lang) -> Element<'_, StashManagerMsg> {
        let busy = self.loading_list || self.loading_action;
        let has_stash = self
            .selected_stash_idx
            .and_then(|i| self.stashes.get(i))
            .is_some();

        // ====================================================================
        // 1. メインヘッダー（アイコン・タイトル・リポジトリパス・Loading・Clear All・Refresh）
        // ====================================================================
        let mut clear_btn =
            button(text(tr(lang, TextKey::ClearAllButton)).size(13)).padding([4, 10]);
        if !busy && !self.stashes.is_empty() {
            clear_btn = clear_btn.on_press(StashManagerMsg::RequestClearAll);
        }
        let mut refresh_btn =
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(14)).padding([4, 8]);
        if !busy {
            refresh_btn = refresh_btn.on_press(StashManagerMsg::Refresh);
        }
        let refresh_btn = crate::views::info_tooltip(refresh_btn, tr(lang, TextKey::RefreshButton));

        let resolved_theme = crate::theme::current_resolved_theme();
        let mut header = row![
            text(icons::STASH.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Stash").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            container(
                text(self.working_dir_display.as_str())
                    .size(14)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::HeaderPath
                    ))
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if busy || self.loading_files {
            header = header.push(text(tr(lang, TextKey::LoadingLabel)).size(12).color(
                crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            ));
        }
        header = header.push(clear_btn).push(refresh_btn);

        // ====================================================================
        // 2. 上ペイン: Stash 一覧（高さ 45%）
        //    各行にセレクタバッジ・メッセージ・日時を表示し、左/右クリックをハンドル
        // ====================================================================
        let top_pane: Element<'_, StashManagerMsg> = if self.loading_list && self.stashes.is_empty()
        {
            container(text(tr(lang, TextKey::LoadingLabel)).size(13))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else if self.stashes.is_empty() {
            container(text(tr(lang, TextKey::StashManagerEmpty)).size(13).color(
                crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            ))
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            let (start, end, top_spacer, bottom_spacer) =
                crate::views::compute_fixed_virtual_window(
                    self.stashes.len(),
                    STASH_ROW_HEIGHT,
                    self.stash_scroll_offset,
                    self.stash_viewport_height.max(100.0),
                    VIRTUAL_OVERSCAN,
                );
            let mut content = Column::new().width(Length::Fill);
            // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界での子インデックスずれを防ぐ
            content = content.push(Space::new().height(top_spacer));

            for (idx, entry) in self
                .stashes
                .iter()
                .enumerate()
                .skip(start)
                .take(end - start)
            {
                let selected = self.selected_stash_idx == Some(idx);
                let row_content = row![
                    badge_container(
                        text(&entry.selector).size(11),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg),
                    ),
                    container(text(&entry.message).size(13).wrapping(text::Wrapping::None),)
                        .width(Length::Fill)
                        .clip(true),
                    text(&entry.date_formatted)
                        .size(11)
                        .wrapping(text::Wrapping::None)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextMuted
                        )),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                let row_box = container(row_content)
                    .width(Length::Fill)
                    .height(Length::Fixed(STASH_ROW_HEIGHT))
                    .padding([2, 6])
                    .center_y(Length::Fixed(STASH_ROW_HEIGHT))
                    .style(move |_theme| list_row_container_style(selected, resolved_theme));

                // 各 Stash 行：左クリックで選択、右クリックでコンテキストメニュー表示
                content = content.push(
                    mouse_area(row_box)
                        .on_press(StashManagerMsg::SelectStash(idx))
                        .on_right_press(StashManagerMsg::RightClickStash(idx)),
                );
            }
            content = content.push(Space::new().height(bottom_spacer));

            // 余白クリックで Stash 選択を解除するための透明背景レイヤー
            let bg_clear = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press(StashManagerMsg::ClearStashSelection);

            stack![
                bg_clear,
                scrollable(content)
                    .id(self.stash_scroll_id.clone())
                    .on_scroll(StashManagerMsg::StashListScrolled)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        // ====================================================================
        // 3. 下ペイン: 選択中 Stash の変更ファイル一覧（高さ 55%）
        //    ステータス色分け・パス・リネーム元を表示し、ダブルクリック/右クリックで Diff 起動
        // ====================================================================
        let bottom_pane: Element<'_, StashManagerMsg> =
            if !has_stash {
                container(text(tr(lang, TextKey::StashSelectPrompt)).size(13).color(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
                ))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            } else if self.loading_files {
                container(text(tr(lang, TextKey::LoadingLabel)).size(13))
                    .padding(12)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into()
            } else if self.files.is_empty() {
                container(text(tr(lang, TextKey::StashFilesEmpty)).size(13).color(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
                ))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            } else {
                let (start, end, top_spacer, bottom_spacer) =
                    crate::views::compute_fixed_virtual_window(
                        self.files.len(),
                        FILE_ROW_HEIGHT,
                        self.files_scroll_offset,
                        self.files_viewport_height.max(100.0),
                        VIRTUAL_OVERSCAN,
                    );
                let mut content = Column::new().width(Length::Fill);
                // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界での子インデックスずれを防ぐ
                content = content.push(Space::new().height(top_spacer));

                for (idx, file) in self.files.iter().enumerate().skip(start).take(end - start) {
                    let selected = self.selected_file_idx == Some(idx);
                    let status_color = match file.status_code.chars().next() {
                        Some('A') | Some('?') => {
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::GitAdded)
                        }
                        Some('D') => {
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::GitDeleted)
                        }
                        Some('R') | Some('C') => {
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed)
                        }
                        _ => {
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::GitModified)
                        }
                    };
                    let mut row_content = row![
                        text(&file.status_code)
                            .size(12)
                            .color(status_color)
                            .width(34),
                        text(&file.path).size(13).wrapping(text::Wrapping::None),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);

                    if let Some(orig) = &file.orig_path {
                        row_content = row_content.push(
                            text(format!("[← {orig}]"))
                                .size(12)
                                .wrapping(text::Wrapping::None)
                                .color(crate::theme::color(
                                    resolved_theme,
                                    crate::theme::ColorKey::TextMuted,
                                )),
                        );
                    }

                    let row_box = container(row_content)
                        .width(Length::Fill)
                        .height(Length::Fixed(FILE_ROW_HEIGHT))
                        .padding([2, 6])
                        .center_y(Length::Fixed(FILE_ROW_HEIGHT))
                        .clip(true)
                        .style(move |_theme| list_row_container_style(selected, resolved_theme));

                    // 各ファイル行：左クリックで選択（ダブルクリックで Diff 起動）、右クリックでメニュー表示
                    content = content.push(
                        mouse_area(row_box)
                            .on_press(StashManagerMsg::SelectFile(idx))
                            .on_right_press(StashManagerMsg::RightClickFile(idx)),
                    );
                }
                content = content.push(Space::new().height(bottom_spacer));

                // 余白クリックでファイル選択を解除するための透明背景レイヤー
                let bg_clear = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                    .on_press(StashManagerMsg::ClearFileSelection);

                stack![
                    bg_clear,
                    scrollable(content)
                        .id(self.files_scroll_id.clone())
                        .on_scroll(StashManagerMsg::FilesListScrolled)
                        .width(Length::Fill)
                        .height(Length::Fill),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            };

        let body = column![
            container(top_pane)
                .width(Length::Fill)
                .height(Length::FillPortion(45))
                .padding(6)
                .style(crate::views::panel_container_style),
            container(bottom_pane)
                .width(Length::Fill)
                .height(Length::FillPortion(55))
                .padding(6)
                .style(crate::views::panel_container_style),
        ]
        .spacing(8)
        .height(Length::Fill);

        let base: Element<'_, StashManagerMsg> = container(column![header, body].spacing(10))
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

        // ====================================================================
        // 4. レイヤー構成（ベース画面 + コンテキストメニュー + サブダイアログ）
        // ====================================================================
        let mut layers: Vec<Element<'_, StashManagerMsg>> = vec![base];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu, lang));
        }

        // サブダイアログ表示中（親画面の上に重ねて表示し、イベントをブロックする）
        if let Some(dlg) = &self.create_branch_dialog {
            let valid = !dlg.branch_name.trim().is_empty();
            let mut create_btn =
                button(text(tr(lang, TextKey::CreateButton)).size(13)).padding([6, 14]);
            if valid && !busy {
                create_btn = create_btn.on_press(StashManagerMsg::SubmitCreateBranch);
            }
            let from_row: Element<'_, StashManagerMsg> = if let Some(tip) = &dlg.tooltip {
                let info_icon = container(
                    text(icons::INFO.to_string())
                        .font(ICON_FONT)
                        .size(13)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextMuted,
                        )),
                )
                .center_x(20.0)
                .center_y(20.0);
                row![
                    text(format!("From: {}", dlg.selector)).size(12),
                    crate::views::info_tooltip(info_icon, tip.as_str()),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else {
                text(format!("From: {}", dlg.selector)).size(12).into()
            };

            let card = container(
                column![
                    text(tr(lang, TextKey::CreateBranchFromStashTitle)).size(16),
                    from_row,
                    text(tr(lang, TextKey::StashBranchNameLabel)).size(13),
                    text_input("branch-name", &dlg.branch_name)
                        .on_input(StashManagerMsg::BranchNameChanged)
                        .on_submit(StashManagerMsg::SubmitCreateBranch)
                        .size(13)
                        .padding(6),
                    row![
                        space::horizontal(),
                        create_btn,
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(StashManagerMsg::CancelCreateBranch),
                    ]
                    .spacing(8),
                ]
                .spacing(10),
            )
            .width(440)
            .padding(16)
            .style(crate::views::card_container_style);

            layers.push(crate::views::modal_backdrop(card));
        } else if let Some(sel) = &self.drop_confirm {
            let body = column![
                text(tr(lang, TextKey::StashDropConfirm)).size(13),
                text(sel).size(12).color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextSecondary
                )),
            ]
            .spacing(8);

            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(lang, TextKey::DropStashTitle),
                body,
                440.0,
                None,
                vec![
                    button(text(tr(lang, TextKey::DropButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::ConfirmDrop)
                        .into(),
                    button(text(tr(lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::CancelDrop)
                        .into(),
                ],
            ));
        } else if self.clear_confirm {
            let warning_badge = badge_container(
                row![
                    text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                    text(tr(lang, TextKey::StashClearAllWarning)).size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
            );
            let body = column![
                warning_badge,
                text(tr(lang, TextKey::StashClearAllConfirm)).size(13),
            ]
            .spacing(10);

            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(lang, TextKey::ClearAllStashesTitle),
                body,
                460.0,
                None,
                vec![
                    button(text(tr(lang, TextKey::ClearAllButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::ConfirmClearAll)
                        .into(),
                    button(text(tr(lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::CancelClearAll)
                        .into(),
                ],
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 右クリックコンテキストメニュー（Stash 用 / File 用）を描画します。
    /// ウィンドウ端からはみ出さないように座標をクランプし、メニュー外クリックで閉じます。
    fn view_context_menu(
        &self,
        menu: &StashContextMenu,
        lang: Lang,
    ) -> Element<'_, StashManagerMsg> {
        let busy = self.loading_list || self.loading_action;
        let mut items = column![].spacing(2).width(230.0);

        match menu.target {
            StashContextTarget::Stash(idx) => {
                if !busy {
                    items = items
                        .push(icon_menu_button(
                            icons::STASH_APPLY,
                            tr(lang, TextKey::MenuApply),
                            StashManagerMsg::ContextApply(idx),
                        ))
                        .push(icon_menu_button(
                            icons::STASH_POP,
                            tr(lang, TextKey::MenuPop),
                            StashManagerMsg::ContextPop(idx),
                        ))
                        .push(rule::horizontal(1))
                        .push(icon_menu_button(
                            icons::GIT_BRANCH,
                            tr(lang, TextKey::MenuCreateBranchFromStash),
                            StashManagerMsg::ContextCreateBranch(idx),
                        ))
                        .push(rule::horizontal(1))
                        .push(icon_menu_button(
                            icons::TRASH,
                            tr(lang, TextKey::MenuDrop),
                            StashManagerMsg::ContextDrop(idx),
                        ));
                }
            }
            StashContextTarget::File(idx) => {
                if !busy {
                    items = items.push(icon_menu_button(
                        icons::DIFF,
                        tr(lang, TextKey::MenuDiff),
                        StashManagerMsg::ContextDiff(idx),
                    ));
                }
            }
        }

        let card = container(items)
            .padding(4)
            .style(crate::views::menu_container_style);

        let menu_w = 238.0_f32;
        let menu_h = match menu.target {
            StashContextTarget::Stash(_) => 145.0_f32,
            StashContextTarget::File(_) => 42.0_f32,
        };
        let max_x = (self.window_size.width - menu_w - 8.0).max(0.0);
        let max_y = (self.window_size.height - menu_h - 8.0).max(0.0);
        let pos_x = menu.position.x.clamp(0.0, max_x);
        let pos_y = menu.position.y.clamp(0.0, max_y);

        let positioned = column![
            Space::new().height(pos_y),
            row![Space::new().width(pos_x), card],
        ];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(StashManagerMsg::CloseContextMenu)
        .on_right_press(StashManagerMsg::CloseContextMenu)
        .into()
    }
}

impl StashManagerApp {
    /// ベース画面（`StashManagerState::view`）とエラー/通知ダイアログをレイヤー合成して描画します。
    pub(super) fn view(&self) -> Element<'_, StashManagerAppMsg> {
        let base = self.state.view(self.lang).map(StashManagerAppMsg::Inner);
        let mut layers: Vec<Element<'_, StashManagerAppMsg>> = vec![base];

        if let Some(err) = &self.error_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Error,
                tr(self.lang, TextKey::OperationFailedTitle),
                scrollable(text(err.replace('\t', "    ")).size(13)).height(Length::Fixed(120.0)),
                460.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: StashManagerAppMsg::CopyError(err.clone()),
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(StashManagerAppMsg::DismissError)
                        .into(),
                ],
            ));
        } else if let Some(notice) = &self.notice_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(self.lang, TextKey::NoticeTitle),
                scrollable(text(notice.as_str()).size(13)).height(Length::Shrink),
                420.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: StashManagerAppMsg::CopyNotice(notice.clone()),
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(StashManagerAppMsg::DismissNotice)
                        .into(),
                ],
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// 選択状態に応じたリスト行コンテナのスタイルを返します。
fn list_row_container_style(
    selected: bool,
    resolved_theme: crate::theme::ResolvedTheme,
) -> container::Style {
    let bg = if selected {
        Some(Background::Color(crate::theme::color(
            resolved_theme,
            crate::theme::ColorKey::RowSelectedBg,
        )))
    } else {
        None
    };
    container::Style {
        background: bg,
        text_color: Some(crate::theme::color(
            resolved_theme,
            crate::theme::ColorKey::TextPrimary,
        )),
        border: Border {
            radius: 3.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}
