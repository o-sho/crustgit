//! Changes 画面の Elm `update` 処理・Git 操作・外部ツール起動・競合解決ヘルパー。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use iced::widget::operation;
use iced::{Point, Task};

use crate::git::command::{build_chunked_git_commands, strip_unc_prefix};
use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::git::status::SpecialStatus;
use crate::i18n::{TextKey, tr, tr_ref_conflict};
use crate::settings::DiffMergeToolKind;
use crate::views::{filter_ascii_ref, load_last_cursor};

use super::data::{FileChange, is_file_binary, is_revision_binary, load_last_commit_message};
use super::{
    ActiveModal, ActiveTab, ChangesApp, ContextMenuState, ContextSection, DeleteConfirmState,
    DeleteKind, Message, ResolveMode, join_commit_message,
};

pub(super) use super::external::open_in_explorer;
#[cfg(test)]
pub(super) use super::external::{build_diff_request, build_external_merge_args};
#[cfg(test)]
pub(super) use super::resolve::{build_resolve_plan, parse_unmerged_stage_entry_z};
pub(super) use super::resolve::{
    file_has_conflict_markers, is_non_text_merge_conflict, short_submodule_commit,
};

impl ChangesApp {
    /// Elm `update` 関数。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => {
                if self.busy || self.active_modal.is_some() {
                    return Task::none();
                }
                self.context_menu = None;
                return self.trigger_refresh();
            }
            Message::EscapePressed => {
                if self.is_busy_for_close() {
                    return Task::none();
                }
                if self.active_modal.is_some() {
                    self.active_modal = None;
                } else if self.context_menu.is_some() {
                    self.context_menu = None;
                }
                return Task::none();
            }
            Message::SnapshotLoaded { request_id, result } => {
                // 古い世代のリクエスト結果は無視して最新状態のみ反映
                if request_id != self.request_id {
                    return Task::none();
                }
                self.loading = false;
                match *result {
                    Ok(snap) => {
                        // 特殊状態（Merge/Rebase 等）の初回読み込み時のみ、デフォルトコミットメッセージを自動入力
                        if snap.special_status.is_some() || snap.default_commit_message.is_some() {
                            if !self.preset_applied_for_special && self.is_commit_message_empty() {
                                if let Some(msg) = &snap.default_commit_message {
                                    self.set_commit_message_fields(msg);
                                }
                                self.preset_applied_for_special = true;
                            }
                        } else {
                            self.preset_applied_for_special = false;
                        }
                        if snap.special_status.is_some() {
                            self.amend = false;
                        }
                        let has_unmerged = !snap.unmerged.is_empty();
                        let auto_switched_to = if has_unmerged && !self.had_unmerged {
                            Some(ActiveTab::Unmerged)
                        } else if !has_unmerged && self.active_tab == ActiveTab::Unmerged {
                            Some(ActiveTab::StagedUnstaged)
                        } else {
                            None
                        };
                        self.had_unmerged = has_unmerged;
                        if self.ignored_loaded {
                            self.ignored_fetched = true;
                        }
                        self.snapshot = snap;
                        if let Some(tab) = auto_switched_to {
                            let restored_scroll = self.apply_tab_switch(tab);
                            self.rebuild_cached_rows();
                            let max_y = (self.total_cached_height()
                                + super::LIST_VERTICAL_PADDING * 2.0
                                - self.viewport_height.max(100.0))
                            .max(0.0);
                            let clamped_scroll = restored_scroll.clamp(0.0, max_y);
                            self.scroll_offset_y = clamped_scroll;
                            return operation::scroll_to(
                                self.current_scroll_id(),
                                operation::AbsoluteOffset {
                                    x: 0.0,
                                    y: clamped_scroll,
                                },
                            );
                        }
                        self.prune_selection_to_snapshot();
                        self.rebuild_cached_rows();
                        return self.clamp_scroll_offset();
                    }
                    Err(e) => {
                        if self.ignored_loaded && !self.ignored_fetched {
                            self.ignored_loaded = false;
                        }
                        self.active_modal = Some(ActiveModal::Error(e));
                    }
                }
            }
            Message::GitOpFinished {
                result,
                launch_push_after,
            } => {
                self.busy = false;
                match result {
                    Ok(()) => {
                        if let Some(msg) = self.pending_commit_message.take() {
                            let mut latest = crate::settings::AppSettings::load();
                            latest.record_commit_message(&msg);
                            let _ = latest.save();
                            self.settings = latest;
                            self.clear_commit_message_fields();
                            self.amend = false;
                            self.new_branch = false;
                            self.new_branch_name.clear();
                            self.preset_applied_for_special = false;
                        }
                        if launch_push_after {
                            let wd = self.working_dir.to_string_lossy().to_string();
                            self.spawn_sub_exe(&["push", &wd, "--exec"]);
                        } else {
                            let resolved_submods =
                                std::mem::take(&mut self.pending_resolved_submodules);
                            if !resolved_submods.is_empty() {
                                self.active_modal =
                                    Some(ActiveModal::SubmoduleConflictResolved(resolved_submods));
                            }
                        }
                        return self.trigger_refresh();
                    }
                    Err(e) => {
                        self.pending_commit_message = None;
                        self.pending_resolved_submodules.clear();
                        self.active_modal = Some(ActiveModal::Error(e));
                        return self.trigger_refresh();
                    }
                }
            }
            Message::FilterChanged(v) => {
                self.filter_text = v;
                self.scroll_offset_y = 0.0;
                self.selected_section = None;
                self.selected_paths.clear();
                self.last_selected_path = None;
                self.context_menu = None;
                self.rebuild_cached_rows();
                return operation::scroll_to(
                    self.current_scroll_id(),
                    operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::SwitchTab(tab) => {
                let restored_scroll = self.apply_tab_switch(tab);
                let fetch_ignored = tab == ActiveTab::Ignored && !self.ignored_loaded;
                if fetch_ignored {
                    self.ignored_loaded = true;
                }
                self.rebuild_cached_rows();
                let max_y = (self.total_cached_height() + super::LIST_VERTICAL_PADDING * 2.0
                    - self.viewport_height.max(100.0))
                .max(0.0);
                let clamped_scroll = restored_scroll.clamp(0.0, max_y);
                self.scroll_offset_y = clamped_scroll;
                let scroll_task = operation::scroll_to(
                    self.current_scroll_id(),
                    operation::AbsoluteOffset {
                        x: 0.0,
                        y: clamped_scroll,
                    },
                );
                if fetch_ignored {
                    return Task::batch([self.trigger_refresh(), scroll_task]);
                }
                return scroll_task;
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.viewport_height
                };
                if (self.scroll_offset_y - new_offset).abs() < 1.0
                    && (self.viewport_height - effective_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.scroll_offset_y = new_offset;
                self.viewport_height = effective_height;
            }
            Message::ToggleSection(sec) => {
                match sec {
                    ContextSection::Staged => self.collapsed_staged = !self.collapsed_staged,
                    ContextSection::Unstaged => self.collapsed_unstaged = !self.collapsed_unstaged,
                    ContextSection::Unmerged | ContextSection::Ignored => {}
                }
                self.rebuild_cached_rows();
                return self.clamp_scroll_offset();
            }
            Message::RowClicked { section, index } => {
                let Some(fc) = (match section {
                    ContextSection::Unmerged => self.snapshot.unmerged.get(index),
                    ContextSection::Staged => self.snapshot.staged.get(index),
                    ContextSection::Unstaged => self.snapshot.unstaged.get(index),
                    ContextSection::Ignored => self.snapshot.ignored.get(index),
                }) else {
                    return Task::none();
                };
                let path = fc.path.clone();
                self.context_menu = None;
                // 350ms 以内の同一行クリックかつ修飾キーなしならダブルクリックとして扱う
                let now = std::time::Instant::now();
                let is_double = self.last_click.as_ref().is_some_and(|(s, p, t)| {
                    *s == section && p == &path && now.duration_since(*t).as_millis() < 350
                });

                if is_double && !self.modifiers.control() && !self.modifiers.shift() {
                    self.last_click = None;
                    return self.update(Message::RowDoubleClicked { section, path });
                }
                self.last_click = Some((section, path.clone(), now));

                let ordered = self.visible_paths_for_section(section);
                if self.selected_section != Some(section) {
                    self.selected_paths.clear();
                    self.selected_section = Some(section);
                }
                let mut keep_anchor = false;
                if self.modifiers.shift() {
                    if let Some((anchor_sec, anchor_path)) = &self.last_selected_path {
                        if *anchor_sec == section {
                            if let (Some(a), Some(b)) = (
                                ordered.iter().position(|p| p == anchor_path),
                                ordered.iter().position(|p| p == &path),
                            ) {
                                keep_anchor = true;
                                if !self.modifiers.control() {
                                    self.selected_paths.clear();
                                }
                                let (s, e) = if a <= b { (a, b) } else { (b, a) };
                                for p in &ordered[s..=e] {
                                    self.selected_paths.insert(p.clone());
                                }
                            } else {
                                if !self.modifiers.control() {
                                    self.selected_paths.clear();
                                }
                                self.selected_paths.insert(path.clone());
                            }
                        } else {
                            self.selected_paths.clear();
                            self.selected_paths.insert(path.clone());
                        }
                    } else {
                        self.selected_paths.clear();
                        self.selected_paths.insert(path.clone());
                    }
                } else if self.modifiers.control() {
                    if !self.selected_paths.remove(&path) {
                        self.selected_paths.insert(path.clone());
                    }
                    if self.selected_paths.is_empty() {
                        self.selected_section = None;
                    }
                } else {
                    self.selected_paths.clear();
                    self.selected_paths.insert(path.clone());
                }
                if !keep_anchor {
                    self.last_selected_path = Some((section, path));
                }
            }
            Message::RowDoubleClicked { section, path } => match section {
                ContextSection::Unmerged => {
                    if let Some(fc) = self.find_file(section, &path)
                        && !is_non_text_merge_conflict(fc)
                    {
                        return self.update(Message::MenuMerge(path));
                    }
                }
                ContextSection::Staged | ContextSection::Unstaged => {
                    if let Some(fc) = self.find_file(section, &path) {
                        let is_dir = section == ContextSection::Unstaged
                            && !fc.is_submodule
                            && (fc.path.ends_with('/') || self.working_dir.join(&fc.path).is_dir());
                        if !is_dir {
                            return self.update(Message::MenuDiff { section, path });
                        }
                    }
                }
                ContextSection::Ignored => {}
            },
            Message::RowRightClicked { section, index } => {
                let Some(fc) = (match section {
                    ContextSection::Unmerged => self.snapshot.unmerged.get(index),
                    ContextSection::Staged => self.snapshot.staged.get(index),
                    ContextSection::Unstaged => self.snapshot.unstaged.get(index),
                    ContextSection::Ignored => self.snapshot.ignored.get(index),
                }) else {
                    return Task::none();
                };
                let path = fc.path.clone();
                if self.selected_section != Some(section) || !self.selected_paths.contains(&path) {
                    self.selected_section = Some(section);
                    self.selected_paths.clear();
                    self.selected_paths.insert(path.clone());
                    self.last_selected_path = Some((section, path.clone()));
                }
                let visible = self.visible_paths_for_section(section);
                let mut paths: Vec<String> = visible
                    .into_iter()
                    .filter(|p| self.selected_paths.contains(p.as_str()))
                    .collect();
                if paths.is_empty() {
                    paths.push(path);
                }
                let single_path = if paths.len() == 1 {
                    Some(paths[0].as_str())
                } else {
                    None
                };
                let can_diff = single_path
                    .filter(|_| {
                        section != ContextSection::Unmerged && section != ContextSection::Ignored
                    })
                    .and_then(|p| self.find_file(section, p))
                    .is_some_and(|fc| {
                        let is_dir = section == ContextSection::Unstaged
                            && !fc.is_submodule
                            && (fc.path.ends_with('/') || self.working_dir.join(&fc.path).is_dir());
                        let is_bin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn
                            && !fc.is_submodule
                            && is_section_file_binary(
                                &self.working_dir,
                                fc,
                                section == ContextSection::Staged,
                                self.snapshot.branch.is_unborn,
                            );
                        !is_dir && !is_bin
                    });
                let can_merge = single_path
                    .filter(|_| section == ContextSection::Unmerged)
                    .and_then(|p| self.find_file(section, p))
                    .is_some_and(|fc| {
                        let full_path = self.working_dir.join(&fc.path);
                        let exists_file =
                            fs::symlink_metadata(&full_path).is_ok_and(|m| !m.is_dir());
                        let is_bin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn
                            && is_file_binary(&full_path);
                        !is_non_text_merge_conflict(fc) && exists_file && !is_bin
                    });
                self.context_menu = Some(ContextMenuState {
                    position: load_last_cursor().unwrap_or(Point::ORIGIN),
                    section,
                    paths,
                    can_diff,
                    can_merge,
                });
            }
            Message::ClearSelection => {
                self.selected_section = None;
                self.selected_paths.clear();
                self.last_selected_path = None;
                self.context_menu = None;
            }
            Message::CursorMoved(pos) => {
                if !self.dragging_editor_splitter {
                    return Task::none();
                }
                let delta = self.drag_start_y - pos.y;
                let max_h = (self.window_size.height - 180.0).max(200.0);
                self.footer_height = (self.drag_start_height + delta).clamp(128.0, max_h);
            }
            Message::EditorSplitterPressed => {
                self.dragging_editor_splitter = true;
                self.drag_start_y = load_last_cursor().map_or(0.0, |p| p.y);
                self.drag_start_height = self.footer_height;
            }
            Message::MouseReleased => {
                self.dragging_editor_splitter = false;
            }
            Message::ModifiersChanged(m) => self.modifiers = m,
            Message::CommitTitleChanged(title) => {
                self.commit_title = title.replace("\r\n", " ").replace(['\r', '\n'], " ");
            }
            Message::CommitBodyAction(action) => {
                self.commit_body.perform(action);
            }
            Message::ToggleAmend(v) => {
                if self.snapshot.special_status.is_some() {
                    return Task::none();
                }
                self.amend = v;
                if v && let Some(msg) = load_last_commit_message(&self.working_dir) {
                    if self.is_commit_message_empty() {
                        self.set_commit_message_fields(&msg);
                    } else {
                        self.active_modal = Some(ActiveModal::AmendOverwriteConfirm(msg));
                    }
                }
            }
            Message::ConfirmAmendOverwrite => {
                if let Some(ActiveModal::AmendOverwriteConfirm(msg)) = self.active_modal.take() {
                    self.set_commit_message_fields(&msg);
                }
            }
            Message::CancelAmendOverwrite => {
                self.active_modal = None;
            }
            Message::ToggleNewBranch(v) => self.new_branch = v,
            Message::NewBranchNameChanged(v) => self.new_branch_name = filter_ascii_ref(&v),
            Message::Commit { push_after } => {
                if self.busy {
                    return Task::none();
                }
                if self.snapshot.special_status == Some(SpecialStatus::Rebasing) {
                    return Task::none();
                }
                let amend = self.amend && self.snapshot.special_status.is_none();
                // 入力・競合・ステージ状態の事前バリデーション
                if self.commit_title.trim().is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::CommitMessageEmptyError).to_string(),
                    ));
                    return Task::none();
                }
                let msg = join_commit_message(&self.commit_title, &self.commit_body.text());
                if !self.snapshot.unmerged.is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::UnresolvedConflictsCommitError).to_string(),
                    ));
                    return Task::none();
                }
                let is_merging = self.snapshot.special_status == Some(SpecialStatus::Merging);
                if self.snapshot.staged.is_empty() && !amend && !is_merging {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::NoStagedFilesCommitError).to_string(),
                    ));
                    return Task::none();
                }
                let mut cmds: Vec<Vec<String>> = Vec::new();
                if self.new_branch && !amend && self.snapshot.special_status.is_none() {
                    let b = self.new_branch_name.trim().to_string();
                    if b.is_empty() {
                        self.active_modal = Some(ActiveModal::Error(
                            tr(self.lang(), TextKey::BranchNameEmptyError).to_string(),
                        ));
                        return Task::none();
                    }
                    if crate::git::validate::validate_git_ref_name(&b).is_err() {
                        self.active_modal = Some(ActiveModal::Error(
                            tr(self.lang(), TextKey::InvalidRefName).to_string(),
                        ));
                        return Task::none();
                    }
                    if let Err(conflict) = GitRepo::new(&self.working_dir).check_ref_name_conflict(
                        &b,
                        RefTargetKind::Branch,
                        None,
                    ) {
                        self.active_modal =
                            Some(ActiveModal::Error(tr_ref_conflict(self.lang(), &conflict)));
                        return Task::none();
                    }
                    cmds.push(vec!["switch".into(), "-c".into(), b]);
                }
                let mut commit_cmd = vec!["commit".into(), "-m".into(), msg.clone()];
                if amend {
                    commit_cmd.push("--amend".into());
                }
                cmds.push(commit_cmd);

                self.pending_commit_message = Some(msg);
                return self.spawn_git_commands(cmds, push_after);
            }
            Message::RequestRemoveIndexLock => {
                if self.busy {
                    return Task::none();
                }
                let lock_path = self
                    .snapshot
                    .index_lock_path
                    .clone()
                    .filter(|p| p.exists())
                    .or_else(|| GitRepo::new(&self.working_dir).index_lock_path());
                if let Some(lock_path) = lock_path {
                    self.active_modal = Some(ActiveModal::RemoveIndexLockConfirm(lock_path));
                }
            }
            Message::RemoveIndexLock => {
                self.active_modal = None;
                if let Some(lock) = GitRepo::new(&self.working_dir).index_lock_path()
                    && let Err(e) = fs::remove_file(&lock)
                {
                    self.active_modal = Some(ActiveModal::Error(
                        crate::i18n::tr_failed_remove_index_lock(self.lang(), &e.to_string()),
                    ));
                    return Task::none();
                }
                return self.trigger_refresh();
            }
            Message::RequestAbortSpecialState => {
                if self.busy {
                    return Task::none();
                }
                if let Some(st) = self.snapshot.special_status {
                    self.active_modal = Some(ActiveModal::AbortConfirm(st));
                }
            }
            Message::AbortSpecialState => {
                self.active_modal = None;
                let Some(st) = self.snapshot.special_status else {
                    return Task::none();
                };
                let cmd = st.abort_args().iter().map(|s| s.to_string()).collect();
                return self.spawn_git_commands(vec![cmd], false);
            }
            Message::ContinueSpecialState => {
                if self.busy {
                    return Task::none();
                }
                let Some(st) = self.snapshot.special_status else {
                    return Task::none();
                };
                if !self.snapshot.unmerged.is_empty() {
                    return Task::none();
                }
                if st != SpecialStatus::Rebasing && self.commit_title.trim().is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::CommitMessageEmptyError).to_string(),
                    ));
                    return Task::none();
                }
                let msg = join_commit_message(&self.commit_title, &self.commit_body.text());
                if !msg.is_empty() {
                    self.pending_commit_message = Some(msg.clone());
                }
                match st {
                    SpecialStatus::Rebasing => {
                        self.busy = true;
                        let dir = self.working_dir.clone();
                        return Task::perform(
                            async move { continue_rebase_with_message(&dir, &msg) },
                            |result| Message::GitOpFinished {
                                result,
                                launch_push_after: false,
                            },
                        );
                    }
                    SpecialStatus::Merging
                    | SpecialStatus::CherryPicking
                    | SpecialStatus::Reverting => {
                        let mut args = vec!["commit".to_string()];
                        if !msg.is_empty() {
                            args.push("-m".to_string());
                            args.push(msg);
                        }
                        return self.spawn_git_commands(vec![args], false);
                    }
                }
            }
            Message::OpenStashTodo => {
                self.active_modal = Some(ActiveModal::CreateStash(
                    crate::views::components::create_stash::CreateStashState::new(
                        self.working_dir.clone(),
                    ),
                ));
            }
            Message::OpenStashManagerTodo => {
                let dir = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let args: [std::ffi::OsString; 2] =
                            ["stash-manager".into(), dir.as_os_str().to_os_string()];
                        let _ = crate::process::spawn_self_and_wait(&args, Some(&dir));
                    },
                    |_| Message::Refresh,
                );
            }
            Message::CreateStash(msg) => {
                if let Some(ActiveModal::CreateStash(state)) = &mut self.active_modal {
                    let (task, outcome) = state.update(msg);
                    match outcome {
                        crate::views::components::create_stash::CreateStashOutcome::Open => {
                            return task.map(Message::CreateStash);
                        }
                        crate::views::components::create_stash::CreateStashOutcome::Closed => {
                            self.active_modal = None;
                        }
                        crate::views::components::create_stash::CreateStashOutcome::Created => {
                            self.active_modal = None;
                            return self.update(Message::Refresh);
                        }
                        crate::views::components::create_stash::CreateStashOutcome::NoChanges => {
                            self.active_modal = Some(ActiveModal::Error(
                                crate::i18n::tr(
                                    self.lang(),
                                    crate::i18n::TextKey::StashNoChangesToSave,
                                )
                                .to_string(),
                            ));
                        }
                        crate::views::components::create_stash::CreateStashOutcome::Failed(e) => {
                            self.active_modal = Some(ActiveModal::Error(e));
                        }
                    }
                }
            }
            Message::OpenCommitHistory => self.active_modal = Some(ActiveModal::CommitHistory),
            Message::SelectCommitHistory(msg) => {
                self.set_commit_message_fields(&msg);
                self.active_modal = None;
            }
            Message::CloseContextMenu => self.context_menu = None,
            Message::CopyError(err) => return iced::clipboard::write(err),
            Message::CloseModal => self.active_modal = None,
            Message::MenuDiff { section, path } => {
                self.context_menu = None;
                if let Some(fc) = self.find_file(section, &path).cloned() {
                    self.launch_diff(&fc, section == ContextSection::Staged);
                }
            }
            Message::MenuLog(path) => {
                self.context_menu = None;
                let wd = self.working_dir.to_string_lossy().to_string();
                let full = self.working_dir.join(&path);
                let full_str = full.to_string_lossy().to_string();
                self.spawn_sub_exe(&["logs", &wd, &full_str]);
            }
            Message::OpenLog => {
                self.context_menu = None;
                let wd = self.working_dir.to_string_lossy().to_string();
                self.spawn_sub_exe(&["logs", &wd]);
            }
            Message::MenuOpenInExplorer(path) => {
                self.context_menu = None;
                let trimmed = path.trim_end_matches(&['/', '\\'][..]);
                let full_path = self.working_dir.join(trimmed);
                if full_path.exists() {
                    open_in_explorer(&full_path, full_path.is_file());
                } else if let Some(parent) = full_path.parent().filter(|p| p.exists()) {
                    open_in_explorer(parent, false);
                } else {
                    self.active_modal = Some(ActiveModal::Error(crate::i18n::tr_path_not_found(
                        self.lang(),
                        trimmed,
                    )));
                }
            }
            Message::MenuCopyRelativePath(paths) => {
                self.context_menu = None;
                let text = format_relative_paths_for_clipboard(&paths);
                return iced::clipboard::write(text);
            }
            Message::MenuCopyFullPath(paths) => {
                self.context_menu = None;
                let text = format_full_paths_for_clipboard(&self.working_dir, &paths);
                return iced::clipboard::write(text);
            }
            Message::MenuStage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let stageable: Vec<String> = paths
                    .into_iter()
                    .filter(|p| {
                        self.find_file(ContextSection::Unstaged, p)
                            .is_none_or(|fc| !is_dirty_only_submodule(fc))
                    })
                    .collect();
                if stageable.is_empty() {
                    return Task::none();
                }
                let cmds = build_chunked_git_commands(&["add", "--"], &stageable);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuStageAll => {
                let paths: Vec<String> = self
                    .snapshot
                    .unstaged
                    .iter()
                    .filter(|f| !is_dirty_only_submodule(f))
                    .map(|f| f.path.clone())
                    .collect();
                if paths.is_empty() {
                    return Task::none();
                }
                return self.update(Message::MenuStage(paths));
            }
            Message::MenuForceStage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let cmds = build_chunked_git_commands(&["add", "-f", "--"], &paths);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuUnstage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let expanded =
                    expand_unstage_paths(&paths, |p| self.find_file(ContextSection::Staged, p));
                let cmds = build_unstage_cmds(self.snapshot.branch.is_unborn, &expanded);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuUnstageAll => {
                let paths: Vec<String> = self
                    .snapshot
                    .staged
                    .iter()
                    .map(|f| f.path.clone())
                    .collect();
                if paths.is_empty() {
                    return Task::none();
                }
                return self.update(Message::MenuUnstage(paths));
            }
            Message::MenuRevert { section, paths } => {
                self.context_menu = None;
                if self.busy || section != ContextSection::Unstaged {
                    return Task::none();
                }
                let revertable_paths: Vec<String> = paths
                    .into_iter()
                    .filter(|p| {
                        self.find_file(section, p)
                            .is_some_and(is_unstaged_revertable)
                    })
                    .collect();
                if revertable_paths.is_empty() {
                    return Task::none();
                }
                let dirty_submodules: Vec<String> = revertable_paths
                    .iter()
                    .filter(|p| {
                        self.find_file(section, p).is_some_and(|f| {
                            f.is_submodule
                                && f.submodule_summary.as_ref().is_some_and(|s| {
                                    s.has_modified_content || s.has_untracked_content
                                })
                        })
                    })
                    .cloned()
                    .collect();
                if !dirty_submodules.is_empty() {
                    self.active_modal = Some(ActiveModal::RevertSubmoduleConfirm {
                        section,
                        paths: revertable_paths,
                        dirty_submodules,
                    });
                } else {
                    self.active_modal = Some(ActiveModal::RevertConfirm {
                        section,
                        paths: revertable_paths,
                    });
                }
            }
            Message::ConfirmRevert => {
                if self.busy {
                    return Task::none();
                }
                let (section, paths) = match self.active_modal.take() {
                    Some(ActiveModal::RevertConfirm { section, paths }) => (section, paths),
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let (normal_paths, submod_paths) = self.partition_revert_paths(section, &paths);
                let mut cmds = Vec::new();
                if !normal_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["checkout", "--"],
                        &normal_paths,
                    ));
                }
                if !submod_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["submodule", "update", "--force", "--"],
                        &submod_paths,
                    ));
                }
                if cmds.is_empty() {
                    return Task::none();
                }
                return self.spawn_git_commands(cmds, false);
            }
            Message::ConfirmRevertSubmodule { discard_inside } => {
                if self.busy {
                    return Task::none();
                }
                let (section, paths, dirty_submodules) = match self.active_modal.take() {
                    Some(ActiveModal::RevertSubmoduleConfirm {
                        section,
                        paths,
                        dirty_submodules,
                    }) => (section, paths, dirty_submodules),
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let (normal_paths, submod_paths) = self.partition_revert_paths(section, &paths);
                let mut cmds = Vec::new();
                if !normal_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["checkout", "--"],
                        &normal_paths,
                    ));
                }
                if discard_inside {
                    for submod in dirty_submodules {
                        cmds.push(vec![
                            "-C".into(),
                            submod.clone(),
                            "reset".into(),
                            "--hard".into(),
                            "HEAD".into(),
                        ]);
                        cmds.push(vec!["-C".into(), submod, "clean".into(), "-fd".into()]);
                    }
                }
                if !submod_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["submodule", "update", "--force", "--"],
                        &submod_paths,
                    ));
                }
                if cmds.is_empty() {
                    return Task::none();
                }
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuDeleteConfirm { section, paths } => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let paths: Vec<String> =
                    if matches!(section, ContextSection::Staged | ContextSection::Unstaged) {
                        paths
                            .into_iter()
                            .filter(|p| {
                                !self
                                    .find_file(section, p)
                                    .is_some_and(|f| f.status_code.trim() == "D")
                            })
                            .collect()
                    } else {
                        paths
                    };
                if paths.is_empty() {
                    return Task::none();
                }
                // 選択パスを追跡済み・未追跡に分類して削除確認種別を決定
                let mut tracked = Vec::new();
                let mut untracked = Vec::new();
                for p in &paths {
                    let is_untracked = section == ContextSection::Ignored
                        || self
                            .find_file(section, p)
                            .is_some_and(|f| f.status_code == "??");
                    if is_untracked {
                        untracked.push(p.clone());
                    } else {
                        tracked.push(p.clone());
                    }
                }
                let kind = if tracked.is_empty() {
                    DeleteKind::Untracked
                } else if untracked.is_empty() {
                    DeleteKind::TrackedForce
                } else {
                    DeleteKind::Mixed { tracked, untracked }
                };
                self.active_modal = Some(ActiveModal::DeleteConfirm(DeleteConfirmState {
                    paths,
                    kind,
                }));
            }
            Message::ConfirmDelete => {
                if self.busy {
                    return Task::none();
                }
                let state = match self.active_modal.take() {
                    Some(ActiveModal::DeleteConfirm(s)) => s,
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let dir = self.working_dir.clone();
                self.busy = true;
                return Task::perform(
                    async move {
                        match state.kind {
                            DeleteKind::Untracked => delete_untracked_files(&dir, &state.paths),
                            DeleteKind::TrackedForce => {
                                let cmds =
                                    build_chunked_git_commands(&["rm", "-f", "--"], &state.paths);
                                GitRepo::new(&dir).run_sequence(&cmds)
                            }
                            DeleteKind::Mixed { tracked, untracked } => {
                                let cmds =
                                    build_chunked_git_commands(&["rm", "-f", "--"], &tracked);
                                GitRepo::new(&dir).run_sequence(&cmds)?;
                                delete_untracked_files(&dir, &untracked)
                            }
                        }
                    },
                    |result| Message::GitOpFinished {
                        result,
                        launch_push_after: false,
                    },
                );
            }
            Message::MenuMerge(path) => {
                self.context_menu = None;
                return self.launch_merge(&path);
            }
            Message::ExternalMergeFinished(result) => {
                if let Err(e) = result {
                    self.active_modal = Some(ActiveModal::Error(e));
                }
            }
            Message::MenuResolve { mode, paths } => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                if mode == ResolveMode::Current {
                    let marked_paths: Vec<String> = paths
                        .iter()
                        .filter(|p| {
                            let is_sub = self
                                .find_file(ContextSection::Unmerged, p)
                                .is_some_and(|f| f.is_submodule);
                            if is_sub {
                                return false;
                            }
                            let full_path = self.working_dir.join(p);
                            fs::symlink_metadata(&full_path).is_ok_and(|m| m.is_file())
                                && file_has_conflict_markers(&full_path)
                        })
                        .cloned()
                        .collect();
                    if !marked_paths.is_empty() {
                        self.active_modal = Some(ActiveModal::ResolveCurrentMarkersConfirm {
                            paths,
                            marked_paths,
                        });
                        return Task::none();
                    }
                }
                return self.execute_resolve(mode, &paths);
            }
            Message::ConfirmResolveCurrent => {
                if self.busy {
                    return Task::none();
                }
                let paths = match self.active_modal.take() {
                    Some(ActiveModal::ResolveCurrentMarkersConfirm { paths, .. }) => paths,
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                return self.execute_resolve(ResolveMode::Current, &paths);
            }
            Message::RunSubmoduleUpdateForResolved(paths) => {
                self.active_modal = None;
                if paths.is_empty() {
                    return Task::none();
                }
                let wd = self.working_dir.to_string_lossy().into_owned();
                let mut args = vec!["submodule-update".to_string(), wd, "--exec".to_string()];
                for p in paths {
                    args.push("--path".to_string());
                    args.push(p);
                }
                let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.spawn_sub_exe(&arg_refs);
            }
            Message::WindowResized(size) => {
                self.window_size = size;
                let max_h = (size.height - 180.0).max(128.0);
                self.footer_height = self.footer_height.clamp(128.0, max_h);
                return self.clamp_scroll_offset();
            }
            Message::WindowFocused => {
                if !self.loading
                    && !self.is_busy_for_close()
                    && !self
                        .last_refresh_at
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800))
                {
                    return self.trigger_refresh();
                }
            }
            Message::WindowCloseRequested(id) => {
                if !self.is_busy_for_close() {
                    return iced::window::close(id);
                }
            }
        }
        Task::none()
    }
}

impl ChangesApp {
    /// タブ切替時に現タブのスクロール位置を退避し、選択状態・コンテキストメニューをクリアして
    /// 切替先タブの保存済みスクロール位置を返します。
    fn apply_tab_switch(&mut self, tab: ActiveTab) -> f32 {
        match self.active_tab {
            ActiveTab::Unmerged => self.unmerged_scroll_offset = self.scroll_offset_y,
            ActiveTab::StagedUnstaged => self.changes_scroll_offset = self.scroll_offset_y,
            ActiveTab::Ignored => self.ignored_scroll_offset = self.scroll_offset_y,
        }
        self.active_tab = tab;
        self.selected_section = None;
        self.selected_paths.clear();
        self.last_selected_path = None;
        self.context_menu = None;
        match tab {
            ActiveTab::Unmerged => self.unmerged_scroll_offset,
            ActiveTab::StagedUnstaged => self.changes_scroll_offset,
            ActiveTab::Ignored => self.ignored_scroll_offset,
        }
    }

    /// ウィンドウクローズを抑止すべき実行中状態かどうかを返します。
    pub(super) fn is_busy_for_close(&self) -> bool {
        self.busy
            || matches!(
                &self.active_modal,
                Some(ActiveModal::CreateStash(s)) if s.is_loading()
            )
    }
}

/// セクションに応じたバイナリ判定（Staged は Index/HEAD、Unstaged は作業ツリー実体）を行います。
pub(super) fn is_section_file_binary(
    working_dir: &Path,
    fc: &FileChange,
    is_staged: bool,
    is_unborn: bool,
) -> bool {
    if is_staged {
        if fc.status_code.trim() == "D" {
            if is_unborn {
                return false;
            }
            let target = fc.orig_path.as_deref().unwrap_or(&fc.path);
            return is_revision_binary(working_dir, "HEAD", target);
        }
        return is_revision_binary(working_dir, ":0", &fc.path);
    }
    is_file_binary(&working_dir.join(&fc.path))
}

/// Submodule が「コミットポインタ変更なしの内部 dirty のみ」であるかを判定します。
pub(super) fn is_dirty_only_submodule(fc: &FileChange) -> bool {
    if !fc.is_submodule || fc.is_untracked {
        return false;
    }
    fc.submodule_summary
        .as_ref()
        .is_some_and(|s| s.old_commit == s.new_commit)
}

/// Unstaged セクションで Revert 可能かどうかを判定します。
pub(super) fn is_unstaged_revertable(fc: &FileChange) -> bool {
    !fc.is_untracked && !matches!(fc.status_code.trim(), "??" | "A" | "R" | "C")
}

/// Staged ファイルの Unstage 対象パス列を展開します（リネーム `R` の移動元も含め、重複を排除します）。
pub(super) fn expand_unstage_paths<'a, F>(paths: &[String], find_staged: F) -> Vec<String>
where
    F: Fn(&str) -> Option<&'a FileChange>,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        if seen.insert(p.clone()) {
            out.push(p.clone());
        }
        if let Some(fc) = find_staged(p)
            && fc.status_code.trim() == "R"
            && let Some(orig) = fc.orig_path.as_ref()
            && seen.insert(orig.clone())
        {
            out.push(orig.clone());
        }
    }
    out
}

/// Unstage コマンド列を構築します（Unborn HEAD 時は `git rm --cached -f -r --` を使用）。
pub(super) fn build_unstage_cmds(is_unborn: bool, paths: &[String]) -> Vec<Vec<String>> {
    if is_unborn {
        build_chunked_git_commands(&["rm", "--cached", "-f", "-r", "--"], paths)
    } else {
        build_chunked_git_commands(&["reset", "HEAD", "--"], paths)
    }
}

/// Rebase 継続時に編集済みコミットメッセージを書き戻し、`-c commit.cleanup=whitespace` 付きで `rebase --continue` を実行します。
fn continue_rebase_with_message(working_dir: &Path, message: &str) -> Result<(), String> {
    if !message.is_empty()
        && let Some(git_dir) = GitRepo::new(working_dir).git_dir()
    {
        let msg_path = git_dir.join("rebase-merge").join("message");
        let apply_msg_path = git_dir.join("rebase-apply").join("final-commit");
        let target_msg_path = if msg_path.exists() {
            Some(msg_path)
        } else if apply_msg_path.exists() {
            Some(apply_msg_path)
        } else {
            None
        };
        if let Some(p) = target_msg_path {
            fs::write(&p, format!("{message}\n"))
                .map_err(|e| format!("Failed to update rebase message: {e}"))?;
        }
    }
    GitRepo::new(working_dir).run_sequence(&[vec![
        "-c".to_string(),
        "commit.cleanup=whitespace".to_string(),
        "rebase".to_string(),
        "--continue".to_string(),
    ]])
}

/// 未追跡ファイル・ディレクトリをディスクから削除します。
pub(super) fn delete_untracked_files(working_dir: &Path, paths: &[String]) -> Result<(), String> {
    for rel in paths {
        let trimmed = rel.trim_end_matches(['/', '\\']);
        let safe_rel = crate::temp_files::validate_safe_rel_path(trimmed)?;
        let target = working_dir.join(safe_rel);
        let meta = match fs::symlink_metadata(&target) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", target.display())),
        };
        if meta.file_type().is_symlink() {
            // シンボリックリンク／Windows ジャンクションはリンク先を辿らずリンクエントリのみ削除する。
            // Windows のディレクトリリンク／ジャンクションは remove_dir が必要なためフォールバックする。
            if let Err(file_err) = fs::remove_file(&target) {
                fs::remove_dir(&target).map_err(|_| format!("{}: {file_err}", target.display()))?;
            }
        } else if meta.is_dir() {
            fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        } else {
            fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

/// クリップボードコピー用に相対パス一覧を改行区切りで整形します。
pub(super) fn format_relative_paths_for_clipboard(paths: &[String]) -> String {
    paths.join("\n")
}

/// クリップボードコピー用に完全パス一覧を改行区切りで整形します（削除済みファイルにも対応するため実在確認・`canonicalize` は行いません）。
pub(super) fn format_full_paths_for_clipboard(working_dir: &Path, paths: &[String]) -> String {
    paths
        .iter()
        .map(|rel| format_full_path(working_dir, rel))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 作業ディレクトリと相対パスを結合し、OS に合わせた区切り文字の完全パス文字列を返します。
pub(super) fn format_full_path(working_dir: &Path, rel: &str) -> String {
    let base_clean = strip_unc_prefix(working_dir);
    let rel_clean = rel.trim_end_matches(&['/', '\\'][..]);
    let joined = if rel_clean.is_empty() {
        base_clean
    } else {
        base_clean.join(rel_clean)
    };
    let s = joined.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        s.replace('/', "\\")
    }
    #[cfg(not(target_os = "windows"))]
    {
        s.replace('\\', "/")
    }
}
