//! コンソール画面の Elm `update` 処理。

use iced::widget::scrollable;
use iced::Task;

use crate::git::output::strip_ansi;
use crate::git::repo::GitRepo;
use crate::git::validate::{sanitize_dir_name_input, sanitize_url_input};

use super::data::{extract_repo_name, is_git_url};
use super::{
    ConfirmDialog, ConsoleMode, ConsoleView, ExecPhase, Message, PullRejectSuggestion,
};

impl ConsoleView {
    /// `iced` メッセージ処理。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ClipboardUrlLoaded(opt) => {
                if let Some(text) = opt {
                    let trimmed = text.trim();
                    if is_git_url(trimmed)
                        && let ConsoleMode::Clone {
                            url,
                            dir_name,
                            dir_name_edited,
                            ..
                        } = &mut self.mode
                            && url.is_empty() {
                                *url = trimmed.to_string();
                                if !*dir_name_edited {
                                    *dir_name = extract_repo_name(url).unwrap_or_default();
                                }
                            }
                }
            }
            Message::CloneUrlChanged(v) => {
                if let ConsoleMode::Clone {
                    url,
                    dir_name,
                    dir_name_edited,
                    ..
                } = &mut self.mode
                {
                    *url = sanitize_url_input(&v);
                    if !*dir_name_edited {
                        *dir_name = extract_repo_name(url).unwrap_or_default();
                    }
                }
            }
            Message::CloneUseDirNameToggled(v) => {
                if let ConsoleMode::Clone { use_dir_name, .. } = &mut self.mode {
                    *use_dir_name = v;
                }
            }
            Message::CloneDirNameChanged(v) => {
                if let ConsoleMode::Clone {
                    dir_name,
                    dir_name_edited,
                    ..
                } = &mut self.mode
                {
                    *dir_name = sanitize_dir_name_input(&v);
                    *dir_name_edited = true;
                }
            }
            Message::CloneUseDepthToggled(v) => {
                if let ConsoleMode::Clone { use_depth, .. } = &mut self.mode {
                    *use_depth = v;
                }
            }
            Message::CloneDepthChanged(v) => {
                if let ConsoleMode::Clone { depth, .. } = &mut self.mode {
                    *depth = crate::views::filter_ascii_digits(&v);
                }
            }
            Message::CloneUseBranchToggled(v) => {
                if let ConsoleMode::Clone { use_branch, .. } = &mut self.mode {
                    *use_branch = v;
                }
            }
            Message::CloneBranchChanged(v) => {
                if let ConsoleMode::Clone { branch, .. } = &mut self.mode {
                    *branch = crate::views::filter_ascii_ref(&v);
                }
            }
            Message::CloneSubmodulesToggled(v) => {
                if let ConsoleMode::Clone {
                    clone_submodules, ..
                } = &mut self.mode
                {
                    *clone_submodules = v;
                }
            }
            Message::CloneSparseCheckoutToggled(v) => {
                if let ConsoleMode::Clone {
                    sparse_checkout, ..
                } = &mut self.mode
                {
                    *sparse_checkout = v;
                }
            }
            Message::FetchAllToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Fetch { all, .. } = &mut self.mode
                {
                    *all = v;
                }
            }
            Message::FetchPruneToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Fetch {
                        prune, prune_tags, ..
                    } = &mut self.mode
                {
                    *prune = v;
                    if !*prune {
                        *prune_tags = false;
                    }
                }
            }
            Message::FetchPruneTagsToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Fetch {
                        prune, prune_tags, ..
                    } = &mut self.mode
                    && *prune
                {
                    *prune_tags = v;
                }
            }
            Message::FetchTagsToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Fetch { tags, .. } = &mut self.mode
                {
                    *tags = v;
                }
            }
            Message::FetchRecurseSubmodulesToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Fetch {
                        recurse_submodules, ..
                    } = &mut self.mode
                {
                    *recurse_submodules = v;
                }
            }
            Message::PullFfOnlyToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Pull {
                        ff_only, rebase, ..
                    } = &mut self.mode
                {
                    *ff_only = v;
                    if *ff_only {
                        *rebase = false;
                    }
                }
            }
            Message::PullRebaseToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Pull {
                        ff_only, rebase, ..
                    } = &mut self.mode
                {
                    *rebase = v;
                    if *rebase {
                        *ff_only = false;
                    }
                }
            }
            Message::PullAutostashToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Pull { autostash, .. } = &mut self.mode
                {
                    *autostash = v;
                }
            }
            Message::PullRecurseSubmodulesToggled(v) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Pull {
                        recurse_submodules, ..
                    } = &mut self.mode
                {
                    *recurse_submodules = v;
                }
            }
            Message::PushRemoteNameChanged(v) => {
                if let ConsoleMode::Push { remote_name, .. } = &mut self.mode {
                    *remote_name = crate::views::filter_ascii(&v);
                }
            }
            Message::PushRemoteUrlChanged(v) => {
                if let ConsoleMode::Push { remote_url, .. } = &mut self.mode {
                    *remote_url = sanitize_url_input(&v);
                }
            }
            Message::PushForceWithLeaseToggled(v) => {
                if let ConsoleMode::Push {
                    force_with_lease, ..
                } = &mut self.mode
                {
                    *force_with_lease = v;
                }
            }
            Message::PushIncludeTagsToggled(v) => {
                if let ConsoleMode::Push { include_tags, .. } = &mut self.mode {
                    *include_tags = v;
                }
            }
            Message::PushSetUpstreamToggled(v) => {
                if let ConsoleMode::Push { set_upstream, .. } = &mut self.mode {
                    *set_upstream = v;
                }
            }
            Message::CleanupModeSelected(m) => {
                if self.phase == ExecPhase::Configuring
                    && let ConsoleMode::Cleanup { mode } = &mut self.mode {
                        *mode = m;
                    }
            }
            Message::SwitchTargetChanged(v) => {
                if let ConsoleMode::Switch { target } = &mut self.mode {
                    *target = crate::views::filter_ascii_ref(&v);
                }
            }
            Message::MergeTargetChanged(v) => {
                if let ConsoleMode::Merge { target, .. } = &mut self.mode {
                    *target = crate::views::filter_ascii_ref(&v);
                }
            }




            Message::MergeFfOnlyToggled(v) => {
                if let ConsoleMode::Merge {
                    ff_only,
                    no_commit,
                    squash,
                    ..
                } = &mut self.mode
                {
                    *ff_only = v;
                    if *ff_only {
                        *no_commit = false;
                        *squash = false;
                    }
                }
            }
            Message::MergeNoCommitToggled(v) => {
                if let ConsoleMode::Merge {
                    ff_only,
                    no_commit,
                    ..
                } = &mut self.mode
                {
                    *no_commit = v;
                    if *no_commit {
                        *ff_only = false;
                    }
                }
            }
            Message::MergeSquashToggled(v) => {
                if let ConsoleMode::Merge {
                    ff_only, squash, ..
                } = &mut self.mode
                {
                    *squash = v;
                    if *squash {
                        *ff_only = false;
                    }
                }
            }
            Message::DeleteRemoteChanged(v) => {
                if let ConsoleMode::DeleteRemoteBranch { remote, .. } = &mut self.mode {
                    *remote = crate::views::filter_ascii(&v);
                }
            }
            Message::DeleteBranchChanged(v) => {
                if let ConsoleMode::DeleteRemoteBranch { branch, .. } = &mut self.mode {
                    *branch = crate::views::filter_ascii_ref(&v);
                }
            }
            Message::ExecutePressed => {
                self.start_execution(false, false);
            }
            Message::CancelPressed => {
                self.cancel_execution();
                return iced::widget::operation::snap_to(
                    self.log_scroll_id.clone(),
                    scrollable::RelativeOffset::END,
                );
            }
            Message::ConfirmYes => {
                if let Some(dialog) = self.confirm_dialog.take() {
                    match dialog {
                        ConfirmDialog::ForcePush => self.start_execution(true, false),
                        ConfirmDialog::IndexLock(_) => self.start_execution(true, true),
                    }
                }
            }
            Message::ConfirmNo => {
                self.confirm_dialog = None;
            }
            Message::PullAfterReject { rebase } => {
                let repo = GitRepo::new(&self.working_dir);
                self.mode = ConsoleMode::Pull {
                    ff_only: false,
                    rebase,
                    autostash: false,
                    recurse_submodules: false,
                    has_uncommitted: repo.has_uncommitted_changes(),
                    ahead_count: repo.ahead_commit_count(),
                    has_unpushed_merges: repo.has_unpushed_merge_commits(),
                };
                self.pull_reject_suggestion = PullRejectSuggestion::None;
                self.start_execution(true, false);
            }
            Message::CopyLog => {
                let plain = self
                    .logs
                    .iter()
                    .map(|l| strip_ansi(l))
                    .collect::<Vec<_>>()
                    .join("\n");
                return iced::clipboard::write(plain);
            }
            Message::ConfigureSparse => {
                if let ConsoleMode::Clone {
                    url,
                    use_dir_name,
                    dir_name,
                    ..
                } = &self.mode
                {
                    let folder = if *use_dir_name && !dir_name.trim().is_empty() {
                        dir_name.trim().to_string()
                    } else {
                        extract_repo_name(url).unwrap_or_default()
                    };
                    let target_dir = if folder.is_empty() {
                        self.working_dir.clone()
                    } else {
                        self.working_dir.join(folder)
                    };
                    if let Ok(exe) = std::env::current_exe()
                        && let Err(e) = std::process::Command::new(exe)
                            .arg("sparse-checkout")
                            .arg(&target_dir)
                            .spawn()
                        {
                            crate::logger::log_line(
                                "ERROR",
                                &format!(
                                    "Failed to spawn sparse-checkout for {}: {e}",
                                    target_dir.display()
                                ),
                            );
                        }
                }
            }
            Message::OpenChanges => {
                if let Ok(exe) = std::env::current_exe()
                    && let Err(e) = std::process::Command::new(exe)
                        .arg("changes")
                        .arg(&self.working_dir)
                        .spawn()
                {
                    crate::logger::log_line(
                        "ERROR",
                        &format!(
                            "Failed to spawn changes for {}: {e}",
                            self.working_dir.display()
                        ),
                    );
                }
            }
            Message::CloseWindow => {
                if self.phase != ExecPhase::Running {
                    return iced::window::latest().and_then(iced::window::close);
                }
            }
            Message::StreamEvent(ev) => {
                self.handle_stream_event(ev);
                return iced::widget::operation::snap_to(
                    self.log_scroll_id.clone(),
                    scrollable::RelativeOffset::END,
                );
            }
            Message::WindowCloseRequested(id) => {
                if self.phase != ExecPhase::Running {
                    return iced::window::close(id);
                }
            }
        }
        Task::none()
    }
}
