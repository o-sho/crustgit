//! Logs 画面アクション用モーダルダイアログ描画モジュール。

use iced::widget::{
    Column, button, checkbox, column, container, radio, row, scrollable, space, text, text_editor,
    text_input,
};
use iced::{Alignment, Element, Length};

use crate::fonts::ICON_FONT;
use crate::i18n::{Lang, TextKey, tr};
use crate::theme::{ColorKey, color, current_resolved_theme};
use crate::views::{badge_container, info_tooltip};

use super::types::{ActionCommitTarget, LogsActionMessage, LogsActionModal, ResetMode};

const ICON_WARNING: &str = "\u{ea6c}";
const ICON_INFO: &str = "\u{ea74}";

/// 警告／エラー文言用の角丸バッジコンテナを構築します（`docs/ui.md` 0.4節準拠）。
fn modal_alert_badge<'a>(msg: &'a str, bg_key: ColorKey) -> Element<'a, LogsActionMessage> {
    let resolved = current_resolved_theme();
    badge_container(
        row![
            text(ICON_WARNING).font(ICON_FONT).size(12),
            text(msg).size(12),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        color(resolved, bg_key),
    )
    .into()
}

/// 確認モーダル用の対象コミット一覧（縦積み・高さ上限＋スクロール）を構築します。
fn view_commit_targets_list<'a>(
    commits: &'a [ActionCommitTarget],
) -> Element<'a, LogsActionMessage> {
    let mut list = Column::new().spacing(2);
    for target in commits {
        list = list.push(
            row![
                text(target.short_hash.as_str())
                    .font(crate::fonts::mono_font())
                    .size(12),
                text(target.subject.as_str()).size(12),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    container(scrollable(list).height(Length::Shrink))
        .max_height(160.0)
        .into()
}

/// モーダル共通の右寄せフッターボタン群（確定 / キャンセル）を構築します。
fn modal_confirm_footer<'a>(
    confirm_label: &'a str,
    on_confirm: Option<LogsActionMessage>,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut ok_btn = button(text(confirm_label).size(13)).padding([6, 14]);
    if let Some(msg) = on_confirm {
        ok_btn = ok_btn.on_press(msg);
    }
    row![
        space::horizontal(),
        ok_btn,
        button(text(tr(lang, TextKey::CancelButton)).size(13))
            .padding([6, 14])
            .on_press(LogsActionMessage::CloseModal),
    ]
    .spacing(8)
    .into()
}

/// 現在開いているモーダルをカード型コンテナ付きの `iced::Element` として描画します。
pub(super) fn view_modal<'a>(
    modal: &'a LogsActionModal,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let body: Element<'a, LogsActionMessage> = match modal {
        LogsActionModal::Revert {
            commits_newest_first,
            has_merge,
            description,
        } => view_revert_modal(commits_newest_first, *has_merge, description, lang),
        LogsActionModal::Reset {
            short_hash,
            title_prefix,
            mode,
            is_pushed,
            ..
        } => view_reset_modal(short_hash, title_prefix, *mode, *is_pushed, lang),
        LogsActionModal::CherryPick {
            commits_oldest_first,
            description,
        } => view_cherry_pick_modal(commits_oldest_first, description, lang),
        LogsActionModal::RestoreFiles {
            newest_short_hash,
            desc_prefix,
            desc_suffix,
            more_label,
            paths,
            ..
        } => view_restore_files_modal(
            newest_short_hash,
            desc_prefix,
            desc_suffix,
            more_label.as_deref(),
            paths,
            lang,
        ),
        LogsActionModal::CreateTag {
            title,
            tag_name,
            annotation,
            push_to_remote,
            remote_name,
            push_label,
            ..
        } => view_create_tag_modal(
            title,
            tag_name,
            annotation,
            *push_to_remote,
            remote_name.is_some(),
            push_label,
            lang,
        ),
        LogsActionModal::DeleteTagSingle {
            confirm_message, ..
        } => view_delete_tag_single_modal(confirm_message, lang),
        LogsActionModal::DeleteTagSelect { tags, selected_idx } => {
            view_delete_tag_select_modal(tags, *selected_idx, lang)
        }
        LogsActionModal::EditMessage {
            title,
            message,
            is_pushed,
            other_author_warning,
            ..
        } => view_edit_message_modal(
            title,
            message,
            *is_pushed,
            other_author_warning.as_deref(),
            lang,
        ),
        LogsActionModal::CreateBranch {
            base_label,
            base_tooltip,
            branch_name,
            switch_after_create,
            ..
        } => view_create_branch_modal(
            base_label,
            base_tooltip,
            branch_name,
            *switch_after_create,
            lang,
        ),
    };

    // モーダル本体をカード型のコンテナで包む（背景色・枠線・角丸を適用）
    let card = container(body)
        .padding(16)
        .style(crate::views::card_container_style);

    crate::views::modal_backdrop(card)
}

/// 1. Revert 確認モーダル。
fn view_revert_modal<'a>(
    commits_newest_first: &'a [ActionCommitTarget],
    has_merge: bool,
    description: &'a str,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(480);
    col = col.push(text(tr(lang, TextKey::RevertCommitsTitle)).size(16));
    col = col.push(text(description).size(13));
    col = col.push(view_commit_targets_list(commits_newest_first));
    if has_merge {
        col = col.push(modal_alert_badge(
            tr(lang, TextKey::RevertMergeMainlineNote),
            ColorKey::BadgeWarningBg,
        ));
    }
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::RevertButton),
        Some(LogsActionMessage::ConfirmRevert),
        lang,
    ));
    col.into()
}

/// 2. Reset 確認・モード選択モーダル。
fn view_reset_modal<'a>(
    short_hash: &'a str,
    title_prefix: &'a str,
    mode: ResetMode,
    is_pushed: bool,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(460);
    col = col.push(
        row![
            text(title_prefix).size(16),
            text(short_hash).font(crate::fonts::mono_font()).size(16),
        ]
        .align_y(Alignment::Center),
    );
    if is_pushed {
        col = col.push(modal_alert_badge(
            tr(lang, TextKey::RewriteHistoryWarning),
            ColorKey::BadgeWarningBg,
        ));
    }
    if mode == ResetMode::Hard {
        col = col.push(modal_alert_badge(
            tr(lang, TextKey::ResetHardWarning),
            ColorKey::BadgeErrorBg,
        ));
    }
    col = col.push(
        column![
            radio(
                tr(lang, TextKey::ResetSoftOption),
                ResetMode::Soft,
                Some(mode),
                LogsActionMessage::ResetModeChanged,
            )
            .size(14),
            radio(
                tr(lang, TextKey::ResetMixedOption),
                ResetMode::Mixed,
                Some(mode),
                LogsActionMessage::ResetModeChanged,
            )
            .size(14),
            radio(
                tr(lang, TextKey::ResetHardOption),
                ResetMode::Hard,
                Some(mode),
                LogsActionMessage::ResetModeChanged,
            )
            .size(14),
        ]
        .spacing(6),
    );
    col = col.push(modal_confirm_footer(
        mode.button_label(),
        Some(LogsActionMessage::ConfirmReset),
        lang,
    ));
    col.into()
}

/// 3. Cherry-pick 確認モーダル。
fn view_cherry_pick_modal<'a>(
    commits_oldest_first: &'a [ActionCommitTarget],
    description: &'a str,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(480);
    col = col.push(text(tr(lang, TextKey::CherryPickCommitsTitle)).size(16));
    col = col.push(text(description).size(13));
    col = col.push(view_commit_targets_list(commits_oldest_first));
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::CherryPickButton),
        Some(LogsActionMessage::ConfirmCherryPick),
        lang,
    ));
    col.into()
}

/// 4. Restore Files 確認モーダル。
fn view_restore_files_modal<'a>(
    newest_short_hash: &'a str,
    desc_prefix: &'static str,
    desc_suffix: &'a str,
    more_label: Option<&'a str>,
    paths: &'a [String],
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(500);
    col = col.push(text(tr(lang, TextKey::RestoreFilesTitle)).size(16));
    col = col.push(
        row![
            text(desc_prefix).size(13),
            text(newest_short_hash)
                .font(crate::fonts::mono_font())
                .size(13),
            text(desc_suffix).size(13),
        ]
        .align_y(Alignment::Center),
    );
    let mut list = Column::new().spacing(2);
    for p in paths.iter().take(10) {
        list = list.push(text(p.as_str()).size(12));
    }
    if let Some(more) = more_label {
        list = list.push(text(more).size(12));
    }
    col = col.push(container(scrollable(list).height(Length::Shrink)).max_height(140.0));
    col = col.push(modal_alert_badge(
        tr(lang, TextKey::RestoreOverwriteWarning),
        ColorKey::BadgeWarningBg,
    ));
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::RestoreButton),
        Some(LogsActionMessage::ConfirmRestoreFiles),
        lang,
    ));
    col.into()
}

/// 5. Create Tag モーダル。
fn view_create_tag_modal<'a>(
    title: &'a str,
    tag_name: &'a str,
    annotation: &'a str,
    push_to_remote: bool,
    has_remote: bool,
    push_label: &'a str,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let can_ok = !tag_name.trim().is_empty();
    let mut col = Column::new().spacing(10).width(440);
    col = col.push(text(title).size(16));
    col = col.push(
        text_input(tr(lang, TextKey::TagNamePlaceholder), tag_name)
            .on_input(LogsActionMessage::TagNameChanged)
            .size(13)
            .padding(6),
    );
    col = col.push(
        text_input(tr(lang, TextKey::TagAnnotationPlaceholder), annotation)
            .on_input(LogsActionMessage::TagAnnotationChanged)
            .size(13)
            .padding(6),
    );
    // リモート未登録時は非活性状態で表示する（docs/ui.md 6.1節）
    let mut push_cb = checkbox(push_to_remote)
        .label(push_label)
        .size(15)
        .text_size(13);
    if has_remote {
        push_cb = push_cb.on_toggle(LogsActionMessage::TagPushToggled);
    }
    col = col.push(push_cb);
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::CreateButton),
        can_ok.then_some(LogsActionMessage::ConfirmCreateTag),
        lang,
    ));
    col.into()
}

/// 6. 単一タグ削除確認モーダル。
fn view_delete_tag_single_modal<'a>(
    confirm_message: &'a str,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(400);
    col = col.push(text(tr(lang, TextKey::DeleteTagTitle)).size(16));
    col = col.push(text(confirm_message).size(13));
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::DeleteButton),
        Some(LogsActionMessage::ConfirmDeleteTagSingle),
        lang,
    ));
    col.into()
}

/// 7. 複数タグ削除選択モーダル。
fn view_delete_tag_select_modal<'a>(
    tags: &'a [String],
    selected_idx: usize,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let mut col = Column::new().spacing(10).width(400);
    col = col.push(text(tr(lang, TextKey::SelectTagToDeleteTitle)).size(16));
    let mut list = Column::new().spacing(4);
    for (i, t) in tags.iter().enumerate() {
        list = list.push(
            radio(
                t.as_str(),
                i,
                Some(selected_idx),
                LogsActionMessage::DeleteTagSelected,
            )
            .size(14),
        );
    }
    col = col.push(scrollable(list).height(Length::Fixed(120.0)));
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::DeleteButton),
        Some(LogsActionMessage::ConfirmDeleteTagSelect),
        lang,
    ));
    col.into()
}

/// 8. Edit Message モーダル。
fn view_edit_message_modal<'a>(
    title: &'a str,
    message: &'a text_editor::Content,
    is_pushed: bool,
    other_author_warning: Option<&'a str>,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let can_ok = !message.text().trim().is_empty();
    // docs/ui.md 6.6節: 初期 520 x 300 px（card padding 16*2 を引いて幅 488）
    let mut col = Column::new().spacing(10).width(488);
    col = col.push(text(title).size(16));
    if is_pushed {
        col = col.push(modal_alert_badge(
            tr(lang, TextKey::RewriteHistoryWarning),
            ColorKey::BadgeWarningBg,
        ));
    }
    if let Some(warning) = other_author_warning {
        col = col.push(modal_alert_badge(warning, ColorKey::BadgeWarningBg));
    }
    col = col.push(
        text_editor(message)
            .placeholder(tr(lang, TextKey::CommitMessagePlaceholder))
            .on_action(LogsActionMessage::EditMessageAction)
            .size(13)
            .padding(6)
            .height(Length::Fixed(120.0)),
    );
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::SaveButton),
        can_ok.then_some(LogsActionMessage::ConfirmEditMessage),
        lang,
    ));
    col.into()
}

/// 9. Create Branch モーダル。
fn view_create_branch_modal<'a>(
    base_label: &'a str,
    base_tooltip: &'a str,
    branch_name: &'a str,
    switch_after_create: bool,
    lang: Lang,
) -> Element<'a, LogsActionMessage> {
    let can_ok = !branch_name.trim().is_empty();
    let resolved = current_resolved_theme();
    let secondary_color = color(resolved, ColorKey::TextSecondary);
    let base_info = info_tooltip(
        row![
            text(base_label).size(12).color(secondary_color),
            text(ICON_INFO)
                .font(ICON_FONT)
                .size(12)
                .color(secondary_color),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        base_tooltip,
    );
    let mut col = Column::new().spacing(10).width(440);
    col = col.push(text(tr(lang, TextKey::CreateNewBranchTitle)).size(16));
    col = col.push(base_info);
    col = col.push(
        text_input(tr(lang, TextKey::BranchNamePlaceholder), branch_name)
            .on_input(LogsActionMessage::CreateBranchNameChanged)
            .size(13)
            .padding(6),
    );
    col = col.push(
        checkbox(switch_after_create)
            .label(tr(lang, TextKey::SwitchAfterCreate))
            .on_toggle(LogsActionMessage::CreateBranchSwitchToggled)
            .size(15)
            .text_size(13),
    );
    col = col.push(modal_confirm_footer(
        tr(lang, TextKey::CreateButton),
        can_ok.then_some(LogsActionMessage::ConfirmCreateBranch),
        lang,
    ));
    col.into()
}
