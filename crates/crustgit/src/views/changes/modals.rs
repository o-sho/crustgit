//! Changes 画面の各種モーダルダイアログ描画。

use iced::widget::{Column, button, column, container, row, scrollable, space, text};
use iced::{Element, Length};

use crate::i18n::{TextKey, tr};

use super::{ActiveModal, ChangesApp, Message};

impl ChangesApp {
    /// 画面内モーダル（削除確認・Revert 確認・コミット履歴・エラー表示・Stash 作成）を描画します。
    pub(super) fn view_modal<'a>(&'a self, modal: &'a ActiveModal) -> Element<'a, Message> {
        // モーダル種別ごとのカード中身を構築
        let card_content: Element<'a, Message> = match modal {
            ActiveModal::DeleteConfirm(state) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmDeleteTitle),
                    text(format!("Delete selected {} file(s)?", state.paths.len())).size(13),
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
                        button(text(tr(self.lang(), TextKey::CloseButton)))
                            .on_press(Message::CloseModal),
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
                        scrollable(text(path_list).font(crate::fonts::mono_font()).size(12),)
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
                    text(tr(
                        self.lang(),
                        TextKey::ConfirmResolveCurrentMarkersMessage
                    ))
                    .size(13),
                    container(
                        scrollable(text(path_list).font(crate::fonts::mono_font()).size(12),)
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
