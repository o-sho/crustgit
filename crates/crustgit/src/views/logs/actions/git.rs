//! Logs 画面アクションの同期 Git 実行・祖先判定・結果サマリー構築ロジック。

use std::path::Path;
use std::sync::atomic::AtomicU64;

use crate::git::output::{decode_git_output, format_git_command_error, sanitize_display_text};
use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::i18n::{
    Lang, TextKey, tr, tr_branch_created, tr_cherry_pick_conflict, tr_cherry_pick_failed,
    tr_cherry_pick_success, tr_ref_conflict, tr_reset_completed, tr_restore_completed,
    tr_revert_conflict, tr_revert_failed, tr_revert_success, tr_tag_created,
    tr_tag_created_push_failed, tr_tag_deleted,
};

use super::super::data::CommitEntry;
use super::types::{
    ActionCommitTarget, ActionResultStatus, ActionResultSummary, ActionStepResult,
    ActionStepStatus, LogsActionOutcome, ResetMode,
};

pub(in crate::views::logs) static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// `Revert` 用にコミットを新しい順（降順）に並べ替えます。
///
/// `selected_oldest_to_newest` は古い順（昇順）で渡されるため、逆順にして返します。
#[cfg(test)]
pub fn order_commits_for_revert(selected_oldest_to_newest: &[&CommitEntry]) -> Vec<String> {
    selected_oldest_to_newest
        .iter()
        .rev()
        .map(|c| c.full_hash.clone())
        .collect()
}

/// `Cherry-pick` 用にコミットを古い順（昇順・時系列順）に並べ替えます。
#[cfg(test)]
pub fn order_commits_for_cherry_pick(selected_oldest_to_newest: &[&CommitEntry]) -> Vec<String> {
    selected_oldest_to_newest
        .iter()
        .map(|c| c.full_hash.clone())
        .collect()
}

/// 実行バイナリパスを Git for Windows (`sh.exe`) 向けに `/` 区切り＋シングルクォート囲みへ正規化します。
pub fn normalize_exe_for_git_sh(exe: &Path) -> String {
    let forward = exe.to_string_lossy().replace('\\', "/");
    let escaped = forward.replace('\'', "'\\''");
    format!("'{escaped}'")
}

/// 指定コミットがリモート追跡ブランチへ Push 済みかを判定します。
pub(super) fn is_pushed_to_remote(working_dir: &Path, full_hash: &str) -> bool {
    if crate::git::validate::validate_revision_arg(full_hash).is_err() {
        return false;
    }
    GitRepo::new(working_dir)
        .command(false)
        .args(["branch", "-r", &format!("--contains={full_hash}")])
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

/// 指定コミットが `descendant` の祖先かどうかを判定します。
fn is_ancestor_of(working_dir: &Path, ancestor: &str, descendant: &str) -> bool {
    GitRepo::new(working_dir)
        .command(false)
        .args(["merge-base", "--is-ancestor", "--", ancestor, descendant])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 指定コミットが現在の `HEAD` の祖先かどうかを判定します。
pub fn is_ancestor_of_head(working_dir: &Path, full_hash: &str) -> bool {
    is_ancestor_of(working_dir, full_hash, "HEAD")
}

/// `ancestor` が `descendant` の第 1 親履歴（本線）上にあるかを判定します。
///
/// 呼び出し元で `ancestor` が `descendant` の祖先（かつ `ancestor != descendant`）であることを
/// 確認した上で呼び出してください。
fn is_first_parent_ancestor(working_dir: &Path, ancestor: &str, descendant: &str) -> bool {
    let range = format!("{ancestor}..{descendant}");
    let rev_list_out = match GitRepo::new(working_dir)
        .command(false)
        .args(["rev-list", "--first-parent", "--format=%P", &range])
        .output()
    {
        Ok(o) if o.status.success() => o,
        _ => return false,
    };
    let stdout = String::from_utf8_lossy(&rev_list_out.stdout);
    let Some(last_parents_line) = stdout.lines().last() else {
        return false;
    };
    let first_parent = last_parents_line.split_whitespace().next().unwrap_or("");
    first_parent == ancestor
}

/// 現在の `HEAD` のフルハッシュを取得します。
fn resolve_head_hash(working_dir: &Path) -> Option<String> {
    let head_out = GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .ok()?;
    if !head_out.status.success() {
        return None;
    }
    let hash = String::from_utf8_lossy(&head_out.stdout).trim().to_string();
    (!hash.is_empty()).then_some(hash)
}

/// 指定コミットが現在の `HEAD` と第 1 親履歴（本線）上で直線的に繋がっているかを判定します。
///
/// 以下のいずれかを満たす場合に `true` を返します：
/// - `full_hash` が現在の `HEAD` 自身である
/// - `full_hash` が `HEAD` の第 1 親履歴上の祖先である（過去方向への Reset）
/// - `HEAD` が `full_hash` の第 1 親履歴上の祖先である（分岐していない前方コミットへの Reset）
#[cfg(test)]
pub fn is_on_head_first_parent(working_dir: &Path, full_hash: &str) -> bool {
    let Some(head_hash) = resolve_head_hash(working_dir) else {
        return false;
    };
    if head_hash == full_hash {
        return true;
    }

    // 1. 過去方向: full_hash が HEAD の第 1 親祖先か
    if is_ancestor_of(working_dir, full_hash, &head_hash) {
        return is_first_parent_ancestor(working_dir, full_hash, &head_hash);
    }

    // 2. 未来方向: HEAD が full_hash の第 1 親祖先か（歴史が分岐していない前方コミット）
    if is_ancestor_of(working_dir, &head_hash, full_hash) {
        return is_first_parent_ancestor(working_dir, &head_hash, full_hash);
    }

    false
}

/// 指定されたコミットハッシュ列に対する祖先・第1親本線判定を計算します（バックグラウンド実行用）。
///
/// 戻り値は `(all_ancestors, any_ancestor, single_on_first_parent)` です。
pub fn compute_ancestor_cache(working_dir: &Path, key: &[String]) -> (bool, bool, bool) {
    if key.is_empty() {
        return (false, true, false);
    }
    let Some(head_hash) = resolve_head_hash(working_dir) else {
        return (false, true, false);
    };
    if key.len() == 1 {
        let single_hash = &key[0];
        if head_hash == *single_hash {
            return (true, true, true);
        }
        if is_ancestor_of(working_dir, single_hash, &head_hash) {
            let on_first_parent = is_first_parent_ancestor(working_dir, single_hash, &head_hash);
            return (true, true, on_first_parent);
        }
        let on_forward_first_parent = is_ancestor_of(working_dir, &head_hash, single_hash)
            && is_first_parent_ancestor(working_dir, &head_hash, single_hash);
        return (false, false, on_forward_first_parent);
    }

    let mut all_ancestors = true;
    let mut any_ancestor = false;
    for h in key {
        let is_anc = is_ancestor_of_head(working_dir, h);
        all_ancestors &= is_anc;
        any_ancestor |= is_anc;
    }
    (all_ancestors, any_ancestor, false)
}

/// 実行コマンド文字列と `std::process::Output` から詳細出力ログを整形します。
pub(in crate::views::logs) fn format_command_output(
    command_line: &str,
    output: &std::process::Output,
) -> String {
    let mut parts = vec![format!("> {command_line}")];
    let stdout = decode_git_output(&output.stdout);
    if !stdout.trim().is_empty() {
        parts.push(stdout.trim_end().to_string());
    }
    let stderr = decode_git_output(&output.stderr);
    if !stderr.trim().is_empty() {
        parts.push(stderr.trim_end().to_string());
    }
    sanitize_display_text(&parts.join("\n"))
}

/// 実行コマンド文字列と起動エラーから詳細出力ログを整形します。
fn format_command_spawn_error(command_line: &str, err: &std::io::Error) -> String {
    sanitize_display_text(&format!("> {command_line}\n{err}"))
}

/// Git コマンド失敗出力からサマリー表示用の短い要約（先頭の非空行）を抽出します。
fn summarize_git_error(output: &std::process::Output, context: &str) -> String {
    let full = format_git_command_error(output, context);
    full.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(full.as_str())
        .to_string()
}

/// 逐次実行系アクション（Revert / Cherry-pick）の種別仕様。
#[derive(Debug, Clone, Copy)]
enum SequencerActionKind {
    Revert,
    CherryPick,
}

impl SequencerActionKind {
    fn subcommand(self) -> &'static str {
        match self {
            SequencerActionKind::Revert => "revert",
            SequencerActionKind::CherryPick => "cherry-pick",
        }
    }

    fn head_file(self) -> &'static str {
        match self {
            SequencerActionKind::Revert => "REVERT_HEAD",
            SequencerActionKind::CherryPick => "CHERRY_PICK_HEAD",
        }
    }

    fn result_title(self, lang: Lang) -> &'static str {
        match self {
            SequencerActionKind::Revert => tr(lang, TextKey::RevertResultTitle),
            SequencerActionKind::CherryPick => tr(lang, TextKey::CherryPickResultTitle),
        }
    }

    fn success_summary(self, lang: Lang, total: usize) -> String {
        match self {
            SequencerActionKind::Revert => tr_revert_success(lang, total),
            SequencerActionKind::CherryPick => tr_cherry_pick_success(lang, total),
        }
    }

    fn conflict_summary(self, lang: Lang, applied: usize, total: usize, pending: usize) -> String {
        match self {
            SequencerActionKind::Revert => tr_revert_conflict(lang, applied, total, pending),
            SequencerActionKind::CherryPick => {
                tr_cherry_pick_conflict(lang, applied, total, pending)
            }
        }
    }

    fn failed_summary(self, lang: Lang, applied: usize, total: usize, pending: usize) -> String {
        match self {
            SequencerActionKind::Revert => tr_revert_failed(lang, applied, total, pending),
            SequencerActionKind::CherryPick => tr_cherry_pick_failed(lang, applied, total, pending),
        }
    }

    fn configure_command(
        self,
        cmd: &mut std::process::Command,
        target: &ActionCommitTarget,
    ) -> String {
        match self {
            SequencerActionKind::Revert => {
                cmd.args(["revert", "--no-edit"]);
                let mut desc = String::from("git revert --no-edit");
                if target.is_merge {
                    cmd.args(["-m", "1"]);
                    desc.push_str(" -m 1");
                }
                cmd.args(["--", &target.full_hash]);
                desc.push_str(&format!(" -- {}", target.full_hash));
                desc
            }
            SequencerActionKind::CherryPick => {
                cmd.args(["cherry-pick", "-x", "--", &target.full_hash]);
                format!("git cherry-pick -x -- {}", target.full_hash)
            }
        }
    }
}

/// 逐次実行アクション途中停止時の結果構築コンテキスト。
struct SequencerAbortContext<'a> {
    kind: SequencerActionKind,
    targets: &'a [ActionCommitTarget],
    failed_idx: usize,
    applied: usize,
    is_conflict: bool,
    steps: Vec<ActionStepResult>,
    detail_output: String,
    lang: Lang,
}

/// Revert / Cherry-pick 途中停止時のステップ別結果一覧と `(total, pending)` を構築します。
fn build_abort_steps(
    targets: &[ActionCommitTarget],
    failed_idx: usize,
    is_conflict: bool,
    mut steps: Vec<ActionStepResult>,
) -> (Vec<ActionStepResult>, usize, usize) {
    let total = targets.len();
    let cur = &targets[failed_idx];
    steps.push(ActionStepResult {
        id: cur.short_hash.clone(),
        label: cur.subject.clone(),
        status: if is_conflict {
            ActionStepStatus::Conflict
        } else {
            ActionStepStatus::Failed
        },
    });
    for rem in &targets[failed_idx + 1..] {
        steps.push(ActionStepResult {
            id: rem.short_hash.clone(),
            label: rem.subject.clone(),
            status: ActionStepStatus::Pending,
        });
    }
    let pending = total.saturating_sub(failed_idx + 1);
    (steps, total, pending)
}

/// 逐次実行アクション途中停止（コンフリクトまたはエラー）時の結果サマリーを構築します。
fn build_sequencer_abort_outcome(ctx: SequencerAbortContext<'_>) -> LogsActionOutcome {
    let (steps, total, pending) =
        build_abort_steps(ctx.targets, ctx.failed_idx, ctx.is_conflict, ctx.steps);
    let (status, summary_line) = if ctx.is_conflict {
        (
            ActionResultStatus::Conflict,
            ctx.kind
                .conflict_summary(ctx.lang, ctx.applied, total, pending),
        )
    } else {
        (
            ActionResultStatus::Failed,
            ctx.kind
                .failed_summary(ctx.lang, ctx.applied, total, pending),
        )
    };
    LogsActionOutcome::RefreshWithResult(ActionResultSummary {
        status,
        title: ctx.kind.result_title(ctx.lang).to_string(),
        summary_line,
        steps,
        detail_output: Some(ctx.detail_output),
        offer_open_changes: ctx.is_conflict,
    })
}

/// 逐次実行アクション全件成功時の結果サマリーを構築します。
fn build_sequencer_success_outcome(
    kind: SequencerActionKind,
    total: usize,
    steps: Vec<ActionStepResult>,
    detail_output: String,
    lang: Lang,
) -> LogsActionOutcome {
    let summary = if total == 1 {
        ActionResultSummary::success(
            kind.result_title(lang),
            kind.success_summary(lang, total),
            Some(detail_output),
            false,
        )
    } else {
        ActionResultSummary {
            status: ActionResultStatus::Success,
            title: kind.result_title(lang).to_string(),
            summary_line: kind.success_summary(lang, total),
            steps,
            detail_output: Some(detail_output),
            offer_open_changes: false,
        }
    };
    LogsActionOutcome::RefreshWithResult(summary)
}

/// Revert / Cherry-pick を 1 コミットずつ順次実行し、ステップ別の結果サマリーを返します。
fn run_sequencer_sync(
    working_dir: &Path,
    kind: SequencerActionKind,
    targets: &[ActionCommitTarget],
    lang: Lang,
) -> LogsActionOutcome {
    let total = targets.len();
    let mut steps: Vec<ActionStepResult> = Vec::with_capacity(total);
    let mut log_chunks: Vec<String> = Vec::new();
    let mut applied = 0usize;

    for (idx, target) in targets.iter().enumerate() {
        let mut cmd = GitRepo::new(working_dir).command(false);
        let cmd_desc = kind.configure_command(&mut cmd, target);

        match cmd.output() {
            Ok(o) if o.status.success() => {
                applied += 1;
                log_chunks.push(format_command_output(&cmd_desc, &o));
                steps.push(ActionStepResult {
                    id: target.short_hash.clone(),
                    label: target.subject.clone(),
                    status: ActionStepStatus::Succeeded,
                });
            }
            Ok(o) => {
                let repo = GitRepo::new(working_dir);
                let has_head = repo
                    .git_dir()
                    .is_some_and(|d| d.join(kind.head_file()).exists());
                let is_conflict = has_head && repo.has_unmerged_files();
                log_chunks.push(format_command_output(&cmd_desc, &o));
                // 空コミット停止等の非コンフリクト停止で REVERT_HEAD / CHERRY_PICK_HEAD が残留した場合は自動クリーンアップする
                if has_head && !is_conflict {
                    let _ = repo
                        .command(false)
                        .args([kind.subcommand(), "--abort"])
                        .output();
                }
                return build_sequencer_abort_outcome(SequencerAbortContext {
                    kind,
                    targets,
                    failed_idx: idx,
                    applied,
                    is_conflict,
                    steps,
                    detail_output: log_chunks.join("\n\n"),
                    lang,
                });
            }
            Err(e) => {
                log_chunks.push(format_command_spawn_error(&cmd_desc, &e));
                return build_sequencer_abort_outcome(SequencerAbortContext {
                    kind,
                    targets,
                    failed_idx: idx,
                    applied,
                    is_conflict: false,
                    steps,
                    detail_output: log_chunks.join("\n\n"),
                    lang,
                });
            }
        }
    }

    build_sequencer_success_outcome(kind, total, steps, log_chunks.join("\n\n"), lang)
}

/// `git revert` を 1 コミットずつ順次実行し、ステップ別の結果サマリーを返します。
pub(in crate::views::logs) fn run_revert_sync(
    working_dir: &Path,
    commits_newest_first: &[ActionCommitTarget],
    lang: Lang,
) -> LogsActionOutcome {
    run_sequencer_sync(
        working_dir,
        SequencerActionKind::Revert,
        commits_newest_first,
        lang,
    )
}

/// `git cherry-pick -x` を 1 コミットずつ順次実行し、ステップ別の結果サマリーを返します。
pub(in crate::views::logs) fn run_cherry_pick_sync(
    working_dir: &Path,
    commits_oldest_first: &[ActionCommitTarget],
    lang: Lang,
) -> LogsActionOutcome {
    run_sequencer_sync(
        working_dir,
        SequencerActionKind::CherryPick,
        commits_oldest_first,
        lang,
    )
}

/// `git reset` を同期実行し、結果サマリーを返します。
pub(in crate::views::logs) fn run_reset_sync(
    working_dir: &Path,
    full_hash: &str,
    short_hash: &str,
    mode: ResetMode,
    lang: Lang,
) -> LogsActionOutcome {
    if let Err(e) = crate::git::validate::validate_revision_arg(full_hash) {
        return LogsActionOutcome::ShowResult(ActionResultSummary::error(
            tr(lang, TextKey::ResetResultTitle),
            e.to_string(),
            None,
        ));
    }
    let cmd_desc = format!("git reset {} {full_hash}", mode.as_flag());
    let out = GitRepo::new(working_dir)
        .command(false)
        .args(["reset", mode.as_flag(), full_hash])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let offer_changes = matches!(mode, ResetMode::Soft | ResetMode::Mixed);
            LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                tr(lang, TextKey::ResetResultTitle),
                tr_reset_completed(lang, mode.as_flag(), short_hash),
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
}

/// ブランチ作成（`git switch -c` または `git branch`）を同期実行し、結果サマリーを返します。
pub(in crate::views::logs) fn run_create_branch_sync(
    working_dir: &Path,
    base_rev: &str,
    branch_name: &str,
    switch_after_create: bool,
    lang: Lang,
) -> LogsActionOutcome {
    if crate::git::validate::validate_git_ref_name(branch_name).is_err() {
        return LogsActionOutcome::ShowResult(ActionResultSummary::error(
            tr(lang, TextKey::CreateBranchResultTitle),
            tr(lang, TextKey::InvalidRefName),
            None,
        ));
    }
    if let Err(conflict) =
        GitRepo::new(working_dir).check_ref_name_conflict(branch_name, RefTargetKind::Branch, None)
    {
        return LogsActionOutcome::ShowResult(ActionResultSummary::error(
            tr(lang, TextKey::CreateBranchResultTitle),
            tr_ref_conflict(lang, &conflict),
            None,
        ));
    }
    let mut cmd = GitRepo::new(working_dir).command(false);
    let cmd_desc = if switch_after_create {
        cmd.args(["switch", "-c", branch_name, "--", base_rev]);
        format!("git switch -c {branch_name} -- {base_rev}")
    } else {
        cmd.args(["branch", "--", branch_name, base_rev]);
        format!("git branch -- {branch_name} {base_rev}")
    };
    match cmd.output() {
        Ok(o) if o.status.success() => {
            let result = ActionResultSummary::success(
                tr(lang, TextKey::CreateBranchResultTitle),
                tr_branch_created(lang, branch_name, switch_after_create),
                Some(format_command_output(&cmd_desc, &o)),
                false,
            );
            if switch_after_create {
                LogsActionOutcome::SwitchBranchAndRefresh {
                    branch: branch_name.to_string(),
                    result,
                }
            } else {
                LogsActionOutcome::RefreshWithResult(result)
            }
        }
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            let msg = if switch_after_create && stderr.contains("would be overwritten by") {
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
}

/// タグ作成（`git tag`）および必要に応じたリモート Push を同期実行し、結果サマリーを返します。
pub(in crate::views::logs) fn run_create_tag_sync(
    working_dir: &Path,
    full_hash: &str,
    tag_name: &str,
    annotation: &str,
    push_remote: Option<&str>,
    lang: Lang,
) -> LogsActionOutcome {
    if let Err(e) = crate::git::validate::validate_git_ref_name(tag_name) {
        return LogsActionOutcome::ShowResult(ActionResultSummary::error(
            tr(lang, TextKey::CreateTagResultTitle),
            e.to_string(),
            None,
        ));
    }
    if let Err(conflict) =
        GitRepo::new(working_dir).check_ref_name_conflict(tag_name, RefTargetKind::Tag, None)
    {
        return LogsActionOutcome::ShowResult(ActionResultSummary::error(
            tr(lang, TextKey::CreateTagResultTitle),
            tr_ref_conflict(lang, &conflict),
            None,
        ));
    }
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.arg("tag");
    let cmd_desc = if !annotation.is_empty() {
        cmd.args(["-a", "-m", annotation, "--", tag_name, full_hash]);
        format!("git tag -a -m ... -- {tag_name} {full_hash}")
    } else {
        cmd.args(["--", tag_name, full_hash]);
        format!("git tag -- {tag_name} {full_hash}")
    };
    match cmd.output() {
        Ok(o) if o.status.success() => {
            let tag_log = format_command_output(&cmd_desc, &o);
            let Some(remote) = push_remote else {
                return LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                    tr(lang, TextKey::CreateTagResultTitle),
                    tr_tag_created(lang, tag_name, None),
                    Some(tag_log),
                    false,
                ));
            };
            let push_fail = |detail: String| {
                LogsActionOutcome::RefreshWithResult(ActionResultSummary {
                    status: ActionResultStatus::Partial,
                    title: tr(lang, TextKey::CreateTagResultTitle).to_string(),
                    summary_line: tr_tag_created_push_failed(lang, tag_name, remote),
                    steps: vec![
                        ActionStepResult {
                            id: String::new(),
                            label: tr(lang, TextKey::StepCreateLocalTag).to_string(),
                            status: ActionStepStatus::Succeeded,
                        },
                        ActionStepResult {
                            id: remote.to_string(),
                            label: tr(lang, TextKey::StepPushTagToRemote).to_string(),
                            status: ActionStepStatus::Failed,
                        },
                    ],
                    detail_output: Some(detail),
                    offer_open_changes: false,
                })
            };
            if let Err(e) = crate::git::validate::validate_remote_name(remote) {
                return push_fail(format!("{tag_log}\n\n{e}"));
            }
            let push_cmd_desc = format!("git push -- {remote} refs/tags/{tag_name}");
            let push_out = GitRepo::new(working_dir)
                .command_with_askpass(false)
                .args(["push", "--", remote, &format!("refs/tags/{tag_name}")])
                .output();
            match push_out {
                Ok(po) if po.status.success() => {
                    LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                        tr(lang, TextKey::CreateTagResultTitle),
                        tr_tag_created(lang, tag_name, Some(remote)),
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
}

/// ローカルタグ削除（`git tag -d`）を同期実行し、結果サマリーを返します。
pub(in crate::views::logs) fn run_delete_tag_sync(
    working_dir: &Path,
    tag_name: &str,
    lang: Lang,
) -> LogsActionOutcome {
    let cmd_desc = format!("git tag -d -- {tag_name}");
    let out = GitRepo::new(working_dir)
        .command(false)
        .args(["tag", "-d", "--", tag_name])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                tr(lang, TextKey::DeleteTagResultTitle),
                tr_tag_deleted(lang, tag_name),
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
}

/// 指定コミットから作業ツリーへファイルをチャンク分割しつつ復元します（`git checkout <hash> -- <paths>`）。
pub(in crate::views::logs) fn run_restore_files_sync(
    working_dir: &Path,
    newest_full_hash: &str,
    newest_short_hash: &str,
    paths: &[String],
    lang: Lang,
) -> LogsActionOutcome {
    let count = paths.len();
    let chunks = crate::git::command::build_chunked_git_commands(
        &["checkout", newest_full_hash, "--"],
        paths,
    );
    let single_chunk = chunks.len() <= 1;
    let mut log_chunks: Vec<String> = Vec::with_capacity(chunks.len());

    for chunk in &chunks {
        let chunk_files = chunk.len() - 3;
        let cmd_desc = if single_chunk {
            format!("git checkout {newest_full_hash} -- <{count} file(s)>")
        } else {
            format!("git checkout {newest_full_hash} -- <{chunk_files} file(s)>")
        };
        match GitRepo::new(working_dir)
            .command(false)
            .args(chunk)
            .output()
        {
            Ok(o) if o.status.success() => {
                log_chunks.push(format_command_output(&cmd_desc, &o));
            }
            Ok(o) => {
                log_chunks.push(format_command_output(&cmd_desc, &o));
                return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                    tr(lang, TextKey::RestoreFilesResultTitle),
                    summarize_git_error(&o, "git checkout"),
                    Some(log_chunks.join("\n\n")),
                ));
            }
            Err(e) => {
                log_chunks.push(format_command_spawn_error(&cmd_desc, &e));
                return LogsActionOutcome::ShowResult(ActionResultSummary::error(
                    tr(lang, TextKey::RestoreFilesResultTitle),
                    e.to_string(),
                    Some(log_chunks.join("\n\n")),
                ));
            }
        }
    }

    LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
        tr(lang, TextKey::RestoreFilesResultTitle),
        tr_restore_completed(lang, count, newest_short_hash),
        Some(log_chunks.join("\n\n")),
        true,
    ))
}

/// `crustgit.exe changes <working_dir>` を別プロセスで起動します。
pub(in crate::views::logs) fn spawn_changes_window(working_dir: &Path) -> Result<(), String> {
    let args: [std::ffi::OsString; 2] = ["changes".into(), working_dir.as_os_str().to_os_string()];
    crate::process::spawn_self_detached(&args, None)
}

/// `Edit Message` の同期実行本体（`HEAD` なら `--amend`、過去コミットなら `rebase -i`）。
pub(in crate::views::logs) fn run_edit_message_sync(
    working_dir: &Path,
    full_hash: &str,
    tmp_msg_path: &Path,
    lang: Lang,
) -> Result<String, (String, Option<String>)> {
    // 1. 現在の HEAD ハッシュを取得し、対象が HEAD 自身なら `commit --amend` で即座に更新する
    if resolve_head_hash(working_dir).as_deref() == Some(full_hash) {
        let cmd_desc = "git commit --amend --only -F <msg>";
        let out = GitRepo::new(working_dir)
            .command(false)
            .args(["commit", "--amend", "--only", "-F"])
            .arg(tmp_msg_path)
            .output()
            .map_err(|e| {
                (
                    e.to_string(),
                    Some(format_command_spawn_error(cmd_desc, &e)),
                )
            })?;
        if !out.status.success() {
            return Err((
                summarize_git_error(&out, "git commit --amend"),
                Some(format_command_output(cmd_desc, &out)),
            ));
        }
        return Ok(format_command_output(cmd_desc, &out));
    }

    // 過去コミット編集時は未コミット変更があると rebase -i が失敗するため事前ブロックする
    let status_cmd_desc = "git --no-optional-locks status --porcelain --untracked-files=no";
    let status_out = GitRepo::new(working_dir)
        .command(false)
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ])
        .output()
        .map_err(|e| {
            (
                e.to_string(),
                Some(format_command_spawn_error(status_cmd_desc, &e)),
            )
        })?;
    if !status_out.status.success() {
        return Err((
            summarize_git_error(&status_out, "git status"),
            Some(format_command_output(status_cmd_desc, &status_out)),
        ));
    }
    if !String::from_utf8_lossy(&status_out.stdout)
        .trim()
        .is_empty()
    {
        return Err((
            tr(lang, TextKey::EditMessageUncommittedBlocked).to_string(),
            None,
        ));
    }

    // 対象範囲にマージコミットが含まれる場合は履歴破壊を防ぐためブロックする
    let merges_cmd_desc = format!("git rev-list --merges {full_hash}..HEAD");
    let merges_out = GitRepo::new(working_dir)
        .command(false)
        .args(["rev-list", "--merges", &format!("{full_hash}..HEAD")])
        .output()
        .map_err(|e| {
            (
                e.to_string(),
                Some(format_command_spawn_error(&merges_cmd_desc, &e)),
            )
        })?;
    if !merges_out.status.success() {
        return Err((
            summarize_git_error(&merges_out, "git rev-list --merges"),
            Some(format_command_output(&merges_cmd_desc, &merges_out)),
        ));
    }
    if !String::from_utf8_lossy(&merges_out.stdout)
        .trim()
        .is_empty()
    {
        return Err((
            tr(lang, TextKey::EditMessageMergeCommitBlocked).to_string(),
            None,
        ));
    }

    let exe = std::env::current_exe().map_err(|e| (e.to_string(), None))?;
    let exe_quoted = normalize_exe_for_git_sh(&exe);

    let has_parent = GitRepo::new(working_dir)
        .command(false)
        .args(["rev-parse", "--verify", &format!("{full_hash}^")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.env("CRUSTGIT_EDIT_MSG_FILE", tmp_msg_path);
    cmd.env(
        "GIT_SEQUENCE_EDITOR",
        format!("{exe_quoted} --internal-reword-todo"),
    );
    cmd.env("GIT_EDITOR", format!("{exe_quoted} --internal-apply-msg"));
    let cmd_desc = if has_parent {
        cmd.args(["rebase", "-i", &format!("{full_hash}^")]);
        format!("git rebase -i {full_hash}^")
    } else {
        cmd.args(["rebase", "-i", "--root"]);
        "git rebase -i --root".to_string()
    };

    let out = cmd.output().map_err(|e| {
        (
            e.to_string(),
            Some(format_command_spawn_error(&cmd_desc, &e)),
        )
    })?;
    if !out.status.success() {
        // フック等で失敗し rebase-merge が残留した場合は自動でロールバックする
        let has_rebase_merge = GitRepo::new(working_dir)
            .git_dir()
            .map(|d| d.join("rebase-merge").exists())
            .unwrap_or(false);
        if has_rebase_merge {
            let _ = GitRepo::new(working_dir)
                .command(false)
                .args(["rebase", "--abort"])
                .output();
        }
        return Err((
            summarize_git_error(&out, "git rebase -i"),
            Some(format_command_output(&cmd_desc, &out)),
        ));
    }

    Ok(format_command_output(&cmd_desc, &out))
}

/// 対象コミットの作成者が現在の Git ユーザーと異なる場合、表示用の作成者名を返します。
pub(super) fn check_other_author(working_dir: &Path, commit: &CommitEntry) -> Option<String> {
    let git_email = GitRepo::new(working_dir)
        .command(false)
        .args(["config", "user.email"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if !git_email.is_empty() && !commit.author_email.is_empty() {
        if git_email.eq_ignore_ascii_case(&commit.author_email) {
            return None;
        }
        return Some(format!("{} <{}>", commit.author_name, commit.author_email));
    }

    let git_name = GitRepo::new(working_dir)
        .command(false)
        .args(["config", "user.name"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if !git_name.is_empty() && git_name != commit.author_name {
        return Some(commit.author_name.clone());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(short: &str, subject: &str) -> ActionCommitTarget {
        ActionCommitTarget {
            full_hash: format!("{short}000000000000000000000000000000000"),
            short_hash: short.to_string(),
            subject: subject.to_string(),
            is_merge: false,
        }
    }

    #[test]
    fn test_build_sequencer_abort_outcome_conflict() {
        let targets = vec![
            target("aaa1111", "first"),
            target("bbb2222", "second"),
            target("ccc3333", "third"),
        ];
        let steps = vec![ActionStepResult {
            id: "aaa1111".to_string(),
            label: "first".to_string(),
            status: ActionStepStatus::Succeeded,
        }];
        let outcome = build_sequencer_abort_outcome(SequencerAbortContext {
            kind: SequencerActionKind::Revert,
            targets: &targets,
            failed_idx: 1,
            applied: 1,
            is_conflict: true,
            steps,
            detail_output: "detail".to_string(),
            lang: Lang::En,
        });
        let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
            panic!("expected RefreshWithResult");
        };
        assert_eq!(summary.status, ActionResultStatus::Conflict);
        assert!(summary.offer_open_changes);
        assert_eq!(summary.steps.len(), 3);
        assert_eq!(summary.steps[0].status, ActionStepStatus::Succeeded);
        assert_eq!(summary.steps[1].status, ActionStepStatus::Conflict);
        assert_eq!(summary.steps[2].status, ActionStepStatus::Pending);
    }

    #[test]
    fn test_build_sequencer_abort_outcome_failed() {
        let targets = vec![target("aaa1111", "first"), target("bbb2222", "second")];
        let outcome = build_sequencer_abort_outcome(SequencerAbortContext {
            kind: SequencerActionKind::CherryPick,
            targets: &targets,
            failed_idx: 0,
            applied: 0,
            is_conflict: false,
            steps: Vec::new(),
            detail_output: "err".to_string(),
            lang: Lang::En,
        });
        let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
            panic!("expected RefreshWithResult");
        };
        assert_eq!(summary.status, ActionResultStatus::Failed);
        assert!(!summary.offer_open_changes);
        assert_eq!(summary.steps.len(), 2);
        assert_eq!(summary.steps[0].status, ActionStepStatus::Failed);
        assert_eq!(summary.steps[1].status, ActionStepStatus::Pending);
    }

    #[test]
    fn test_build_sequencer_success_outcome_single_and_multi() {
        let single = build_sequencer_success_outcome(
            SequencerActionKind::Revert,
            1,
            vec![ActionStepResult {
                id: "aaa1111".to_string(),
                label: "first".to_string(),
                status: ActionStepStatus::Succeeded,
            }],
            "log".to_string(),
            Lang::En,
        );
        let LogsActionOutcome::RefreshWithResult(single_summary) = single else {
            panic!("expected RefreshWithResult");
        };
        assert_eq!(single_summary.status, ActionResultStatus::Success);
        assert!(single_summary.steps.is_empty());

        let multi = build_sequencer_success_outcome(
            SequencerActionKind::CherryPick,
            2,
            vec![
                ActionStepResult {
                    id: "aaa1111".to_string(),
                    label: "first".to_string(),
                    status: ActionStepStatus::Succeeded,
                },
                ActionStepResult {
                    id: "bbb2222".to_string(),
                    label: "second".to_string(),
                    status: ActionStepStatus::Succeeded,
                },
            ],
            "log".to_string(),
            Lang::En,
        );
        let LogsActionOutcome::RefreshWithResult(multi_summary) = multi else {
            panic!("expected RefreshWithResult");
        };
        assert_eq!(multi_summary.status, ActionResultStatus::Success);
        assert_eq!(multi_summary.steps.len(), 2);
    }

    #[test]
    fn test_run_edit_message_sync_returns_error_on_rev_list_failure() {
        let dir = crate::test_support::TestTempDir::new("crustgit_edit_msg_rev_list_fail");
        let run = |args: &[&str]| {
            let out = GitRepo::new(&dir)
                .command(false)
                .args(args)
                .output()
                .expect("git command failed");
            assert!(out.status.success(), "git {:?} failed", args);
        };
        run(&["init"]);
        run(&["config", "user.name", "Test User"]);
        run(&["config", "user.email", "test@example.com"]);
        std::fs::write(dir.join("a.txt"), "hello").unwrap();
        run(&["add", "a.txt"]);
        run(&["commit", "-m", "initial"]);

        let msg_path = dir.join("msg.txt");
        std::fs::write(&msg_path, "updated").unwrap();

        let err = run_edit_message_sync(
            &dir,
            "0000000000000000000000000000000000000000",
            &msg_path,
            Lang::En,
        )
        .expect_err("expected error when rev-list --merges fails");
        assert!(!err.0.is_empty());
        assert!(err.1.is_some());
    }
}
