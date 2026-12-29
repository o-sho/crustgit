//! Logs 画面のステップ別操作結果モーダルおよび通知ダイアログ描画。

use iced::widget::{Column, Row, button, container, row, scrollable, space, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr};
use crate::views::components::styles::badge_container;
use crate::views::components::table_utils::ellipsized_text;
use crate::views::components::tooltip::lazy_info_tooltip;

use super::actions::{ActionResultStatus, ActionStepStatus};
use super::{LogsViewApp, Message, ResultModalState};

impl LogsViewApp {
    /// ステップ別操作結果モーダル（詳細出力・コピー・`[Changes を開く]` 付き）を構築します。
    ///
    /// `modal_backdrop`（`ModalBlocker`）でラップすることで、背面 Logs 画面へのイベント貫通を遮断します。
    pub(super) fn view_result_modal<'a>(
        &self,
        state: &'a ResultModalState,
    ) -> Element<'a, Message> {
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
    pub(super) fn view_notice_dialog<'a>(&self, msg: &'a str) -> Element<'a, Message> {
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
