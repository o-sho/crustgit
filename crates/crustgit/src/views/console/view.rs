//! コンソール画面の Elm `view` 描画および各パネル・ダイアログ描画ヘルパー。

use iced::widget::{
    button, checkbox, column, container, radio, rich_text, row, scrollable, span, text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length};

use crate::fonts::{ICON_FONT, icons};
use crate::i18n::{TextKey, tr, tr_pull_unpushed_banner, tr_push_no_upstream};

use super::{
    CleanupMode, ConfirmDialog, ConsoleMode, ConsoleView, ExecPhase, Message, PullRejectSuggestion,
    PushTarget,
};

impl ConsoleView {
    /// `iced` ビュー描画。
    pub fn view(&self) -> Element<'_, Message> {
        let is_running = self.phase == ExecPhase::Running;
        let controls_disabled = self.phase != ExecPhase::Configuring;
        let top = self.view_top_panel(controls_disabled);
        let center = self.view_central_panel();
        let bottom = self.view_bottom_panel(is_running);

        let base = container(
            column![top, center, bottom]
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        if let Some(dialog) = &self.confirm_dialog {
            let modal = self.view_confirm_dialog(dialog);
            iced::widget::stack![base, crate::views::modal_backdrop(modal),].into()
        } else {
            base.into()
        }
    }

    fn view_top_panel(&self, is_running: bool) -> Element<'_, Message> {
        let lang = self.lang;
        let mut col = column![].spacing(6).width(Length::Fill);

        let (mode_icon, mode_title) = match &self.mode {
            ConsoleMode::Clone { .. } => (icons::CLONE, "Clone"),
            ConsoleMode::SparseCheckout { .. } => (icons::SPARSE_CHECKOUT, "Sparse Checkout"),
            ConsoleMode::Init => (icons::REPO, "Init"),
            ConsoleMode::Fetch { .. } => (icons::CLOUD_DOWNLOAD, "Fetch"),
            ConsoleMode::Pull { .. } => (icons::DOWNLOAD, "Pull"),
            ConsoleMode::Push { .. } => (icons::CLOUD_UPLOAD, "Push"),
            ConsoleMode::Cleanup { .. } => (icons::CLEANUP, "Cleanup"),
            ConsoleMode::Switch { .. } => (icons::SWAP_HORIZONTAL, "Switch"),
            ConsoleMode::Merge { .. } => (icons::MERGE, "Merge"),
            ConsoleMode::DeleteRemoteBranch { .. } => (icons::TRASH, "Delete Remote Branch"),
            ConsoleMode::SubmoduleUpdate { .. } => (icons::REPO, "Submodule Update"),
        };

        let resolved_theme = crate::theme::current_resolved_theme();
        let header_row = row![
            text(mode_icon.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderIcon
                )),
            text(mode_title).size(16),
            text("|").size(14).color(crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::HeaderSeparator
            )),
            text(format!("{}", self.working_dir.display()))
                .size(14)
                .color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::HeaderPath
                )),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        col = col.push(header_row);

        match &self.mode {
            ConsoleMode::Clone {
                url,
                use_dir_name,
                dir_name,
                use_depth,
                depth,
                use_branch,
                branch,
                clone_submodules,
                sparse_checkout,
                ..
            } => {
                let mut url_input = text_input("https://...", url)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(Length::Fill);
                if !is_running {
                    url_input = url_input.on_input(Message::CloneUrlChanged);
                }
                col = col.push(
                    row![text("URL:").size(13), url_input]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );

                let mut dir_chk = checkbox(*use_dir_name).label("Dir:").size(15).text_size(13);
                if !is_running {
                    dir_chk = dir_chk.on_toggle(Message::CloneUseDirNameToggled);
                }
                let mut dir_input = text_input("", dir_name)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(220);
                if !is_running && *use_dir_name {
                    dir_input = dir_input.on_input(Message::CloneDirNameChanged);
                }
                col = col.push(
                    row![dir_chk, dir_input]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );

                let mut branch_chk = checkbox(*use_branch)
                    .label("Branch/Tag:")
                    .size(15)
                    .text_size(13);
                if !is_running {
                    branch_chk = branch_chk.on_toggle(Message::CloneUseBranchToggled);
                }
                let mut branch_input = text_input("main / v1.0.0", branch)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(220);
                if !is_running && *use_branch {
                    branch_input = branch_input.on_input(Message::CloneBranchChanged);
                }
                col = col.push(
                    row![branch_chk, branch_input]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );

                let mut depth_chk = checkbox(*use_depth).label("Depth:").size(15).text_size(13);
                if !is_running {
                    depth_chk = depth_chk.on_toggle(Message::CloneUseDepthToggled);
                }
                let mut depth_input = text_input("1", depth)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(80);
                if !is_running && *use_depth {
                    depth_input = depth_input.on_input(Message::CloneDepthChanged);
                }
                let mut sub_chk = checkbox(*clone_submodules)
                    .label(tr(lang, TextKey::CloneSubmodulesLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    sub_chk = sub_chk.on_toggle(Message::CloneSubmodulesToggled);
                }
                let mut sparse_chk = checkbox(*sparse_checkout)
                    .label(tr(lang, TextKey::CloneSparseCheckoutLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    sparse_chk = sparse_chk.on_toggle(Message::CloneSparseCheckoutToggled);
                }
                col = col.push(
                    row![depth_chk, depth_input]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
                col = col.push(sub_chk);
                col = col.push(sparse_chk);
            }
            ConsoleMode::SparseCheckout { .. } => {}
            ConsoleMode::Init => {
                col = col.push(
                    text(format!(
                        "{}: {}",
                        tr(lang, TextKey::InitRepoDesc),
                        self.working_dir.display()
                    ))
                    .size(13),
                );
            }
            ConsoleMode::Fetch {
                all,
                prune,
                tags,
                prune_tags,
                recurse_submodules,
            } => {
                let mut all_chk = checkbox(*all)
                    .label(tr(lang, TextKey::FetchAllLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    all_chk = all_chk.on_toggle(Message::FetchAllToggled);
                }
                let mut prune_chk = checkbox(*prune)
                    .label(tr(lang, TextKey::FetchPruneLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    prune_chk = prune_chk.on_toggle(Message::FetchPruneToggled);
                }
                let mut prune_tags_chk = checkbox(*prune_tags)
                    .label(tr(lang, TextKey::FetchPruneTagsLabel))
                    .size(15)
                    .text_size(13);
                if !is_running && *prune {
                    prune_tags_chk = prune_tags_chk.on_toggle(Message::FetchPruneTagsToggled);
                }
                let mut tags_chk = checkbox(*tags)
                    .label(tr(lang, TextKey::FetchTagsLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    tags_chk = tags_chk.on_toggle(Message::FetchTagsToggled);
                }
                let mut recurse_chk = checkbox(*recurse_submodules)
                    .label(tr(lang, TextKey::FetchRecurseSubmodulesLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    recurse_chk = recurse_chk.on_toggle(Message::FetchRecurseSubmodulesToggled);
                }
                col = col.push(
                    column![
                        all_chk,
                        prune_chk,
                        container(prune_tags_chk).padding(iced::Padding {
                            top: 0.0,
                            right: 0.0,
                            bottom: 0.0,
                            left: 20.0,
                        }),
                        tags_chk,
                        recurse_chk,
                    ]
                    .spacing(6),
                );
            }
            ConsoleMode::Pull {
                ff_only,
                rebase,
                autostash,
                recurse_submodules,
                has_uncommitted,
                ahead_count,
                has_unpushed_merges,
            } => {
                let mut ff_chk = checkbox(*ff_only)
                    .label(tr(lang, TextKey::FfOnlyLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    ff_chk = ff_chk.on_toggle(Message::PullFfOnlyToggled);
                }
                let mut rb_chk = checkbox(*rebase)
                    .label(tr(lang, TextKey::PullRebaseLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    rb_chk = rb_chk.on_toggle(Message::PullRebaseToggled);
                }
                let mut autostash_chk = checkbox(*autostash)
                    .label(tr(lang, TextKey::PullAutostashLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    autostash_chk = autostash_chk.on_toggle(Message::PullAutostashToggled);
                }
                let mut recurse_chk = checkbox(*recurse_submodules)
                    .label(tr(lang, TextKey::PullRecurseSubmodulesLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    recurse_chk = recurse_chk.on_toggle(Message::PullRecurseSubmodulesToggled);
                }
                col = col.push(column![ff_chk, rb_chk, autostash_chk, recurse_chk].spacing(6));

                if *has_uncommitted {
                    let (bg, icon, banner_text) = if *autostash {
                        (
                            crate::theme::color(
                                resolved_theme,
                                crate::theme::ColorKey::BadgeInfoBg,
                            ),
                            icons::INFO,
                            tr(lang, TextKey::PullAutostashBanner),
                        )
                    } else {
                        (
                            crate::theme::color(
                                resolved_theme,
                                crate::theme::ColorKey::BadgeWarningBg,
                            ),
                            icons::WARNING,
                            tr(lang, TextKey::PullUncommittedBanner),
                        )
                    };
                    col = col.push(view_banner(bg, icon, banner_text));
                }
                if *ahead_count > 0 && !*rebase && !*has_unpushed_merges {
                    col = col.push(view_banner(
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                        icons::INFO,
                        &tr_pull_unpushed_banner(lang, *ahead_count),
                    ));
                }
            }
            ConsoleMode::Push {
                force_with_lease,
                include_tags,
                needs_remote_setup,
                set_upstream,
                remote_name,
                remote_url,
                target_ref,
            } => {
                let is_tag = matches!(target_ref, Some(PushTarget::Tag(_)));
                let target_branch = match target_ref {
                    Some(PushTarget::Branch(b)) => Some(b.as_str()),
                    _ => None,
                };
                if let Some(branch) = target_branch {
                    col = col.push(
                        row![
                            text("Branch:").size(13),
                            text(branch.to_string()).size(13).color(crate::theme::color(
                                resolved_theme,
                                crate::theme::ColorKey::TextPrimary,
                            )),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                }
                if *needs_remote_setup {
                    col = col.push(view_banner(
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                        icons::INFO,
                        tr(lang, TextKey::PushNoRemoteWarning),
                    ));
                    let mut rn = text_input("origin", remote_name)
                        .size(13)
                        .padding(crate::views::TEXT_INPUT_PADDING)
                        .width(160);
                    let mut ru = text_input("https://...", remote_url)
                        .size(13)
                        .padding(crate::views::TEXT_INPUT_PADDING)
                        .width(Length::Fill);
                    if !is_running {
                        rn = rn.on_input(Message::PushRemoteNameChanged);
                        ru = ru.on_input(Message::PushRemoteUrlChanged);
                    }
                    col = col.push(
                        row![text("Remote:").size(13), rn, text("URL:").size(13), ru,]
                            .spacing(8)
                            .align_y(Alignment::Center),
                    );
                } else if *set_upstream && !is_tag {
                    let refspec = target_branch
                        .map(|b| format!("refs/heads/{b}"))
                        .unwrap_or_else(|| "HEAD".to_string());
                    col = col.push(view_banner(
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                        icons::INFO,
                        &tr_push_no_upstream(lang, remote_name, &refspec),
                    ));
                }

                let mut force_chk = checkbox(*force_with_lease)
                    .label(tr(lang, TextKey::PushForceWithLeaseLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    force_chk = force_chk.on_toggle(Message::PushForceWithLeaseToggled);
                }
                let mut tags_chk = checkbox(*include_tags)
                    .label(tr(lang, TextKey::PushTagsLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    tags_chk = tags_chk.on_toggle(Message::PushIncludeTagsToggled);
                }
                let mut opts_col = column![force_chk, tags_chk].spacing(6);
                if !is_tag {
                    let mut up_chk = checkbox(*set_upstream)
                        .label(tr(lang, TextKey::PushSetUpstreamLabel))
                        .size(15)
                        .text_size(13);
                    if !is_running && !*needs_remote_setup {
                        up_chk = up_chk.on_toggle(Message::PushSetUpstreamToggled);
                    }
                    opts_col = opts_col.push(up_chk);
                }
                col = col.push(opts_col);
            }

            ConsoleMode::Cleanup { mode } => {
                col = col.push(
                    text(format!("Path: {}", self.anchor_path.display()))
                        .size(13)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextSecondary,
                        )),
                );
                col = col.push(view_banner(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                    icons::WARNING,
                    tr(lang, TextKey::CleanupWarning),
                ));
                let r1 = radio(
                    tr(lang, TextKey::CleanupIgnoredOnly),
                    CleanupMode::IgnoredOnly,
                    Some(*mode),
                    Message::CleanupModeSelected,
                )
                .size(15)
                .text_size(13);
                let r2 = radio(
                    tr(lang, TextKey::CleanupAllUntracked),
                    CleanupMode::AllUntracked,
                    Some(*mode),
                    Message::CleanupModeSelected,
                )
                .size(15)
                .text_size(13);
                let r3 = radio(
                    tr(lang, TextKey::CleanupHardReset),
                    CleanupMode::AllAndReset,
                    Some(*mode),
                    Message::CleanupModeSelected,
                )
                .size(15)
                .text_size(13);
                col = col.push(column![r1, r2, r3].spacing(4));
            }
            ConsoleMode::Switch { target } => {
                let mut ti = text_input("", target)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(Length::Fill);
                if !is_running {
                    ti = ti.on_input(Message::SwitchTargetChanged);
                }
                col = col.push(
                    row![text("Target:").size(13), ti]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
            }
            ConsoleMode::Merge {
                target,
                ff_only,
                no_commit,
                squash,
            } => {
                let mut ti = text_input("", target)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(Length::Fill);
                if !is_running {
                    ti = ti.on_input(Message::MergeTargetChanged);
                }
                col = col.push(
                    row![text("Source:").size(13), ti]
                        .spacing(8)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                );
                let mut ff_chk = checkbox(*ff_only)
                    .label(tr(lang, TextKey::FfOnlyLabel))
                    .size(15)
                    .text_size(13);
                let mut nc_chk = checkbox(*no_commit)
                    .label(tr(lang, TextKey::MergeNoCommitLabel))
                    .size(15)
                    .text_size(13);
                let mut sq_chk = checkbox(*squash)
                    .label(tr(lang, TextKey::MergeSquashLabel))
                    .size(15)
                    .text_size(13);
                if !is_running {
                    ff_chk = ff_chk.on_toggle(Message::MergeFfOnlyToggled);
                    nc_chk = nc_chk.on_toggle(Message::MergeNoCommitToggled);
                    sq_chk = sq_chk.on_toggle(Message::MergeSquashToggled);
                }
                col = col.push(column![ff_chk, nc_chk, sq_chk].spacing(6));
            }
            ConsoleMode::DeleteRemoteBranch { remote, branch } => {
                let mut ri = text_input("origin", remote)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(140);
                let mut bi = text_input("", branch)
                    .size(13)
                    .padding(crate::views::TEXT_INPUT_PADDING)
                    .width(Length::Fill);
                if !is_running {
                    ri = ri.on_input(Message::DeleteRemoteChanged);
                    bi = bi.on_input(Message::DeleteBranchChanged);
                }
                col = col.push(
                    row![text("Remote:").size(13), ri, text("Branch:").size(13), bi,]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
                col = col.push(view_banner(
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                    icons::WARNING,
                    tr(lang, TextKey::DeleteRemoteBranchWarning),
                ));
            }
            ConsoleMode::SubmoduleUpdate { .. } => {}
        }

        col.into()
    }

    fn view_central_panel(&self) -> Element<'_, Message> {
        let mut log_col = column![].spacing(2).width(Length::Fill);
        let console_font = crate::fonts::mono_font();
        let default_color = crate::theme::color(
            crate::theme::ResolvedTheme::Dark,
            crate::theme::ColorKey::ConsoleDefaultText,
        );
        for line in &self.logs {
            let mut spans = Vec::with_capacity(line.spans.len().max(1));
            if line.spans.is_empty() {
                spans.push(span::<(), iced::Font>(" ").size(13));
            } else {
                for s in &line.spans {
                    let color = s.color.or(line.fallback_color).unwrap_or(default_color);
                    let sp = span::<(), iced::Font>(s.text.as_str())
                        .color(color)
                        .size(13);
                    spans.push(sp);
                }
            }
            log_col = log_col.push(rich_text(spans).font(console_font));
        }

        container(
            scrollable(container(log_col).padding(8).width(Length::Fill))
                .id(self.log_scroll_id.clone())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::ConsoleBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::ConsoleBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
    }

    fn view_bottom_panel(&self, is_running: bool) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        let lang = self.lang;
        let mut left = row![].spacing(8).align_y(Alignment::Center);

        match self.phase {
            ExecPhase::Configuring => {}
            ExecPhase::Running => {
                left = left.push(crate::views::badge_container(
                    text(tr(lang, TextKey::RunningLabel))
                        .size(12)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextOnBadge,
                        )),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                ));
            }
            ExecPhase::Finished {
                exit_code,
                has_warning,
            } => {
                let (bg, label) = if exit_code == 0 && has_warning {
                    (
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                        tr(lang, TextKey::CompletedWithWarningsLabel),
                    )
                } else if exit_code == 0 {
                    (
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeSuccessBg),
                        tr(lang, TextKey::SuccessLabel),
                    )
                } else {
                    (
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                        tr(lang, TextKey::FailedLabel),
                    )
                };
                left = left.push(crate::views::badge_container(
                    text(label).size(12).color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextOnBadge,
                    )),
                    bg,
                ));
                match self.pull_reject_suggestion {
                    PullRejectSuggestion::Rebase => {
                        left = left.push(
                            button(text(tr(lang, TextKey::RunPullRebaseButton)).size(13))
                                .padding([5, 12])
                                .on_press(Message::PullAfterReject { rebase: true }),
                        );
                    }
                    PullRejectSuggestion::Merge => {
                        left = left.push(
                            button(text(tr(lang, TextKey::RunPullButton)).size(13))
                                .padding([5, 12])
                                .on_press(Message::PullAfterReject { rebase: false }),
                        );
                    }
                    PullRejectSuggestion::None => {}
                }
                if self.pull_conflict_detected {
                    left = left.push(
                        button(text(tr(lang, TextKey::OpenChangesButton)).size(13))
                            .padding([5, 12])
                            .on_press(Message::OpenChanges),
                    );
                }
            }
        }

        let mut right = row![].spacing(8).align_y(Alignment::Center);
        if matches!(self.phase, ExecPhase::Finished { exit_code: 0, .. })
            && let ConsoleMode::Clone {
                sparse_checkout: true,
                ..
            } = &self.mode
        {
            right = right.push(
                button(text("Configure Sparse").size(13))
                    .padding([5, 12])
                    .on_press(Message::ConfigureSparse),
            );
        }
        if !self.logs.is_empty() {
            right = right.push(
                button(text(tr(lang, TextKey::CopyLogButton)).size(13))
                    .padding([5, 12])
                    .on_press(Message::CopyLog),
            );
        }
        if self.phase == ExecPhase::Configuring {
            right = right.push(
                button(text(tr(lang, TextKey::ExecuteButton)).size(13))
                    .padding([5, 12])
                    .on_press(Message::ExecutePressed),
            );
        }
        if self.phase == ExecPhase::Running {
            let mut cancel_btn =
                button(text(tr(lang, TextKey::CancelButton)).size(13)).padding([5, 12]);
            if !self.cancelling {
                cancel_btn = cancel_btn.on_press(Message::CancelPressed);
            }
            right = right.push(cancel_btn);
        }
        let mut close_btn = button(text(tr(lang, TextKey::CloseButton)).size(13)).padding([5, 12]);
        if !is_running {
            close_btn = close_btn.on_press(Message::CloseWindow);
        }
        right = right.push(close_btn);

        row![left, iced::widget::space::horizontal(), right]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into()
    }

    fn view_confirm_dialog(&self, dialog: &ConfirmDialog) -> Element<'_, Message> {
        let lang = self.lang;
        let (title, body) = match dialog {
            ConfirmDialog::IndexLock(path) => (
                tr(lang, TextKey::ConfirmIndexLockTitle).to_string(),
                format!(
                    "{}\n{}\n\n{}",
                    tr(lang, TextKey::ConfirmIndexLockExists),
                    path.display(),
                    tr(lang, TextKey::ConfirmIndexLock),
                ),
            ),
            ConfirmDialog::ForcePush => (
                tr(lang, TextKey::ConfirmForcePushTitle).to_string(),
                tr(lang, TextKey::PushForceWarning).to_string(),
            ),
        };
        let (no_label, yes_label) = (tr(lang, TextKey::NoLabel), tr(lang, TextKey::YesLabel));

        let resolved_theme = crate::theme::current_resolved_theme();
        container(
            column![
                text(title).size(15).color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextPrimary
                )),
                text(body).size(13).color(crate::theme::color(
                    resolved_theme,
                    crate::theme::ColorKey::TextSecondary
                )),
                row![
                    iced::widget::space::horizontal(),
                    button(text(yes_label).size(13))
                        .padding([5, 12])
                        .on_press(Message::ConfirmYes),
                    button(text(no_label).size(13))
                        .padding([5, 12])
                        .on_press(Message::ConfirmNo),
                ]
                .spacing(8)
            ]
            .spacing(12)
            .width(420),
        )
        .padding(16)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfaceCardBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::SurfaceCardBorder.from_iced(theme),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .into()
    }
}

fn view_banner<'a>(bg: Color, icon: char, label: &str) -> Element<'a, Message> {
    let fg = crate::theme::color(
        crate::theme::current_resolved_theme(),
        crate::theme::ColorKey::TextOnBadge,
    );
    container(
        row![
            text(icon.to_string()).font(ICON_FONT).size(12).color(fg),
            text(label.to_string()).size(12).color(fg),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([4, 8])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            radius: 4.0.into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}
