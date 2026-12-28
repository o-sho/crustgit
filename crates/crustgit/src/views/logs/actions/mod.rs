//! Logs 画面用履歴改変・ファイル復元アクションおよび確認・編集モーダルモジュール。
//!
//! `Revert`, `Reset`, `Create Tag`, `Delete Tag`, `Edit Message`, `Cherry-pick`,
//! `Restore to this commit` の UI モーダル状態管理と非同期 Git 実行を担当します。

mod git;
mod types;
mod view;

use std::path::Path;
use std::sync::atomic::Ordering;

use iced::widget::text_editor;
use iced::{Element, Task};

use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::i18n::{
    Lang, TextKey, tr, tr_branch_created, tr_cherry_pick_desc, tr_delete_local_tag_confirm,
    tr_edit_message_completed, tr_ref_conflict, tr_reset_branch_title, tr_reset_completed,
    tr_restore_files_desc, tr_restore_more_files, tr_revert_commits_desc, tr_tag_created,
    tr_tag_created_push_failed, tr_tag_deleted,
};
use crate::views::filter_ascii_ref;

use super::data::CommitEntry;

pub(super) use git::{
    TMP_SEQ, format_command_output, run_cherry_pick_sync, run_edit_message_sync,
    run_restore_files_sync, run_revert_sync, spawn_changes_window,
};
use git::{
    check_other_author, format_command_spawn_error, is_pushed_to_remote, summarize_git_error,
};
pub use git::{compute_ancestor_cache, is_ancestor_of_head};
#[cfg(test)]
pub use git::{
    is_on_head_first_parent, normalize_exe_for_git_sh, order_commits_for_cherry_pick,
    order_commits_for_revert,
};

use types::LogsActionModal;
pub use types::{
    ActionCommitTarget, ActionResultStatus, ActionResultSummary, ActionStepResult,
    ActionStepStatus, LogsActionMessage, LogsActionOutcome, ResetMode,
};

/// 派生元コミット情報のツールチップ文字列を 1 回だけ整形して返します。
fn format_base_commit_tooltip(entry: &CommitEntry) -> String {
    let subject: String = if entry.subject.chars().count() > 80 {
        let mut s: String = entry.subject.chars().take(77).collect();
        s.push_str("...");
        s
    } else {
        entry.subject.clone()
    };
    format!(
        "Author: {}\nHash: {}\nDate: {}\n{}",
        entry.author_name, entry.full_hash, entry.date, subject
    )
}

/// Logs 画面の履歴改変・復元アクションおよびモーダル状態を管理するコントローラ。
pub struct LogsActionController {
    modal: Option<LogsActionModal>,
    is_busy: bool,
    /// 祖先判定キャッシュ用の選択コミットハッシュ一覧。
    cached_ancestor_key: Vec<String>,
    /// 選択コミットすべてが `HEAD` の祖先かどうか。
    cached_all_ancestors: bool,
    /// 選択コミットに `HEAD` の祖先が 1 件でも含まれるか（未確定時は安全側 `true`）。
    cached_any_ancestor: bool,
    /// 単一選択時の第 1 親本線判定キャッシュ。
    cached_single_on_first_parent: bool,
}

impl Default for LogsActionController {
    fn default() -> Self {
        Self::new()
    }
}

impl LogsActionController {
    /// 新しい `LogsActionController` を生成します。
    pub fn new() -> Self {
        Self {
            modal: None,
            is_busy: false,
            cached_ancestor_key: Vec::new(),
            cached_all_ancestors: false,
            cached_any_ancestor: true,
            cached_single_on_first_parent: false,
        }
    }

    /// 祖先・本線判定キャッシュをクリアします。
    pub fn invalidate_cache(&mut self) {
        self.cached_ancestor_key.clear();
        self.cached_all_ancestors = false;
        self.cached_any_ancestor = true;
        self.cached_single_on_first_parent = false;
    }

    /// 非同期 Git コマンドが実行中かどうかを返します。
    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// 現在開いているモーダルがあれば閉じます。
    pub fn close_modal(&mut self) {
        self.modal = None;
    }

    /// 現在いずれかのモーダルダイアログが開いているかを返します。
    pub fn has_open_modal(&self) -> bool {
        self.modal.is_some()
    }

    /// 祖先判定キャッシュが現在の選択に対して確定済みかどうかを返します。
    pub fn is_ancestor_cache_ready(&self) -> bool {
        !self.cached_ancestor_key.is_empty()
    }

    /// キャッシュ済みの対象コミットハッシュ列を返します。
    pub fn cached_ancestor_key(&self) -> &[String] {
        &self.cached_ancestor_key
    }

    /// キャッシュ済みの「選択コミットすべてが `HEAD` の祖先か」判定を返します。
    pub fn cached_all_ancestors(&self) -> bool {
        self.cached_all_ancestors
    }

    /// キャッシュ済みの「選択コミットに `HEAD` の祖先が 1 件でも含まれるか」判定を返します。
    pub fn cached_any_ancestor(&self) -> bool {
        self.cached_any_ancestor
    }

    /// キャッシュ済みの「単一選択コミットが `HEAD` の第 1 親本線上にあるか」判定を返します。
    pub fn cached_single_on_first_parent(&self) -> bool {
        self.cached_single_on_first_parent
    }

    /// 非同期で計算された祖先・第1親本線判定キャッシュを適用します。
    pub fn apply_ancestor_cache(
        &mut self,
        key: Vec<String>,
        all_ancestors: bool,
        any_ancestor: bool,
        single_on_first_parent: bool,
    ) {
        self.cached_ancestor_key = key;
        self.cached_all_ancestors = all_ancestors;
        self.cached_any_ancestor = any_ancestor;
        self.cached_single_on_first_parent = single_on_first_parent;
    }

    /// Revert 確認モーダルを開きます。
    pub fn open_revert(&mut self, selected: &[&CommitEntry], current_branch: &str, lang: Lang) {
        let commits_newest_first: Vec<ActionCommitTarget> = selected
            .iter()
            .rev()
            .copied()
            .map(ActionCommitTarget::from)
            .collect();
        let has_merge = selected.iter().any(|c| c.is_merge());
        let description = tr_revert_commits_desc(lang, current_branch, commits_newest_first.len());
        self.modal = Some(LogsActionModal::Revert {
            commits_newest_first,
            has_merge,
            description,
        });
    }

    /// Reset 確認・モード選択モーダルを開きます。
    pub fn open_reset(
        &mut self,
        working_dir: &Path,
        entry: &CommitEntry,
        current_branch: &str,
        lang: Lang,
    ) {
        // 過去方向（HEAD の祖先）へ戻す場合のみ履歴改変となり得るため Push 済み警告を判定する。
        // 分岐していない前方（HEAD の子孫）への Reset は履歴を巻き戻さないため改変警告は不要。
        let is_pushed = is_ancestor_of_head(working_dir, &entry.full_hash)
            && is_pushed_to_remote(working_dir, &entry.full_hash);
        self.modal = Some(LogsActionModal::Reset {
            full_hash: entry.full_hash.clone(),
            short_hash: entry.short_hash.clone(),
            title_prefix: tr_reset_branch_title(lang, current_branch),
            mode: ResetMode::Mixed,
            is_pushed,
        });
    }

    /// Cherry-pick 確認モーダルを開きます。
    pub fn open_cherry_pick(
        &mut self,
        selected: &[&CommitEntry],
        current_branch: &str,
        lang: Lang,
    ) {
        let commits_oldest_first: Vec<ActionCommitTarget> = selected
            .iter()
            .copied()
            .map(ActionCommitTarget::from)
            .collect();
        let description = tr_cherry_pick_desc(lang, commits_oldest_first.len(), current_branch);
        self.modal = Some(LogsActionModal::CherryPick {
            commits_oldest_first,
            description,
        });
    }

    /// 新規ブランチ作成モーダルを開きます。
    pub fn open_create_branch(&mut self, entry: &CommitEntry) {
        self.modal = Some(LogsActionModal::CreateBranch {
            base_rev: entry.full_hash.clone(),
            base_label: format!("Base: {}", entry.short_hash),
            base_tooltip: format_base_commit_tooltip(entry),
            branch_name: String::new(),
            switch_after_create: true,
        });
    }

    /// コミットメッセージ編集モーダルを開きます。
    pub fn open_edit_message(&mut self, working_dir: &Path, entry: &CommitEntry, lang: Lang) {
        let is_pushed = is_pushed_to_remote(working_dir, &entry.full_hash);
        // 件名と本文を空行で結合してエディタの初期テキストを構築する
        let full_msg = if entry.body.trim().is_empty() {
            entry.subject.clone()
        } else {
            format!("{}\n\n{}", entry.subject, entry.body.trim_end())
        };
        let other_author_warning = check_other_author(working_dir, entry).map(|author| {
            tr(lang, TextKey::EditMessageOtherAuthorWarning).replace("{author}", &author)
        });
        self.modal = Some(LogsActionModal::EditMessage {
            full_hash: entry.full_hash.clone(),
            short_hash: entry.short_hash.clone(),
            title: format!("Edit Message ({})", entry.short_hash),
            message: text_editor::Content::with_text(&full_msg),
            is_pushed,
            other_author_warning,
        });
    }

    /// タグ作成モーダルを開きます。
    pub fn open_create_tag(&mut self, working_dir: &Path, entry: &CommitEntry, lang: Lang) {
        let remote_name = GitRepo::new(working_dir).default_remote();
        let push_label = match &remote_name {
            Some(remote) => crate::i18n::tr_push_tag_to_remote(lang, remote),
            None => tr(lang, TextKey::CreateTagPushNoRemote).to_string(),
        };
        self.modal = Some(LogsActionModal::CreateTag {
            full_hash: entry.full_hash.clone(),
            title: format!("Create Tag ({})", entry.short_hash),
            tag_name: String::new(),
            annotation: String::new(),
            push_to_remote: false,
            remote_name,
            push_label,
        });
    }

    /// タグ削除モーダルを開きます（1件なら直接確認、複数なら選択モーダル）。
    pub fn open_delete_tag(&mut self, tags: Vec<String>, lang: Lang) {
        if tags.len() == 1 {
            let confirm_message = tr_delete_local_tag_confirm(lang, &tags[0]);
            self.modal = Some(LogsActionModal::DeleteTagSingle {
                tag_name: tags[0].clone(),
                confirm_message,
            });
        } else if tags.len() > 1 {
            self.modal = Some(LogsActionModal::DeleteTagSelect {
                tags,
                selected_idx: 0,
            });
        }
    }

    /// 指定コミットからのファイル復元確認モーダルを開きます。
    pub fn open_restore_files(
        &mut self,
        newest: &CommitEntry,
        paths: Vec<String>,
        is_multi_commit: bool,
        lang: Lang,
    ) {
        if paths.is_empty() {
            return;
        }
        let (desc_prefix, desc_suffix) = tr_restore_files_desc(lang, paths.len(), is_multi_commit);
        let more_label = (paths.len() > 10).then(|| tr_restore_more_files(lang, paths.len() - 10));
        self.modal = Some(LogsActionModal::RestoreFiles {
            newest_full_hash: newest.full_hash.clone(),
            newest_short_hash: newest.short_hash.clone(),
            desc_prefix,
            desc_suffix,
            more_label,
            paths,
        });
    }
    /// モーダル内の UI イベントおよび非同期アクション完了通知を処理します。
    ///
    /// 戻り値: `(実行すべき非同期タスク, 親画面へ通知する完了結果)`
    pub fn update(
        &mut self,
        msg: LogsActionMessage,
        working_dir: &Path,
        lang: Lang,
    ) -> (Task<LogsActionMessage>, Option<LogsActionOutcome>) {
        match msg {
            // キャンセルまたはモーダル閉じる要求：モーダル状態を破棄
            LogsActionMessage::CloseModal => {
                self.modal = None;
                (Task::none(), None)
            }
            // 非同期 Git コマンド完了：ビジー状態を解除し、結果を親画面へ委譲
            LogsActionMessage::ActionCompleted(outcome) => {
                self.is_busy = false;
                (Task::none(), Some(outcome))
            }
            // --- Revert モーダル ---
            LogsActionMessage::ConfirmRevert => {
                if let Some(LogsActionModal::Revert {
                    commits_newest_first,
                    ..
                }) = self.modal.take()
                {
                    return (
                        self.spawn_revert(working_dir, commits_newest_first, lang),
                        None,
                    );
                }
                (Task::none(), None)
            }
            // --- Reset モーダル ---
            LogsActionMessage::ResetModeChanged(mode) => {
                if let Some(LogsActionModal::Reset { mode: m, .. }) = &mut self.modal {
                    *m = mode;
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmReset => {
                if let Some(LogsActionModal::Reset {
                    full_hash,
                    short_hash,
                    mode,
                    ..
                }) = self.modal.take()
                {
                    return (
                        self.spawn_reset(working_dir, full_hash, short_hash, mode, lang),
                        None,
                    );
                }
                (Task::none(), None)
            }
            // --- Create Tag モーダル ---
            LogsActionMessage::TagNameChanged(s) => {
                if let Some(LogsActionModal::CreateTag { tag_name, .. }) = &mut self.modal {
                    // Git の参照名として不正な文字を除外する
                    *tag_name = filter_ascii_ref(&s);
                }
                (Task::none(), None)
            }
            LogsActionMessage::TagAnnotationChanged(s) => {
                if let Some(LogsActionModal::CreateTag { annotation, .. }) = &mut self.modal {
                    *annotation = s;
                }
                (Task::none(), None)
            }
            LogsActionMessage::TagPushToggled(v) => {
                if let Some(LogsActionModal::CreateTag { push_to_remote, .. }) = &mut self.modal {
                    *push_to_remote = v;
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmCreateTag => {
                if let Some(LogsActionModal::CreateTag {
                    full_hash,
                    tag_name,
                    annotation,
                    push_to_remote,
                    remote_name,
                    ..
                }) = self.modal.take()
                {
                    let name = tag_name.trim().to_string();
                    if !name.is_empty() {
                        return (
                            self.spawn_create_tag(
                                working_dir,
                                full_hash,
                                name,
                                annotation.trim().to_string(),
                                push_to_remote.then_some(remote_name).flatten(),
                                lang,
                            ),
                            None,
                        );
                    }
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmDeleteTagSingle => {
                if let Some(LogsActionModal::DeleteTagSingle { tag_name, .. }) = self.modal.take() {
                    return (self.spawn_delete_tag(working_dir, tag_name, lang), None);
                }
                (Task::none(), None)
            }
            LogsActionMessage::DeleteTagSelected(idx) => {
                if let Some(LogsActionModal::DeleteTagSelect { selected_idx, .. }) = &mut self.modal
                {
                    *selected_idx = idx;
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmDeleteTagSelect => {
                if let Some(LogsActionModal::DeleteTagSelect { tags, selected_idx }) =
                    self.modal.take()
                    && let Some(tag_name) = tags.get(selected_idx).cloned()
                {
                    return (self.spawn_delete_tag(working_dir, tag_name, lang), None);
                }
                (Task::none(), None)
            }
            LogsActionMessage::EditMessageAction(action) => {
                if let Some(LogsActionModal::EditMessage { message, .. }) = &mut self.modal {
                    message.perform(action);
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmEditMessage => {
                if let Some(LogsActionModal::EditMessage {
                    full_hash,
                    short_hash,
                    message,
                    ..
                }) = self.modal.take()
                {
                    let trimmed = message.text().trim().to_string();
                    if !trimmed.is_empty() {
                        return (
                            self.spawn_edit_message(
                                working_dir,
                                full_hash,
                                short_hash,
                                trimmed,
                                lang,
                            ),
                            None,
                        );
                    }
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmCherryPick => {
                if let Some(LogsActionModal::CherryPick {
                    commits_oldest_first,
                    ..
                }) = self.modal.take()
                {
                    return (
                        self.spawn_cherry_pick(working_dir, commits_oldest_first, lang),
                        None,
                    );
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmRestoreFiles => {
                if let Some(LogsActionModal::RestoreFiles {
                    newest_full_hash,
                    newest_short_hash,
                    paths,
                    ..
                }) = self.modal.take()
                {
                    return (
                        self.spawn_restore_files(
                            working_dir,
                            newest_full_hash,
                            newest_short_hash,
                            paths,
                            lang,
                        ),
                        None,
                    );
                }
                (Task::none(), None)
            }
            LogsActionMessage::CreateBranchNameChanged(s) => {
                if let Some(LogsActionModal::CreateBranch { branch_name, .. }) = &mut self.modal {
                    *branch_name = filter_ascii_ref(&s);
                }
                (Task::none(), None)
            }
            LogsActionMessage::CreateBranchSwitchToggled(v) => {
                if let Some(LogsActionModal::CreateBranch {
                    switch_after_create,
                    ..
                }) = &mut self.modal
                {
                    *switch_after_create = v;
                }
                (Task::none(), None)
            }
            LogsActionMessage::ConfirmCreateBranch => {
                if let Some(LogsActionModal::CreateBranch {
                    base_rev,
                    branch_name,
                    switch_after_create,
                    ..
                }) = self.modal.take()
                {
                    let name = branch_name.trim().to_string();
                    if !name.is_empty() {
                        return (
                            self.spawn_create_branch(
                                working_dir,
                                base_rev,
                                name,
                                switch_after_create,
                                lang,
                            ),
                            None,
                        );
                    }
                }
                (Task::none(), None)
            }
        }
    }

    /// `git revert` を非同期実行し、ステップ別結果モーダルを返します（コンフリクト停止時は結果モーダル上の `[Changes を開く]` ボタンから Changes 画面を起動）。
    fn spawn_revert(
        &mut self,
        working_dir: &Path,
        commits_newest_first: Vec<ActionCommitTarget>,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move { run_revert_sync(&wd, &commits_newest_first, lang) },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// `git reset` を非同期実行します。
    fn spawn_reset(
        &mut self,
        working_dir: &Path,
        full_hash: String,
        short_hash: String,
        mode: ResetMode,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                if let Err(e) = crate::git::validate::validate_revision_arg(&full_hash) {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::ResetResultTitle),
                        e.to_string(),
                        None,
                    ));
                }
                let cmd_desc = format!("git reset {} {full_hash}", mode.as_flag());
                let out = GitRepo::new(&wd)
                    .command(false)
                    .args(["reset", mode.as_flag(), &full_hash])
                    .output();
                match out {
                    Ok(o) if o.status.success() => {
                        let offer_changes = matches!(mode, ResetMode::Soft | ResetMode::Mixed);
                        LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                            tr(lang, TextKey::ResetResultTitle),
                            tr_reset_completed(lang, mode.as_flag(), &short_hash),
                            Some(format_command_output(&cmd_desc, &o)),
                            offer_changes,
                        ))
                    }
                    Ok(o) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::ResetResultTitle),
                        summarize_git_error(&o, "git reset"),
                        Some(format_command_output(&cmd_desc, &o)),
                    )),
                    Err(e) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::ResetResultTitle),
                        e.to_string(),
                        Some(format_command_spawn_error(&cmd_desc, &e)),
                    )),
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// `git cherry-pick -x` を非同期実行し、ステップ別結果モーダルを返します（コンフリクト停止時は結果モーダル上の `[Changes を開く]` ボタンから Changes 画面を起動）。
    fn spawn_cherry_pick(
        &mut self,
        working_dir: &Path,
        commits_oldest_first: Vec<ActionCommitTarget>,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move { run_cherry_pick_sync(&wd, &commits_oldest_first, lang) },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// ブランチ作成（`git switch -c` または `git branch`）を非同期実行します。
    fn spawn_create_branch(
        &mut self,
        working_dir: &Path,
        base_rev: String,
        branch_name: String,
        switch_after_create: bool,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                if crate::git::validate::validate_git_ref_name(&branch_name).is_err() {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateBranchResultTitle),
                        tr(lang, TextKey::InvalidRefName),
                        None,
                    ));
                }
                if let Err(conflict) = GitRepo::new(&wd).check_ref_name_conflict(
                    &branch_name,
                    RefTargetKind::Branch,
                    None,
                ) {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateBranchResultTitle),
                        tr_ref_conflict(lang, &conflict),
                        None,
                    ));
                }
                let mut cmd = GitRepo::new(&wd).command(false);
                let cmd_desc = if switch_after_create {
                    cmd.args(["switch", "-c", &branch_name, "--", &base_rev]);
                    format!("git switch -c {branch_name} -- {base_rev}")
                } else {
                    cmd.args(["branch", "--", &branch_name, &base_rev]);
                    format!("git branch -- {branch_name} {base_rev}")
                };
                match cmd.output() {
                    Ok(o) if o.status.success() => {
                        let result = ActionResultSummary::success(
                            tr(lang, TextKey::CreateBranchResultTitle),
                            tr_branch_created(lang, &branch_name, switch_after_create),
                            Some(format_command_output(&cmd_desc, &o)),
                            false,
                        );
                        if switch_after_create {
                            LogsActionOutcome::SwitchBranchAndRefresh {
                                branch: branch_name,
                                result,
                            }
                        } else {
                            LogsActionOutcome::RefreshWithResult(result)
                        }
                    }
                    Ok(o) => {
                        let stderr = String::from_utf8_lossy(&o.stderr);
                        let msg =
                            if switch_after_create && stderr.contains("would be overwritten by") {
                                tr(lang, TextKey::SwitchOverwriteLocalChanges).to_string()
                            } else {
                                summarize_git_error(
                                    &o,
                                    if switch_after_create {
                                        "git switch -c"
                                    } else {
                                        "git branch"
                                    },
                                )
                            };
                        LogsActionOutcome::ShowResult(ActionResultSummary::error(
                            tr(lang, TextKey::CreateBranchResultTitle),
                            msg,
                            Some(format_command_output(&cmd_desc, &o)),
                        ))
                    }
                    Err(e) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateBranchResultTitle),
                        e.to_string(),
                        Some(format_command_spawn_error(&cmd_desc, &e)),
                    )),
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// タグ作成（`git tag`）および必要に応じたリモート Push を非同期実行します。
    fn spawn_create_tag(
        &mut self,
        working_dir: &Path,
        full_hash: String,
        tag_name: String,
        annotation: String,
        push_remote: Option<String>,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                if let Err(e) = crate::git::validate::validate_git_ref_name(&tag_name) {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateTagResultTitle),
                        e.to_string(),
                        None,
                    ));
                }
                if let Err(conflict) =
                    GitRepo::new(&wd).check_ref_name_conflict(&tag_name, RefTargetKind::Tag, None)
                {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateTagResultTitle),
                        tr_ref_conflict(lang, &conflict),
                        None,
                    ));
                }
                let mut cmd = GitRepo::new(&wd).command(false);
                cmd.arg("tag");
                let cmd_desc = if !annotation.is_empty() {
                    cmd.args(["-a", "-m", &annotation, "--", &tag_name, &full_hash]);
                    format!("git tag -a -m ... -- {tag_name} {full_hash}")
                } else {
                    cmd.args(["--", &tag_name, &full_hash]);
                    format!("git tag -- {tag_name} {full_hash}")
                };
                match cmd.output() {
                    Ok(o) if o.status.success() => {
                        let tag_log = format_command_output(&cmd_desc, &o);
                        let Some(remote) = push_remote else {
                            return LogsActionOutcome::RefreshWithResult(
                                ActionResultSummary::success(
                                    tr(lang, TextKey::CreateTagResultTitle),
                                    tr_tag_created(lang, &tag_name, None),
                                    Some(tag_log),
                                    false,
                                ),
                            );
                        };
                        let push_fail = |detail: String| {
                            LogsActionOutcome::RefreshWithResult(ActionResultSummary {
                                status: ActionResultStatus::Partial,
                                title: tr(lang, TextKey::CreateTagResultTitle).to_string(),
                                summary_line: tr_tag_created_push_failed(lang, &tag_name, &remote),
                                steps: vec![
                                    ActionStepResult {
                                        id: String::new(),
                                        label: tr(lang, TextKey::StepCreateLocalTag).to_string(),
                                        status: ActionStepStatus::Succeeded,
                                    },
                                    ActionStepResult {
                                        id: remote.clone(),
                                        label: tr(lang, TextKey::StepPushTagToRemote).to_string(),
                                        status: ActionStepStatus::Failed,
                                    },
                                ],
                                detail_output: Some(detail),
                                offer_open_changes: false,
                            })
                        };
                        if let Err(e) = crate::git::validate::validate_remote_name(&remote) {
                            return push_fail(format!("{tag_log}\n\n{e}"));
                        }
                        let push_cmd_desc = format!("git push -- {remote} refs/tags/{tag_name}");
                        let push_out = GitRepo::new(&wd)
                            .command_with_askpass(false)
                            .args(["push", "--", &remote, &format!("refs/tags/{tag_name}")])
                            .output();
                        match push_out {
                            Ok(po) if po.status.success() => {
                                LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                                    tr(lang, TextKey::CreateTagResultTitle),
                                    tr_tag_created(lang, &tag_name, Some(&remote)),
                                    Some(format!(
                                        "{tag_log}\n\n{}",
                                        format_command_output(&push_cmd_desc, &po)
                                    )),
                                    false,
                                ))
                            }
                            Ok(po) => push_fail(format!(
                                "{tag_log}\n\n{}",
                                format_command_output(&push_cmd_desc, &po)
                            )),
                            Err(e) => push_fail(format!(
                                "{tag_log}\n\n{}",
                                format_command_spawn_error(&push_cmd_desc, &e)
                            )),
                        }
                    }
                    Ok(o) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateTagResultTitle),
                        summarize_git_error(&o, "git tag"),
                        Some(format_command_output(&cmd_desc, &o)),
                    )),
                    Err(e) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::CreateTagResultTitle),
                        e.to_string(),
                        Some(format_command_spawn_error(&cmd_desc, &e)),
                    )),
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// ローカルタグ削除（`git tag -d`）を非同期実行します。
    fn spawn_delete_tag(
        &mut self,
        working_dir: &Path,
        tag_name: String,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                let cmd_desc = format!("git tag -d -- {tag_name}");
                let out = GitRepo::new(&wd)
                    .command(false)
                    .args(["tag", "-d", "--", &tag_name])
                    .output();
                match out {
                    Ok(o) if o.status.success() => {
                        LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                            tr(lang, TextKey::DeleteTagResultTitle),
                            tr_tag_deleted(lang, &tag_name),
                            Some(format_command_output(&cmd_desc, &o)),
                            false,
                        ))
                    }
                    Ok(o) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::DeleteTagResultTitle),
                        summarize_git_error(&o, "git tag -d"),
                        Some(format_command_output(&cmd_desc, &o)),
                    )),
                    Err(e) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::DeleteTagResultTitle),
                        e.to_string(),
                        Some(format_command_spawn_error(&cmd_desc, &e)),
                    )),
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// 指定コミットから作業ツリーへファイルを復元（`git checkout <hash> -- <paths>`）し、結果モーダルを返します（Changes 画面は結果モーダル上の `[Changes を開く]` ボタンから起動）。
    fn spawn_restore_files(
        &mut self,
        working_dir: &Path,
        newest_full_hash: String,
        newest_short_hash: String,
        paths: Vec<String>,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                run_restore_files_sync(&wd, &newest_full_hash, &newest_short_hash, &paths, lang)
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// 一時ファイルへ新メッセージを書き出し、`run_edit_message_sync` を非同期実行します。
    fn spawn_edit_message(
        &mut self,
        working_dir: &Path,
        full_hash: String,
        short_hash: String,
        new_message: String,
        lang: Lang,
    ) -> Task<LogsActionMessage> {
        self.is_busy = true;
        let wd = working_dir.to_path_buf();
        Task::perform(
            async move {
                let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed) as usize;
                let tmp_path = crate::temp_files::edit_msg_temp_path(std::process::id(), seq);
                if let Some(tmp_dir) = tmp_path.parent()
                    && let Err(e) = std::fs::create_dir_all(tmp_dir)
                {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::EditMessageResultTitle),
                        e.to_string(),
                        None,
                    ));
                }
                if let Err(e) = std::fs::write(&tmp_path, new_message.as_bytes()) {
                    return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::EditMessageResultTitle),
                        e.to_string(),
                        None,
                    ));
                }
                let res = run_edit_message_sync(&wd, &full_hash, &tmp_path, lang);
                let _ = std::fs::remove_file(&tmp_path);
                match res {
                    Ok(detail) => {
                        LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                            tr(lang, TextKey::EditMessageResultTitle),
                            tr_edit_message_completed(lang, &short_hash),
                            Some(detail),
                            false,
                        ))
                    }
                    Err((summary, detail)) => {
                        LogsActionOutcome::ShowResult(ActionResultSummary::error(
                            tr(lang, TextKey::EditMessageResultTitle),
                            summary,
                            detail,
                        ))
                    }
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// 現在開いているモーダルがあれば `iced::Element` として返します。
    pub fn view_modal(&self, lang: Lang) -> Option<Element<'_, LogsActionMessage>> {
        self.modal.as_ref().map(|m| view::view_modal(m, lang))
    }
}
