//! Branch / Tag 画面の Elm `update` 処理。

use std::thread;

use iced::futures::channel::oneshot;
use iced::{Point, Task};

use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::git::validate::validate_git_ref_name;
use crate::i18n::{TextKey, tr, tr_ref_conflict};
use crate::views::filter_ascii_ref;

use super::data::{fetch_commit_info, fetch_commit_tooltip, is_not_fully_merged_error};
use super::{
    ActiveTab, BranchTagView, ContextMenuState, CreateBranchDialogState, DeleteConfirmKind,
    Message, RenameDialogState,
};

impl BranchTagView {
    /// UI イベント・非同期タスク完了結果を受け取り、状態更新と次の非同期タスク発行を行います。
    pub(super) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // --- データ取得・更新系 ---
            Message::Refresh => {
                let has_modal = self.error_dialog.is_some()
                    || self.rename_dialog.is_some()
                    || self.create_dialog.is_some()
                    || self.delete_dialog.is_some();
                if self.loading || has_modal {
                    return Task::none();
                }
                self.context_menu = None;
                return self.trigger_refresh();
            }
            Message::EscapePressed => {
                if self.loading {
                    return Task::none();
                }
                if self.error_dialog.is_some() {
                    self.error_dialog = None;
                } else if self.rename_dialog.is_some() {
                    self.rename_dialog = None;
                } else if self.create_dialog.is_some() {
                    self.create_dialog = None;
                } else if self.delete_dialog.is_some() {
                    self.delete_dialog = None;
                } else if self.context_menu.is_some() {
                    self.context_menu = None;
                }
                return Task::none();
            }
            Message::SnapshotLoaded { request_id, result } => {
                if request_id == self.request_id {
                    self.loading = false;
                    match result {
                        Ok(snap) => {
                            let has_tags = !snap.tags.is_empty();
                            let default_remote = snap.default_remote.clone();
                            self.snapshot = snap;
                            self.rebuild_filtered_indices();
                            let scroll_task = self.clamp_current_scroll_offset();
                            if has_tags && let Some(remote) = default_remote {
                                let remote_tags_task = self.trigger_remote_tags(request_id, remote);
                                return Task::batch([scroll_task, remote_tags_task]);
                            }
                            return scroll_task;
                        }
                        Err(e) => {
                            self.error_dialog = Some(e);
                        }
                    }
                }
            }
            Message::RemoteTagsLoaded {
                request_id,
                remote_tags,
            } => {
                if request_id == self.request_id {
                    for tag in &mut self.snapshot.tags {
                        tag.is_unpushed_tag = !remote_tags.contains(&tag.name);
                    }
                }
            }
            Message::ActionFinished(res) => {
                self.loading = false;
                if let Err(e) = res {
                    self.error_dialog = Some(e);
                }
                return self.trigger_refresh();
            }
            Message::CreateBranchFinished {
                result,
                switch_to_branches,
            } => {
                self.loading = false;
                match result {
                    Ok(()) => {
                        let refresh_task = self.trigger_refresh();
                        if switch_to_branches {
                            let switch_task = self.switch_tab(ActiveTab::Branches);
                            return Task::batch([switch_task, refresh_task]);
                        }
                        return refresh_task;
                    }
                    Err(e) => {
                        self.error_dialog = Some(e);
                        return self.trigger_refresh();
                    }
                }
            }
            Message::DeleteBranchAttemptFinished { branch, result } => {
                self.loading = false;
                match result {
                    Ok(()) => return self.trigger_refresh(),
                    Err(err) if is_not_fully_merged_error(&err) => {
                        self.delete_dialog = Some(DeleteConfirmKind::LocalBranchForce(branch));
                    }
                    Err(err) => {
                        self.error_dialog = Some(err);
                    }
                }
            }
            Message::DispatchExited => {
                return self.trigger_refresh();
            }
            Message::SearchChanged(q) => {
                self.search_query = q;
                self.context_menu = None;
                self.set_current_scroll_offset(0.0);
                self.rebuild_filtered_indices();
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::ClearSearch => {
                self.search_query.clear();
                self.context_menu = None;
                self.set_current_scroll_offset(0.0);
                self.rebuild_filtered_indices();
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::SwitchTab(tab) => {
                return self.switch_tab(tab);
            }
            Message::ToggleLocal => {
                self.local_open = !self.local_open;
                self.context_menu = None;
                self.rebuild_cached_rows();
                return self.clamp_current_scroll_offset();
            }
            Message::ToggleRemote => {
                self.remote_open = !self.remote_open;
                self.context_menu = None;
                self.rebuild_cached_rows();
                return self.clamp_current_scroll_offset();
            }
            Message::RowClicked(sec, idx) => {
                if let Some(item) = self.resolve_ref_item(sec, idx) {
                    self.selected_ref = Some((sec, item.name.clone()));
                }
                self.context_menu = None;
            }
            Message::RowRightClicked(sec, idx) => {
                if let Some(item) = self.resolve_ref_item(sec, idx) {
                    let name = item.name.clone();
                    self.selected_ref = Some((sec, name.clone()));
                    let position = crate::views::load_last_cursor().unwrap_or(Point::ORIGIN);
                    self.context_menu = Some(ContextMenuState {
                        position,
                        section: sec,
                        item_name: name,
                    });
                }
            }
            Message::ClearSelection => {
                self.selected_ref = None;
                self.context_menu = None;
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                if (self.current_scroll_offset() - new_offset).abs() < 1.0
                    && (self.list_viewport_height - new_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.set_current_scroll_offset(new_offset);
                self.list_viewport_height = new_height;
            }
            Message::WindowResized(size) => {
                self.window_size = size;
            }
            Message::WindowFocused => {
                if !self.loading
                    && !self
                        .last_refresh_at
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800))
                {
                    return self.trigger_refresh();
                }
            }
            Message::FetchRepo => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "fetch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--exec".to_string(),
                ]);
            }
            Message::RequestFetchAllBranches(remote) => {
                self.context_menu = None;
                self.delete_dialog = Some(DeleteConfirmKind::FetchAllBranches(remote));
            }
            Message::FetchAllBranchesConfigured(res) => match res {
                Ok(()) => {
                    self.loading = false;
                    return self.dispatch_console(vec![
                        "fetch".to_string(),
                        self.working_dir.to_string_lossy().to_string(),
                        "--exec".to_string(),
                    ]);
                }
                Err(msg) => {
                    self.loading = false;
                    self.error_dialog = Some(msg);
                }
            },
            Message::OpenChanges => {
                self.context_menu = None;
                self.spawn_subapp(vec![
                    "changes".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::SwitchLocal(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                    "--exec".to_string(),
                ]);
            }
            Message::FastForwardPull(name) => {
                self.context_menu = None;
                if let Some(item) = self.snapshot.local.iter().find(|b| b.name == name)
                    && let Some(up) = &item.upstream
                    && let Some((remote, remote_branch)) = up.split_once('/')
                {
                    if let Err(e) = crate::git::validate::validate_remote_name(remote) {
                        self.error_dialog = Some(e.to_string());
                        return Task::none();
                    }
                    if let Err(e) = crate::git::validate::validate_git_ref_name(remote_branch) {
                        self.error_dialog = Some(e.to_string());
                        return Task::none();
                    }
                    if let Err(e) = crate::git::validate::validate_git_ref_name(&name) {
                        self.error_dialog = Some(e.to_string());
                        return Task::none();
                    }
                    return self.run_light_action(
                        vec![
                            "fetch".to_string(),
                            "--".to_string(),
                            remote.to_string(),
                            format!("refs/heads/{remote_branch}:refs/heads/{name}"),
                        ],
                        true,
                    );
                }
            }
            Message::OpenPullDialog => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "pull".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::OpenPushDialog => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "push".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::PushLocalBranch(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "push".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    format!("refs/heads/{name}"),
                ]);
            }
            Message::OpenMerge(target) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "merge".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    target,
                ]);
            }
            Message::OpenLog(target) => {
                self.context_menu = None;
                self.spawn_subapp(vec![
                    "logs".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    target,
                ]);
            }
            Message::OpenCreateBranch {
                base_ref,
                behind_upstream,
                force_no_track,
            } => {
                self.context_menu = None;
                let use_upstream = behind_upstream.is_some();
                self.create_dialog = Some(CreateBranchDialogState {
                    name: String::new(),
                    base_ref: base_ref.clone(),
                    base_tooltip: None,
                    switch_after_create: true,
                    behind_upstream,
                    use_upstream,
                    force_no_track,
                });
                let dir = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = oneshot::channel();
                        let rev = base_ref.clone();
                        thread::spawn(move || {
                            let tip = fetch_commit_tooltip(&dir, &rev);
                            let _ = tx.send(tip);
                        });
                        (base_ref, rx.await.ok().flatten())
                    },
                    |(base_ref, tooltip)| Message::CreateBranchBaseTooltipLoaded {
                        base_ref,
                        tooltip,
                    },
                );
            }
            Message::OpenRenameBranch(old_name) => {
                self.context_menu = None;
                self.rename_dialog = Some(RenameDialogState {
                    new_name: old_name.clone(),
                    old_name,
                });
            }
            Message::RequestDeleteLocalBranch(branch) => {
                self.context_menu = None;
                self.delete_dialog = Some(DeleteConfirmKind::LocalBranchSafe(branch));
            }
            Message::SwitchRemote(name) => {
                self.context_menu = None;
                if let Some((_, local_short)) = name.split_once('/') {
                    if validate_git_ref_name(local_short).is_err() {
                        self.error_dialog =
                            Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                        return Task::none();
                    }
                    if let Err(conflict) = GitRepo::new(&self.working_dir).check_ref_name_conflict(
                        local_short,
                        RefTargetKind::Branch,
                        None,
                    ) {
                        self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                        return Task::none();
                    }
                }
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    format!("remotes/{name}"),
                    "--exec".to_string(),
                ]);
            }
            Message::CreateLocalBranch(local_short, remote_ref) => {
                self.context_menu = None;
                if validate_git_ref_name(&local_short).is_err() {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                    return Task::none();
                }
                if let Err(conflict) = GitRepo::new(&self.working_dir).check_ref_name_conflict(
                    &local_short,
                    RefTargetKind::Branch,
                    None,
                ) {
                    self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                    return Task::none();
                }
                return self.run_light_action(
                    vec![
                        "branch".to_string(),
                        "--".to_string(),
                        local_short,
                        format!("refs/remotes/{remote_ref}"),
                    ],
                    false,
                );
            }
            Message::DeleteRemoteBranch(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "delete-remote-branch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                ]);
            }
            Message::SwitchTag(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    format!("tags/{name}"),
                    "--exec".to_string(),
                ]);
            }
            Message::PushTag(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "push".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                    "--exec".to_string(),
                ]);
            }
            Message::RequestDeleteTag(name, is_unpushed) => {
                self.context_menu = None;
                let remote_name = self.snapshot.default_remote.clone();
                let can_delete_remote = !is_unpushed && remote_name.is_some();
                self.delete_dialog = Some(DeleteConfirmKind::Tag {
                    name,
                    can_delete_remote,
                    remote_name,
                    delete_remote: false,
                });
            }
            Message::CreateBranchBaseTooltipLoaded { base_ref, tooltip } => {
                if let Some(d) = &mut self.create_dialog
                    && d.base_ref == base_ref
                {
                    d.base_tooltip = tooltip;
                }
            }
            Message::CreateBranchNameChanged(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.name = filter_ascii_ref(&v);
                }
            }
            Message::CreateBranchSwitchToggled(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.switch_after_create = v;
                }
            }
            Message::CreateBranchUseUpstreamToggled(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.use_upstream = v;
                }
            }
            Message::ConfirmCreateBranch => {
                let valid = self
                    .create_dialog
                    .as_ref()
                    .is_some_and(|d| validate_git_ref_name(&d.name).is_ok());
                if valid {
                    let name = self
                        .create_dialog
                        .as_ref()
                        .map(|d| d.name.trim().to_string())
                        .unwrap_or_default();
                    if let Err(conflict) = GitRepo::new(&self.working_dir).check_ref_name_conflict(
                        &name,
                        RefTargetKind::Branch,
                        None,
                    ) {
                        self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                        return Task::none();
                    }
                    if let Some(d) = self.create_dialog.take() {
                        let name = d.name.trim().to_string();
                        let actual_base = if d.use_upstream {
                            d.behind_upstream
                                .as_ref()
                                .map(|(up, _)| {
                                    if up.starts_with("refs/") {
                                        up.clone()
                                    } else {
                                        format!("refs/remotes/{up}")
                                    }
                                })
                                .unwrap_or(d.base_ref)
                        } else {
                            d.base_ref
                        };
                        let mut args = if d.switch_after_create {
                            vec!["switch".to_string(), "-c".to_string(), name]
                        } else {
                            vec!["branch".to_string(), name]
                        };
                        if d.force_no_track || (d.use_upstream && d.behind_upstream.is_some()) {
                            args.push("--no-track".to_string());
                        }
                        let switch_to_branches = self.active_tab == ActiveTab::Tags
                            || actual_base.starts_with("refs/tags/");
                        if d.switch_after_create {
                            // `git switch -c <new-branch> [--no-track] -- <start-point>`
                            args.push("--".to_string());
                            args.push(actual_base);
                        } else {
                            // `git branch [--no-track] -- <branchname> <start-point>`
                            let branch_name = args.remove(1);
                            args.push("--".to_string());
                            args.push(branch_name);
                            args.push(actual_base);
                        }
                        return self.run_light_action_with(args, false, move |result| {
                            Message::CreateBranchFinished {
                                result,
                                switch_to_branches,
                            }
                        });
                    }
                } else if self.create_dialog.is_some() {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
            }
            Message::CancelCreateBranch => {
                self.create_dialog = None;
            }
            Message::RenameNewNameChanged(v) => {
                if let Some(d) = &mut self.rename_dialog {
                    d.new_name = filter_ascii_ref(&v);
                }
            }
            Message::ConfirmRenameBranch => {
                let valid = self.rename_dialog.as_ref().is_some_and(|d| {
                    let new_name = d.new_name.trim();
                    !new_name.is_empty()
                        && new_name != d.old_name
                        && validate_git_ref_name(new_name).is_ok()
                });
                if valid {
                    if let Some(d) = self.rename_dialog.as_ref() {
                        let new_name = d.new_name.trim();
                        if let Err(conflict) = GitRepo::new(&self.working_dir)
                            .check_ref_name_conflict(
                                new_name,
                                RefTargetKind::Branch,
                                Some(&d.old_name),
                            )
                        {
                            self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                            return Task::none();
                        }
                    }
                    if let Some(d) = self.rename_dialog.take() {
                        let new_name = d.new_name.trim().to_string();
                        return self.run_light_action(
                            vec![
                                "branch".to_string(),
                                "-m".to_string(),
                                "--".to_string(),
                                d.old_name,
                                new_name,
                            ],
                            false,
                        );
                    }
                } else if self.rename_dialog.as_ref().is_some_and(|d| {
                    !d.new_name.trim().is_empty() && d.new_name.trim() != d.old_name
                }) {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
            }
            Message::CancelRenameBranch => {
                self.rename_dialog = None;
            }
            Message::DeleteTagRemoteToggled(v) => {
                if let Some(DeleteConfirmKind::Tag { delete_remote, .. }) = &mut self.delete_dialog
                {
                    *delete_remote = v;
                }
            }
            Message::ConfirmDelete => {
                if let Some(kind) = self.delete_dialog.take() {
                    match kind {
                        DeleteConfirmKind::LocalBranchSafe(branch) => {
                            return self.run_delete_branch_safe(branch);
                        }
                        DeleteConfirmKind::LocalBranchForce(branch) => {
                            return self.run_light_action(
                                vec![
                                    "branch".to_string(),
                                    "-D".to_string(),
                                    "--".to_string(),
                                    branch,
                                ],
                                false,
                            );
                        }
                        DeleteConfirmKind::Tag {
                            name,
                            can_delete_remote,
                            remote_name,
                            delete_remote,
                        } => {
                            if can_delete_remote
                                && delete_remote
                                && let Some(remote) = remote_name
                            {
                                return self.run_delete_tag_with_remote(remote, name);
                            }
                            return self.run_light_action(
                                vec!["tag".to_string(), "-d".to_string(), "--".to_string(), name],
                                false,
                            );
                        }
                        DeleteConfirmKind::FetchAllBranches(remote) => {
                            return self.run_fetch_all_branches_config(remote);
                        }
                    }
                }
            }
            Message::CancelDelete => {
                self.delete_dialog = None;
            }
            Message::CopyError => {
                if let Some(err) = &self.error_dialog {
                    return iced::clipboard::write(err.clone());
                }
            }
            Message::DismissError => {
                self.error_dialog = None;
            }
            Message::CopyName(name) => {
                self.context_menu = None;
                return iced::clipboard::write(name);
            }
            Message::CopyCommitInfo(full_ref) => {
                self.context_menu = None;
                let dir = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = oneshot::channel();
                        thread::spawn(move || {
                            let res = fetch_commit_info(&dir, &full_ref);
                            let _ = tx.send(res);
                        });
                        rx.await
                            .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
                    },
                    Message::CopyCommitInfoLoaded,
                );
            }
            Message::CopyCommitInfoLoaded(result) => match result {
                Ok(info) => return iced::clipboard::write(info),
                Err(err) => self.error_dialog = Some(err),
            },
        }
        Task::none()
    }
}
