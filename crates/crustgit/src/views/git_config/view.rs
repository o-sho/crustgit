//! Git Config 閲覧画面の UI 描画。

use iced::widget::{
    Space, button, column, container, mouse_area, opaque, row, rule, scrollable, space, stack,
    text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons, mono_font};
use crate::i18n::{TextKey, tr};
use crate::theme::{self, ColorKey};
use crate::views::components::table_utils::{col_resize_handle, ellipsized_text};
use crate::views::{
    ModalCopy, ModalSeverity, TEXT_INPUT_PADDING, badge_container, compute_fixed_virtual_window,
    icon_menu_button, lazy_info_tooltip, menu_container_style, message_modal,
    panel_container_style, table_row_button_style,
};

use super::data::{ConfigScope, GitConfigEntry};
use super::{ConfigColTarget, ConfigTab, GitConfigView, Message, OVERSCAN_ROWS, ROW_HEIGHT};

impl GitConfigView {
    /// Git Config 閲覧画面全体を描画します。
    pub fn view(&self) -> Element<'_, Message> {
        let header = self.view_header();
        let table = self.view_table();
        let footer = self.view_footer();

        let base = column![header, table, footer]
            .spacing(10)
            .width(Length::Fill)
            .height(Length::Fill);

        // ベース画面の上に、必要に応じてコンテキストメニュー → エラーモーダルを重ねる
        let mut layers: Vec<Element<'_, Message>> = vec![
            container(base)
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(|theme| container::Style {
                    background: Some(Background::Color(ColorKey::SurfacePanelBg.from_iced(theme))),
                    ..Default::default()
                })
                .into(),
        ];

        if let Some(menu) = &self.context_menu
            && let Some(entry) = self.entry_at(menu.row_index)
        {
            layers.push(self.view_context_menu(entry, menu.position));
        }

        if let Some(err) = &self.error_message {
            layers.push(self.view_error_modal(err));
        }

        stack(layers).into()
    }

    /// タイトルバー・フィルタ入力欄・タブ切替行を含むヘッダー領域を描画します。
    fn view_header(&self) -> Element<'_, Message> {
        let resolved_theme = theme::current_resolved_theme();
        let mut title_row = row![
            text(icons::GIT_CONFIG.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(theme::color(resolved_theme, ColorKey::HeaderIcon)),
            text("Git Config").size(16),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if self.is_git_repo {
            title_row = title_row
                .push(text("|").size(14).style(|theme| text::Style {
                    color: Some(ColorKey::HeaderSeparator.from_iced(theme)),
                }))
                .push(
                    text(self.working_dir.to_string_lossy().to_string())
                        .size(14)
                        .style(|theme| text::Style {
                            color: Some(ColorKey::HeaderPath.from_iced(theme)),
                        }),
                );
        }

        let mut refresh_btn =
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(13)).padding([4, 8]);
        if !self.is_loading {
            refresh_btn = refresh_btn.on_press(Message::Refresh);
        }

        let row1 = row![title_row, space::horizontal(), refresh_btn]
            .spacing(8)
            .align_y(Alignment::Center);

        let filter_input = text_input(
            tr(self.lang, TextKey::GitConfigFilterPlaceholder),
            &self.filter_text,
        )
        .size(13)
        .padding(TEXT_INPUT_PADDING)
        .on_input(Message::FilterChanged)
        .width(Length::Fill);

        let row2 = row![
            text("Filter:").size(13).style(|theme| text::Style {
                color: Some(ColorKey::TextSecondary.from_iced(theme)),
            }),
            filter_input,
            button(text("x").size(12))
                .padding([3, 8])
                .on_press(Message::ClearFilter),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut tabs_row = row![tab_button(
            format!("Active ({})", self.filtered_active.len()),
            self.active_tab == ConfigTab::Active,
            Message::SelectTab(ConfigTab::Active),
        )]
        .spacing(6)
        .align_y(Alignment::Center);

        tabs_row = tabs_row.push(text("|").size(13).style(|theme| text::Style {
            color: Some(ColorKey::TextMuted.from_iced(theme)),
        }));

        for tab in self.visible_tabs() {
            if tab == ConfigTab::Active {
                continue;
            }
            let count = self.entries_for_tab(tab).len();
            tabs_row = tabs_row.push(tab_button(
                format!("{} ({})", tab.label(), count),
                self.active_tab == tab,
                Message::SelectTab(tab),
            ));
        }

        container(column![row1, row2, tabs_row].spacing(8))
            .width(Length::Fill)
            .into()
    }

    /// カラムヘッダーと仮想スクロール対応のテーブル本体を描画します。
    fn view_table(&self) -> Element<'_, Message> {
        let entries = self.current_entries();
        let (key_w, value_w) = self.table_cols.effective_widths(self.window_size.width);
        let row_total_w = self.table_cols.row_total_width(self.window_size.width);

        let header_content = container(
            row![
                container(text("Key").size(13).style(|theme| text::Style {
                    color: Some(ColorKey::TextSecondary.from_iced(theme)),
                }))
                .width(Length::Fixed(key_w))
                .padding([0, 6]),
                col_resize_handle(Message::ColResizePressed(ConfigColTarget::Key)),
                container(text("Value").size(13).style(|theme| text::Style {
                    color: Some(ColorKey::TextSecondary.from_iced(theme)),
                }))
                .width(Length::Fixed(value_w))
                .padding([0, 6]),
                col_resize_handle(Message::ColResizePressed(ConfigColTarget::Value)),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .width(Length::Fixed(row_total_w))
        .height(Length::Fixed(ROW_HEIGHT))
        .padding([0, 8])
        .center_y(Length::Fixed(ROW_HEIGHT));

        let header_scroll = container(
            scrollable(header_content)
                .id(self.table_cols.header_scroll_id.clone())
                .direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new()
                        .width(0)
                        .margin(0)
                        .scroller_width(0),
                ))
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                ColorKey::SurfaceTableHeaderBg.from_iced(theme),
            )),
            ..Default::default()
        });

        let body: Element<'_, Message> = if self.is_loading && self.snapshot.is_none() {
            container(
                text(tr(self.lang, TextKey::LoadingLabel))
                    .size(13)
                    .style(|theme| text::Style {
                        color: Some(ColorKey::TextMuted.from_iced(theme)),
                    }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if entries.is_empty() {
            let empty_msg = if !self.is_git_repo && self.active_tab == ConfigTab::Local {
                tr(self.lang, TextKey::GitConfigNotGitRepo)
            } else if !self.filter_text.trim().is_empty() {
                tr(self.lang, TextKey::NoMatchingItems)
            } else {
                tr(self.lang, TextKey::GitConfigEmpty)
            };
            mouse_area(
                container(text(empty_msg).size(13).style(|theme| text::Style {
                    color: Some(ColorKey::TextMuted.from_iced(theme)),
                }))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .on_press(Message::ClearSelection)
            .into()
        } else {
            let scroll_y = *self.scroll_offsets_y.get(&self.active_tab).unwrap_or(&0.0);
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                entries.len(),
                ROW_HEIGHT,
                scroll_y,
                self.viewport_height,
                OVERSCAN_ROWS,
            );
            let show_badge = self.active_tab == ConfigTab::Active;
            let mut list_col = column![Space::new().height(Length::Fixed(top_spacer))];
            if let Some(snapshot) = &self.snapshot {
                for (offset, &entry_idx) in entries[start..end].iter().enumerate() {
                    let idx = start + offset;
                    let entry = &snapshot.entries[entry_idx];
                    list_col = list_col.push(self.view_row(
                        idx,
                        entry,
                        self.selected_index == Some(idx),
                        show_badge,
                        key_w,
                        value_w,
                        row_total_w,
                    ));
                }
            }
            list_col = list_col.push(Space::new().height(Length::Fixed(bottom_spacer)));
            mouse_area(
                scrollable(list_col.width(Length::Fixed(row_total_w)))
                    .id(self.body_scroll_id.clone())
                    .direction(scrollable::Direction::Both {
                        vertical: scrollable::Scrollbar::default(),
                        horizontal: scrollable::Scrollbar::default(),
                    })
                    .on_scroll(Message::TableScrolled)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::ClearSelection)
            .into()
        };

        container(
            column![header_scroll, rule::horizontal(1), body]
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(panel_container_style)
        .into()
    }

    /// テーブルの 1 行を描画します（Active タブではスコープバッジを併記）。
    #[allow(clippy::too_many_arguments)]
    fn view_row<'a>(
        &'a self,
        index: usize,
        entry: &'a GitConfigEntry,
        selected: bool,
        show_badge: bool,
        key_w: f32,
        value_w: f32,
        row_total_w: f32,
    ) -> Element<'a, Message> {
        let key_cell = container(ellipsized_text(&entry.key).size(13).width(Length::Fill))
            .width(Length::Fixed(key_w))
            .padding([0, 6]);

        let value_inner: Element<'a, Message> = if show_badge {
            let (badge_char, bg_key) = scope_badge_style(entry.scope);
            let resolved = theme::current_resolved_theme();
            let badge = badge_container(
                container(
                    text(badge_char)
                        .font(mono_font())
                        .size(11)
                        .color(theme::color(resolved, ColorKey::TextOnBadge)),
                )
                .width(Length::Fixed(22.0))
                .center_x(Length::Fixed(22.0)),
                theme::color(resolved, bg_key),
            );
            let badge_with_tip = lazy_info_tooltip(badge, entry.origin.as_str());
            row![
                badge_with_tip,
                ellipsized_text(&entry.display_value)
                    .size(13)
                    .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .into()
        } else {
            lazy_info_tooltip(
                ellipsized_text(&entry.display_value)
                    .size(13)
                    .width(Length::Fill),
                entry.origin.as_str(),
            )
        };

        let value_cell = container(value_inner)
            .width(Length::Fixed(value_w))
            .padding([0, 6]);

        let row_content = row![
            key_cell,
            Space::new().width(Length::Fixed(6.0)),
            value_cell,
            Space::new().width(Length::Fixed(6.0)),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .height(Length::Fixed(ROW_HEIGHT));

        let is_even = index.is_multiple_of(2);
        let row_btn = button(row_content)
            .width(Length::Fixed(row_total_w))
            .height(Length::Fixed(ROW_HEIGHT))
            .padding([0, 8])
            .style(move |theme, status| table_row_button_style(theme, status, selected, is_even))
            .on_press(Message::RowSelected(index));

        mouse_area(row_btn)
            .on_right_press(Message::RowRightClicked(index))
            .into()
    }

    /// 現在のタブ名と表示件数を示すフッターを描画します。
    fn view_footer(&self) -> Element<'_, Message> {
        let label = if self.is_loading && self.snapshot.is_none() {
            tr(self.lang, TextKey::LoadingLabel).to_string()
        } else {
            format!(
                "{}: {}",
                self.active_tab.label(),
                self.current_entries().len()
            )
        };
        container(
            row![
                text(label).size(12).style(|theme| text::Style {
                    color: Some(ColorKey::TextSecondary.from_iced(theme)),
                }),
                space::horizontal(),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .into()
    }

    /// 右クリック位置にコンテキストメニューを重ねて描画します。
    fn view_context_menu<'a>(
        &'a self,
        entry: &'a GitConfigEntry,
        position: iced::Point,
    ) -> Element<'a, Message> {
        const MENU_W: f32 = 260.0;
        const MENU_H: f32 = 148.0;
        // ウィンドウ外へはみ出さないよう表示位置をクランプ
        let max_x = (self.window_size.width - MENU_W - 8.0).max(4.0);
        let max_y = (self.window_size.height - MENU_H - 8.0).max(4.0);
        let x = position.x.clamp(4.0, max_x);
        let y = position.y.clamp(4.0, max_y);

        let key = entry.key.clone();
        let value = entry.value.clone().unwrap_or_default();
        let key_value = format!("{}={}", entry.key, value);
        let has_origin = entry.origin_path.is_some();
        let origin_path = entry.origin_path.clone();

        let open_label = tr(self.lang, TextKey::MenuOpenConfigFileInExplorer);
        let open_item: Element<'a, Message> = if has_origin {
            icon_menu_button(
                icons::FOLDER_OPEN,
                open_label,
                Message::OpenOriginInExplorer(origin_path),
            )
        } else {
            button(
                row![
                    container(
                        text(icons::FOLDER_OPEN.to_string())
                            .font(ICON_FONT)
                            .size(13)
                            .style(|theme| text::Style {
                                color: Some(ColorKey::TextDisabled.from_iced(theme)),
                            }),
                    )
                    .width(Length::Fixed(22.0))
                    .center_x(Length::Fixed(22.0)),
                    text(open_label).size(13).style(|theme| text::Style {
                        color: Some(ColorKey::TextDisabled.from_iced(theme)),
                    }),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([5, 8])
            .style(|_theme, _status| button::Style {
                background: None,
                ..Default::default()
            })
            .into()
        };

        let menu_box = container(
            column![
                icon_menu_button(
                    icons::CONTENT_COPY,
                    tr(self.lang, TextKey::MenuCopyKey),
                    Message::CopyKey(key),
                ),
                icon_menu_button(
                    icons::CONTENT_COPY,
                    tr(self.lang, TextKey::MenuCopyValue),
                    Message::CopyValue(value),
                ),
                icon_menu_button(
                    icons::CONTENT_COPY,
                    tr(self.lang, TextKey::MenuCopyKeyValue),
                    Message::CopyKeyValue(key_value),
                ),
                rule::horizontal(1),
                open_item,
            ]
            .spacing(2)
            .padding(4)
            .width(Length::Fixed(MENU_W)),
        )
        .style(menu_container_style);

        let backdrop = mouse_area(
            container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu)
        .on_right_press(Message::CloseContextMenu);

        let positioned = column![
            Space::new().height(Length::Fixed(y)),
            row![Space::new().width(Length::Fixed(x)), opaque(menu_box)],
        ];

        stack([backdrop.into(), positioned.into()]).into()
    }

    /// エラーメッセージ表示用のモーダルダイアログを描画します。
    fn view_error_modal<'a>(&'a self, err: &'a str) -> Element<'a, Message> {
        let body = container(scrollable(text(err).size(13)).height(Length::Shrink))
            .width(Length::Fill)
            .max_height(260.0);
        let ok_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(13))
            .padding([5, 14])
            .on_press(Message::DismissError);
        message_modal(
            ModalSeverity::Error,
            tr(self.lang, TextKey::OperationFailedTitle),
            body,
            460.0,
            Some(ModalCopy {
                tooltip_label: tr(self.lang, TextKey::CopyButton),
                on_press: Message::CopyError(err.to_string()),
            }),
            vec![ok_btn.into()],
        )
    }
}

/// Active タブのスコープバッジ表示文字と背景色キーを返します。
fn scope_badge_style(scope: ConfigScope) -> (&'static str, ColorKey) {
    match scope {
        ConfigScope::Local => ("L", ColorKey::BadgeSuccessBg),
        ConfigScope::Global => ("G", ColorKey::BadgeWarningBg),
        ConfigScope::System => ("S", ColorKey::BadgeNeutralBg),
        ConfigScope::Worktree => ("W", ColorKey::BadgeInfoBg),
        ConfigScope::Other => ("?", ColorKey::BadgeNeutralBg),
    }
}

/// アクティブ状態に応じたスタイル付きタブボタンを生成します。
fn tab_button<'a>(label: String, active: bool, on_press: Message) -> Element<'a, Message> {
    button(text(label).size(13))
        .padding([5, 14])
        .style(move |theme, status| {
            let bg = if active {
                ColorKey::TabActiveBg.from_iced(theme)
            } else {
                match status {
                    button::Status::Hovered => ColorKey::TabHoverBg.from_iced(theme),
                    _ => ColorKey::TabInactiveBg.from_iced(theme),
                }
            };
            let border_color = if active {
                ColorKey::TabActiveBorder.from_iced(theme)
            } else {
                ColorKey::TabInactiveBorder.from_iced(theme)
            };
            button::Style {
                background: Some(Background::Color(bg)),
                text_color: if active {
                    ColorKey::TextPrimary.from_iced(theme)
                } else {
                    ColorKey::TextSecondary.from_iced(theme)
                },
                border: Border {
                    radius: 4.0.into(),
                    width: 1.0,
                    color: border_color,
                },
                shadow: iced::Shadow {
                    color: Color::TRANSPARENT,
                    ..Default::default()
                },
                snap: true,
            }
        })
        .on_press(on_press)
        .into()
}
