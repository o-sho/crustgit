//! Logs 画面の右クリックコンテキストメニュー描画。

use iced::widget::{Column, Space, column, container, mouse_area, row, rule};
use iced::{Background, Border, Element, Length};

use crate::fonts::icons;
use crate::i18n::{
    TextKey, tr, tr_move_to_mainline_parent, tr_move_to_merged_parent,
    tr_move_to_merged_parent_idx, tr_move_to_parent,
};
use crate::settings::DiffMergeToolKind;
use crate::views::components::styles::icon_menu_button;

use super::data::{LogFileChange, RefBadge};
use super::{ContextMenuState, LogsViewApp, Message};

impl LogsViewApp {
    /// コミット行またはファイル行の右クリック時に表示するコンテキストメニューを構築します。
    ///
    /// 選択数・マージコミット有無・ロック状態（リベース中等）に応じて表示項目を動的に切り替えます。
    /// メニュー外をクリックすると `Message::CloseContextMenu` で閉じます。
    pub(super) fn view_context_menu(&self, menu: &ContextMenuState) -> Element<'_, Message> {
        let mut items = Column::new().spacing(2).width(280);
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
                                tr(self.lang, TextKey::MenuCherryPick),
                                Message::OpenActionCherryPick,
                            ));
                        }
                        items = items.push(icon_menu_button(
                            icons::GIT_BRANCH,
                            tr(self.lang, TextKey::MenuCreateNewBranch),
                            Message::OpenActionCreateBranch,
                        ));
                        if is_head_branch && self.action_ctrl.cached_all_ancestors() {
                            items = items.push(icon_menu_button(
                                icons::REVERT,
                                tr(self.lang, TextKey::MenuRevertCommit),
                                Message::OpenActionRevert,
                            ));
                        }
                        if is_head_branch && self.action_ctrl.cached_single_on_first_parent() {
                            items = items.push(icon_menu_button(
                                icons::BACKUP_RESTORE,
                                tr(self.lang, TextKey::MenuReset),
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
                                tr(self.lang, TextKey::MenuEditMessage),
                                Message::OpenActionEditMessage,
                            ));
                        }
                    }
                    if !busy {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::TAG,
                            tr(self.lang, TextKey::MenuCreateTag),
                            Message::OpenActionCreateTag,
                        ));
                        if c.refs.iter().any(|r| matches!(r, RefBadge::Tag(_))) {
                            items = items.push(icon_menu_button(
                                icons::TRASH,
                                tr(self.lang, TextKey::MenuDeleteTag),
                                Message::OpenActionDeleteTag,
                            ));
                        }
                    }

                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }

                    items = items.push(icon_menu_button(
                        icons::LOG,
                        tr(self.lang, TextKey::MenuShowSurroundingCommits),
                        Message::ShowSurrounding(c.full_hash.clone()),
                    ));
                    if c.is_merge() {
                        items = items.push(icon_menu_button(
                            icons::MERGE,
                            tr(self.lang, TextKey::MenuShowMergedCommits),
                            Message::ShowMergedCommits(c.full_hash.clone()),
                        ));
                    }
                    if c.parents.len() == 1 {
                        let p = &c.parents[0];
                        let short: String = p.chars().take(7).collect();
                        items = items.push(icon_menu_button(
                            icons::ARROW_LEFT,
                            tr_move_to_parent(self.lang, &short),
                            Message::MoveToParentCommit(p.clone()),
                        ));
                    } else {
                        for (idx, p) in c.parents.iter().enumerate() {
                            let short: String = p.chars().take(7).collect();
                            let label = if idx == 0 {
                                tr_move_to_mainline_parent(self.lang, &short)
                            } else if idx == 1 && c.parents.len() == 2 {
                                tr_move_to_merged_parent(self.lang, &short)
                            } else {
                                tr_move_to_merged_parent_idx(self.lang, idx, &short)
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
                        tr(self.lang, TextKey::MenuCopyHash),
                        Message::CopyHash(c.full_hash.clone()),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyDetails),
                        Message::CopyDetailsSelected,
                    ));
                } else if !selected.is_empty() {
                    let mut has_git_ops = false;
                    if can_cherry_pick {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::GIT_COMMIT,
                            tr(self.lang, TextKey::MenuCherryPick),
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
                            tr(self.lang, TextKey::MenuRevertCommit),
                            Message::OpenActionRevert,
                        ));
                    }
                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }
                    let hashes: Vec<&str> = selected.iter().map(|c| c.full_hash.as_str()).collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyHash),
                        Message::CopyHash(hashes.join("\n")),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        tr(self.lang, TextKey::MenuCopyDetails),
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
                            tr(self.lang, TextKey::MenuDiff),
                            Message::FileDoubleClicked(selected_files[0].0),
                        ));
                    }
                    if !locked && has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::BACKUP_RESTORE,
                            tr(self.lang, TextKey::RestoreButton),
                            Message::OpenActionRestoreFiles,
                        ));
                    }
                    if has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::EXPORT,
                            tr(self.lang, TextKey::MenuExport),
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
                            tr(self.lang, TextKey::MenuLog),
                            Message::OpenFileHistory(selected_files[0].1.path.clone()),
                        ));
                    }
                    if can_blame {
                        items = items.push(icon_menu_button(
                            icons::BLAME,
                            tr(self.lang, TextKey::MenuBlame),
                            Message::BlameSelectedFile(selected_files[0].1.path.clone()),
                        ));
                    }
                    if is_single {
                        items = items.push(icon_menu_button(
                            icons::FILE_DIRECTORY,
                            tr(self.lang, TextKey::MenuOpenInExplorer),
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
                        tr(self.lang, TextKey::MenuCopyRelativePath),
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
                        tr(self.lang, TextKey::MenuCopyFullPath),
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
                    pos.x.min((self.window_width - 288.0).max(0.0))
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
}
