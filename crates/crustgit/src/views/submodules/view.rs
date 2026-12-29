//! Submodules 画面の UI 描画（view）ロジック。

use iced::widget::{
    Space, button, checkbox, column, container, mouse_area, row, rule, scrollable, space, stack,
    text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{Lang, TextKey, tr, tr_selected_count};
use crate::views::{badge_container, icon_menu_button};

use super::{Message, ROW_HEIGHT, SubmoduleStatus, SubmodulesView};

impl SubmoduleStatus {
    /// 現在の表示言語に応じた状態バッジのラベル文字列を返します。
    fn label(self, lang: Lang) -> &'static str {
        match self {
            SubmoduleStatus::Synced => tr(lang, TextKey::SubmoduleStatusSynced),
            SubmoduleStatus::Uninitialized => tr(lang, TextKey::SubmoduleStatusUninitialized),
            SubmoduleStatus::Modified => tr(lang, TextKey::SubmoduleStatusModified),
            SubmoduleStatus::Conflict => tr(lang, TextKey::SubmoduleStatusConflict),
        }
    }

    /// 状態種別に応じたバッジの背景色を返します。
    fn badge_color(self, theme: crate::theme::ResolvedTheme) -> Color {
        match self {
            SubmoduleStatus::Synced => {
                crate::theme::color(theme, crate::theme::ColorKey::BadgeSuccessBg)
            }
            SubmoduleStatus::Uninitialized => {
                crate::theme::color(theme, crate::theme::ColorKey::BadgeNeutralBg)
            }
            SubmoduleStatus::Modified => {
                crate::theme::color(theme, crate::theme::ColorKey::BadgeWarningBg)
            }
            SubmoduleStatus::Conflict => {
                crate::theme::color(theme, crate::theme::ColorKey::BadgeErrorBg)
            }
        }
    }
}

impl SubmodulesView {
    /// 画面全体の描画（Iced の View フェーズ）。
    ///
    /// レイアウト構成:
    /// 1. `top_bar`: 画面タイトル・リポジトリパス・Recursive チェックボックス・Refresh ボタン
    /// 2. `center`: サブモジュール一覧テーブル（Status / Path / Commit / Branch）または空メッセージ
    /// 3. `bottom_bar`: 選択件数・Init / Update / Close ボタン
    /// 4. オーバーレイ層（`stack`）: 右クリックコンテキストメニュー、エラーダイアログ
    pub fn view(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();

        // 1-a. ヘッダー行（アイコン + "Submodules" + "|" + リポジトリパス）
        let header_row = row![
            text(icons::SUBMODULES.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text("Submodules").size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(self.working_dir.display().to_string())
                .size(14)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderPath
                ))
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        // 1-b. Refresh ボタン（読み込み中は押下不可にする）
        let mut refresh_btn =
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(13)).padding([4, 8]);
        if !self.loading {
            refresh_btn = refresh_btn.on_press(Message::Refresh);
        }

        // 1. トップバー全体（ヘッダー行 + オプション/操作行）
        let top_bar = column![
            header_row,
            row![
                checkbox(self.recursive)
                    .label(tr(self.lang, TextKey::SubmoduleRecursiveLabel))
                    .on_toggle(Message::RecursiveToggled)
                    .size(15)
                    .text_size(13),
                space::horizontal(),
                if self.loading {
                    Element::from(text(tr(self.lang, TextKey::LoadingLabel)).size(12).color(
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
                    ))
                } else {
                    Element::from(Space::new().width(0))
                },
                tooltip(
                    refresh_btn,
                    tooltip_box("Refresh"),
                    tooltip::Position::Bottom,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        // 2. 中央エリア：サブモジュール一覧テーブル（空かつ読み込み完了時は案内テキストを表示）
        let center: Element<'_, Message> = if self.entries.is_empty() && !self.loading {
            mouse_area(
                container(text(tr(self.lang, TextKey::NoSubmodules)).size(13).color(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
                ))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .on_press(Message::ClearSelection)
            .into()
        } else {
            let bold_font = crate::fonts::ui_bold_font();
            // 2-a. テーブルヘッダー行（Status / Path / Commit / Branch）
            let header = container(
                row![
                    text("Status")
                        .size(13)
                        .font(bold_font)
                        .width(Length::Fixed(120.0)),
                    text("Path").size(13).font(bold_font).width(Length::Fill),
                    text("Commit")
                        .size(13)
                        .font(bold_font)
                        .width(Length::Fixed(90.0)),
                    text("Branch")
                        .size(13)
                        .font(bold_font)
                        .width(Length::Fixed(140.0)),
                ]
                .spacing(8)
                .padding([4, 10])
                .align_y(Alignment::Center),
            )
            .style(|theme| container::Style {
                background: Some(Background::Color(
                    crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme),
                )),
                ..Default::default()
            });

            // 2-b. テーブルデータ行の構築
            let mut rows_col = column![].spacing(1).width(Length::Fill);
            for (idx, entry) in self.entries.iter().enumerate() {
                let selected = self.sel.is_selected(idx);
                // 選択状態および奇数/偶数行に応じた背景色の決定（ゼブラストライプ）
                let bg = if selected {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::RowSelectedBg)
                } else if idx % 2 == 1 {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::SurfacePanelBg)
                } else {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::SurfaceCardBg)
                };

                // Status 列：状態に応じた色付きバッジ
                let status_badge = container(badge_container(
                    text(entry.status.label(self.lang))
                        .size(12)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextOnBadge,
                        )),
                    entry.status.badge_color(resolved_theme),
                ))
                .width(Length::Fixed(120.0));

                // Path 列：サブモジュールの相対パス
                let path_cell = text(&entry.path)
                    .size(13)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fill);

                // Commit 列：短縮ハッシュ（等幅フォント）＋初期化済みならコミット詳細ツールチップ
                let commit_label = text(&entry.short_hash)
                    .font(crate::fonts::mono_font())
                    .size(13);
                let commit_cell: Element<'_, Message> = if let Some(tip) = &entry.commit_tooltip {
                    container(tooltip(
                        commit_label,
                        tooltip_box(tip.as_str()),
                        tooltip::Position::Top,
                    ))
                    .width(Length::Fixed(90.0))
                    .into()
                } else {
                    container(commit_label).width(Length::Fixed(90.0)).into()
                };

                // Branch 列：追従ブランチ名（未設定時は "-"）
                let branch_cell = text(entry.branch.as_deref().unwrap_or("-"))
                    .size(13)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fixed(140.0));

                let row_content = container(
                    row![status_badge, path_cell, commit_cell, branch_cell]
                        .spacing(8)
                        .padding([0, 10])
                        .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(ROW_HEIGHT))
                .center_y(Length::Fixed(ROW_HEIGHT))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    ..Default::default()
                });

                // 行ごとの左クリック（選択/ダブルクリック）・右クリック（コンテキストメニュー）イベントを紐付け
                let interactive_row = mouse_area(row_content)
                    .on_press(Message::RowClicked(idx))
                    .on_right_press(Message::RowRightClicked(idx));

                rows_col = rows_col.push(interactive_row);
            }

            // スクロール可能なリスト本体（行以外の空白クリックで選択解除）
            let list_body = mouse_area(
                container(
                    scrollable(rows_col)
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .width(Length::Fill)
                .height(Length::Fill),
            )
            .on_press(Message::ClearSelection);

            column![header, rule::horizontal(1), list_body]
                .height(Length::Fill)
                .into()
        };

        // 3. ボトムバー：選択件数表示と操作ボタン（Init / Update / Close）
        let selected_count = self.sel.selected.len();
        let can_run = selected_count > 0 && !self.loading;

        let mut init_btn =
            button(text(tr(self.lang, TextKey::InitButton)).size(13)).padding([6, 14]);
        let mut update_btn =
            button(text(tr(self.lang, TextKey::UpdateButton)).size(13)).padding([6, 14]);
        // 1件以上選択されており、かつ読み込み中でない場合のみ Init / Update を活性化
        if can_run {
            init_btn = init_btn.on_press(Message::RunInit);
            update_btn = update_btn.on_press(Message::RunUpdate);
        }

        let bottom_bar = row![
            text(tr_selected_count(self.lang, selected_count))
                .size(12)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextMuted
                )),
            space::horizontal(),
            tooltip(
                init_btn,
                tooltip_box(tr(self.lang, TextKey::SubmoduleInitTooltip)),
                tooltip::Position::Top,
            ),
            tooltip(
                update_btn,
                tooltip_box(tr(self.lang, TextKey::SubmoduleUpdateTooltip)),
                tooltip::Position::Top,
            ),
            button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                .padding([6, 14])
                .on_press(Message::CloseWindow),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        // ベースレイヤーの組み立て
        let base = column![
            top_bar,
            rule::horizontal(1),
            center,
            rule::horizontal(1),
            bottom_bar,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        let mut layers: Vec<Element<'_, Message>> = vec![base.into()];

        // 4-a. コンテキストメニューオーバーレイ（右クリック時）
        if let Some(cm) = &self.context_menu
            && let Some(entry) = self.entries.get(cm.entry_index)
        {
            // 単一選択かつ初期化済みの場合のみ「Open Changes」「Open Logs」を活性化
            let single_initialized =
                self.sel.selected.len() == 1 && entry.status != SubmoduleStatus::Uninitialized;
            let changes_item = menu_item(
                icons::GIT_BRANCH_STAGED_CHANGES,
                tr(self.lang, TextKey::OpenChangesButton),
                single_initialized.then(|| Message::OpenSubmoduleChanges(entry.path.clone())),
            );
            let logs_item = menu_item(
                icons::LOG,
                tr(self.lang, TextKey::OpenLogsButton),
                single_initialized.then(|| Message::OpenSubmoduleLogs(entry.path.clone())),
            );

            let menu_box = container(column![changes_item, logs_item].spacing(2).width(180.0))
                .padding(4)
                .style(|theme| container::Style {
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

            // ウィンドウ端からはみ出さないようにメニュー表示座標をクランプ
            let menu_w = 188.0_f32;
            let menu_h = 68.0_f32;
            let max_x = (self.window_size.width - menu_w - 8.0).max(0.0);
            let max_y = (self.window_size.height - menu_h - 8.0).max(0.0);
            let pos_x = cm.position.x.clamp(0.0, max_x);
            let pos_y = cm.position.y.clamp(0.0, max_y);

            let positioned = column![
                Space::new().height(pos_y),
                row![Space::new().width(pos_x), menu_box],
            ];

            // メニュー外の左・右クリックでメニューを閉じる透明オーバーレイ
            let overlay = mouse_area(
                container(positioned)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::DismissContextMenu)
            .on_right_press(Message::DismissContextMenu);

            layers.push(overlay.into());
        }

        // 4-b. エラーダイアログオーバーレイ（読み込み失敗時等）
        if let Some(err_msg) = &self.error_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Error,
                tr(self.lang, TextKey::OperationFailedTitle),
                scrollable(text(crate::git::output::sanitize_display_text(err_msg)).size(13))
                    .height(Length::Fixed(120.0)),
                460.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: Message::CopyError,
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(Message::CloseErrorDialog)
                        .into(),
                ],
            ));
        }

        stack(layers).into()
    }
}

/// ツールチップ用の統一ダークスタイルコンテナを生成します。
fn tooltip_box<'a>(label: impl Into<String>) -> Element<'a, Message> {
    container(text(label.into()).size(12))
        .padding([4, 8])
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::TooltipBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// コンテキストメニュー項目（非活性時はグレーアウト表示）。
fn menu_item<'a>(
    icon: char,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if let Some(msg) = on_press {
        icon_menu_button(icon, label, msg)
    } else {
        let resolved_theme = crate::theme::current_resolved_theme();
        let icon_box = container(text(icon.to_string()).font(ICON_FONT).size(13).color(
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextDisabled),
        ))
        .width(22.0)
        .center_x(22.0);
        let label_text = text(label.into()).size(13).color(crate::theme::color(
            resolved_theme,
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
