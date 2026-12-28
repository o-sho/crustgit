//! Logs 画面用履歴改変・ファイル復元アクションおよび確認・編集モーダルモジュール。
//!
//! `Revert`, `Reset`, `Create Tag`, `Delete Tag`, `Edit Message`, `Cherry-pick`,
//! `Restore to this commit` の UI モーダル状態管理と非同期 Git 実行を担当します。

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use iced::widget::{
    button, checkbox, column, container, radio, row, scrollable, space, text,
    text_editor, text_input, Column,
};
use iced::{Alignment, Element, Length, Task};

use crate::fonts::ICON_FONT;
use crate::git::output::{decode_git_output, format_git_command_error, sanitize_display_text};
use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::i18n::{
    tr, tr_branch_created, tr_cherry_pick_conflict, tr_cherry_pick_desc, tr_cherry_pick_failed,
    tr_cherry_pick_success, tr_delete_local_tag_confirm, tr_edit_message_completed,
    tr_ref_conflict, tr_reset_branch_title, tr_reset_completed, tr_restore_completed,
    tr_restore_files_desc, tr_restore_more_files, tr_revert_commits_desc, tr_revert_conflict,
    tr_revert_failed, tr_revert_success, tr_tag_created, tr_tag_created_push_failed,
    tr_tag_deleted, Lang, TextKey,
};
use crate::theme::{color, current_resolved_theme, ColorKey};
use crate::views::{badge_container, filter_ascii_ref, info_tooltip, ModalSeverity};
use super::data::CommitEntry;

const ICON_WARNING: &str = "\u{ea6c}";
const ICON_INFO: &str = "\u{ea74}";

pub(super) static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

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

/// `git reset` のモード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetMode {
    /// `--soft`: HEAD のみ移動し、インデックスと作業ツリーは維持する。
    Soft,
    /// `--mixed`: HEAD とインデックスを移動し、作業ツリーは維持する（デフォルト）。
    Mixed,
    /// `--hard`: HEAD・インデックス・作業ツリーをすべて指定コミットの状態に戻す。
    Hard,
}

impl ResetMode {
    /// `git reset` コマンドに渡すオプションフラグ文字列を返します。
    fn as_flag(self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        }
    }

    /// UI 上の確定ボタンに表示する静的ラベル文字列を返します（描画時のヒープ確保を回避）。
    fn button_label(self) -> &'static str {
        match self {
            ResetMode::Soft => "Reset (Soft)",
            ResetMode::Mixed => "Reset (Mixed)",
            ResetMode::Hard => "Reset (Hard)",
        }
    }
}

/// 結果モーダルに表示するための対象コミット識別情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionCommitTarget {
    pub full_hash: String,
    pub short_hash: String,
    pub subject: String,
    pub is_merge: bool,
}

impl From<&CommitEntry> for ActionCommitTarget {
    fn from(entry: &CommitEntry) -> Self {
        Self {
            full_hash: entry.full_hash.clone(),
            short_hash: entry.short_hash.clone(),
            subject: entry.subject.clone(),
            is_merge: entry.is_merge(),
        }
    }
}

/// ステップ単位の実行ステータス（複数コミット操作・複合操作の結果表示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStepStatus {
    /// 正常に完了した。
    Succeeded,
    /// コンフリクトが発生し中断した。
    Conflict,
    /// エラーが発生し失敗した。
    Failed,
    /// 前段の中断・失敗により未実行のまま残った。
    Pending,
}

impl ActionStepStatus {
    /// 画面表示・クリップボード出力用のラベルを返します。
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            ActionStepStatus::Succeeded => tr(lang, TextKey::ResultStatusApplied),
            ActionStepStatus::Conflict => tr(lang, TextKey::ResultStatusConflict),
            ActionStepStatus::Failed => tr(lang, TextKey::ResultStatusFailed),
            ActionStepStatus::Pending => tr(lang, TextKey::ResultStatusPending),
        }
    }
}

/// 結果モーダルに表示する個別ステップの記録。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionStepResult {
    /// 短縮ハッシュやステップ識別子（例: `a1b2c3d`）。
    pub id: String,
    /// コミット件名やステップ名。
    pub label: String,
    /// 実行ステータス。
    pub status: ActionStepStatus,
}

/// 操作結果モーダル全体のステータス種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionResultStatus {
    /// 正常に完了した。
    Success,
    /// コンフリクトが発生し中断した。
    Conflict,
    /// 一部成功・一部失敗で完了した。
    Partial,
    /// 操作に失敗した。
    Failed,
    /// 情報通知。
    #[allow(dead_code)]
    Info,
}

impl ActionResultStatus {
    /// 対応する `ModalSeverity` を返します。
    pub fn severity(self) -> ModalSeverity {
        match self {
            ActionResultStatus::Success => ModalSeverity::Success,
            ActionResultStatus::Conflict | ActionResultStatus::Partial => ModalSeverity::Warning,
            ActionResultStatus::Failed => ModalSeverity::Error,
            ActionResultStatus::Info => ModalSeverity::Info,
        }
    }
}

/// 構造化された操作結果サマリー（ステップ一覧＋詳細出力）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionResultSummary {
    /// 操作結果のステータス種別（成功 / コンフリクト / 一部完了 / 失敗 / 情報）。
    pub status: ActionResultStatus,
    /// モーダルタイトル。
    pub title: String,
    /// 概要文（1〜2行）。
    pub summary_line: String,
    /// ステップごとの実行状態一覧。
    pub steps: Vec<ActionStepResult>,
    /// 実行コマンド・標準出力・標準エラーの詳細ログ。
    pub detail_output: Option<String>,
    /// `[Changes を開く]` ボタンを表示するか（コンフリクト発生時など）。
    pub offer_open_changes: bool,
}

impl ActionResultSummary {
    /// 単発成功モーダル用のサマリーを構築します（詳細出力は既定で折りたたみ表示）。
    pub fn success(
        title: impl Into<String>,
        summary: impl Into<String>,
        detail_output: Option<String>,
        offer_open_changes: bool,
    ) -> Self {
        Self {
            status: ActionResultStatus::Success,
            title: title.into(),
            summary_line: summary.into(),
            steps: Vec::new(),
            detail_output,
            offer_open_changes,
        }
    }

    /// エラー詳細モーダル用の簡易サマリーを構築します。
    pub fn error(title: impl Into<String>, summary: impl Into<String>, detail: Option<String>) -> Self {
        Self {
            status: ActionResultStatus::Failed,
            title: title.into(),
            summary_line: summary.into(),
            steps: Vec::new(),
            detail_output: detail,
            offer_open_changes: false,
        }
    }

    /// クリップボードコピー用のプレーンテキストへ整形します。
    pub fn to_clipboard_text(&self, lang: Lang) -> String {
        let mut out = format!("{}\n{}", self.title, self.summary_line);
        if !self.steps.is_empty() {
            out.push('\n');
            for step in &self.steps {
                let status = step.status.label(lang);
                if step.id.is_empty() {
                    out.push_str(&format!("\n[{status}] {}", step.label));
                } else {
                    out.push_str(&format!("\n[{status}] {} {}", step.id, step.label));
                }
            }
        }
        if let Some(detail) = self.detail_output.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            out.push_str("\n\n---\n");
            out.push_str(detail);
        }
        out
    }
}

/// アクション完了時の親画面への通知。
#[derive(Debug, Clone)]
pub enum LogsActionOutcome {
    /// ブランチ切り替え後に Target を新ブランチへ変更して再取得し、結果モーダルを表示する。
    SwitchBranchAndRefresh {
        branch: String,
        result: ActionResultSummary,
    },
    /// コミット一覧・ヘッダーの再取得と結果モーダル表示の両方が必要。
    RefreshWithResult(ActionResultSummary),
    /// 結果モーダルの表示が必要（再取得不要）。
    ShowResult(ActionResultSummary),
}

/// `LogsActionController` が扱うメッセージ（UI イベントおよび非同期処理完了通知）。
#[derive(Debug, Clone)]
pub enum LogsActionMessage {
    /// モーダルを閉じる（キャンセルボタン押下など）。
    CloseModal,
    /// Revert 実行を確定する。
    ConfirmRevert,
    /// Reset モーダルのラジオボタンでモードが変更された。
    ResetModeChanged(ResetMode),
    /// Reset 実行を確定する。
    ConfirmReset,
    /// Create Tag モーダルのタグ名入力が変更された。
    TagNameChanged(String),
    /// Create Tag モーダルのアノテーション入力が変更された。
    TagAnnotationChanged(String),
    /// Create Tag モーダルの「リモートへ Push する」チェックボックスが切り替えられた。
    TagPushToggled(bool),
    /// Create Tag 実行を確定する。
    ConfirmCreateTag,
    /// 単一タグ削除モーダルで削除を確定する。
    ConfirmDeleteTagSingle,
    /// 複数タグ削除モーダルでラジオボタンにより削除対象タグが選択された。
    DeleteTagSelected(usize),
    /// 複数タグ削除モーダルで削除を確定する。
    ConfirmDeleteTagSelect,
    /// Edit Message モーダルのテキストエディタ操作イベント。
    EditMessageAction(text_editor::Action),
    /// Edit Message 実行を確定する。
    ConfirmEditMessage,
    /// Cherry-pick 実行を確定する。
    ConfirmCherryPick,
    /// Restore Files 実行を確定する。
    ConfirmRestoreFiles,
    /// Create Branch モーダルのブランチ名入力が変更された。
    CreateBranchNameChanged(String),
    /// Create Branch モーダルの「作成後に切り替える」チェックボックスが切り替えられた。
    CreateBranchSwitchToggled(bool),
    /// Create Branch 実行を確定する。
    ConfirmCreateBranch,
    /// 非同期 Git コマンドの実行が完了した。
    ActionCompleted(LogsActionOutcome),
}

/// 実行中のモーダルダイアログ状態。
#[derive(Debug)]
enum LogsActionModal {
    /// コミット打ち消し（Revert）確認モーダル。
    Revert {
        /// 新しい順（降順）に並べた対象コミット一覧。
        commits_newest_first: Vec<ActionCommitTarget>,
        /// 選択コミットにマージコミットが含まれるか（`-m 1` 付与判定用）。
        has_merge: bool,
        /// 事前整形済みの確認文。
        description: String,
    },
    /// ブランチ先端移動（Reset）確認・モード選択モーダル。
    Reset {
        /// 移動先コミットのフルハッシュ。
        full_hash: String,
        /// 移動先コミットの短縮ハッシュ。
        short_hash: String,
        /// 事前整形済みのタイトルプレフィックス。
        title_prefix: String,
        /// 選択中のリセットモード（Soft / Mixed / Hard）。
        mode: ResetMode,
        /// 対象コミットがリモートへ Push 済みか（警告表示用）。
        is_pushed: bool,
    },
    /// タグ作成モーダル。
    CreateTag {
        /// タグを付与する対象コミットのフルハッシュ。
        full_hash: String,
        /// 事前整形済みのモーダルタイトル。
        title: String,
        /// 入力中のタグ名。
        tag_name: String,
        /// 入力中の注釈メッセージ（空の場合は軽量タグ）。
        annotation: String,
        /// 作成後にリモートへ Push するか。
        push_to_remote: bool,
        /// デフォルトのリモート名（`None` の場合はチェックボックスを非活性表示）。
        remote_name: Option<String>,
        /// 事前整形済みの Push チェックボックスラベル。
        push_label: String,
    },
    /// 単一タグ削除確認モーダル。
    DeleteTagSingle {
        tag_name: String,
        /// 事前整形済みの確認メッセージ。
        confirm_message: String,
    },
    /// 複数タグから削除対象を選択するモーダル。
    DeleteTagSelect {
        tags: Vec<String>,
        selected_idx: usize,
    },
    /// コミットメッセージ編集モーダル。
    EditMessage {
        /// 対象コミットのフルハッシュ。
        full_hash: String,
        /// 対象コミットの短縮ハッシュ。
        short_hash: String,
        /// 事前整形済みのモーダルタイトル。
        title: String,
        /// 複数行テキストエディタの状態。
        message: text_editor::Content,
        /// リモートへ Push 済みか（Force Push 警告表示用）。
        is_pushed: bool,
        /// ローカルの `user.name` / `user.email` と異なる作成者警告文（事前整形済み）。
        other_author_warning: Option<String>,
    },
    /// コミット取り込み（Cherry-pick）確認モーダル。
    CherryPick {
        /// 古い順（昇順・時系列順）に並べた対象コミット一覧。
        commits_oldest_first: Vec<ActionCommitTarget>,
        /// 事前整形済みの確認文。
        description: String,
    },
    /// 指定コミット時点のファイル復元（Restore）確認モーダル。
    RestoreFiles {
        /// 復元元となる最新側コミットのフルハッシュ。
        newest_full_hash: String,
        /// 表示用の短縮ハッシュ。
        newest_short_hash: String,
        /// 事前整形済みの説明文（前半）。
        desc_prefix: &'static str,
        /// 事前整形済みの説明文（後半）。
        desc_suffix: String,
        /// 10件超過時の「... 他 N 件」ラベル。
        more_label: Option<String>,
        /// 復元対象のファイルパス一覧。
        paths: Vec<String>,
    },
    /// 新規ブランチ作成モーダル。
    CreateBranch {
        /// 分岐元となるリビジョン（フルハッシュ）。
        base_rev: String,
        /// 事前整形済みの `Base: <short_hash>` ラベル。
        base_label: String,
        /// `Base:` 行ホバー時のツールチップ文字列（Author / ハッシュ / 日時 / 1行目）。
        base_tooltip: String,
        /// 入力中の新規ブランチ名。
        branch_name: String,
        /// 作成後にそのブランチへチェックアウトするか。
        switch_after_create: bool,
    },
}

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
fn is_pushed_to_remote(working_dir: &Path, full_hash: &str) -> bool {
    if crate::git::validate::validate_revision_arg(full_hash).is_err() {
        return false;
    }
    GitRepo::new(working_dir).command(false)
        .args(["branch", "-r", &format!("--contains={full_hash}")])
        .output()
        .map(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty())
        .unwrap_or(false)
}

/// 指定コミットが `descendant` の祖先かどうかを判定します。
fn is_ancestor_of(working_dir: &Path, ancestor: &str, descendant: &str) -> bool {
    GitRepo::new(working_dir).command(false)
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
    let rev_list_out = match GitRepo::new(working_dir).command(false)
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
    let head_out = GitRepo::new(working_dir).command(false)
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
pub(super) fn format_command_output(command_line: &str, output: &std::process::Output) -> String {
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

/// Revert 途中停止（コンフリクトまたはエラー）時のステップ別結果サマリーを構築します。
#[allow(clippy::too_many_arguments)]
fn build_revert_abort_outcome(
    targets: &[ActionCommitTarget],
    failed_idx: usize,
    applied: usize,
    is_conflict: bool,
    steps: Vec<ActionStepResult>,
    detail_output: String,
    lang: Lang,
) -> LogsActionOutcome {
    let (steps, total, pending) = build_abort_steps(targets, failed_idx, is_conflict, steps);
    let (status, summary_line) = if is_conflict {
        (
            ActionResultStatus::Conflict,
            tr_revert_conflict(lang, applied, total, pending),
        )
    } else {
        (
            ActionResultStatus::Failed,
            tr_revert_failed(lang, applied, total, pending),
        )
    };
    LogsActionOutcome::RefreshWithResult(ActionResultSummary {
        status,
        title: tr(lang, TextKey::RevertResultTitle).to_string(),
        summary_line,
        steps,
        detail_output: Some(detail_output),
        offer_open_changes: is_conflict,
    })
}

/// Cherry-pick 途中停止（コンフリクトまたはエラー）時のステップ別結果サマリーを構築します。
#[allow(clippy::too_many_arguments)]
fn build_cherry_pick_abort_outcome(
    targets: &[ActionCommitTarget],
    failed_idx: usize,
    applied: usize,
    is_conflict: bool,
    steps: Vec<ActionStepResult>,
    detail_output: String,
    lang: Lang,
) -> LogsActionOutcome {
    let (steps, total, pending) = build_abort_steps(targets, failed_idx, is_conflict, steps);
    let (status, summary_line) = if is_conflict {
        (
            ActionResultStatus::Conflict,
            tr_cherry_pick_conflict(lang, applied, total, pending),
        )
    } else {
        (
            ActionResultStatus::Failed,
            tr_cherry_pick_failed(lang, applied, total, pending),
        )
    };
    LogsActionOutcome::RefreshWithResult(ActionResultSummary {
        status,
        title: tr(lang, TextKey::CherryPickResultTitle).to_string(),
        summary_line,
        steps,
        detail_output: Some(detail_output),
        offer_open_changes: is_conflict,
    })
}

/// `git revert` を 1 コミットずつ順次実行し、ステップ別の結果サマリーを返します。
pub(super) fn run_revert_sync(
    working_dir: &Path,
    commits_newest_first: &[ActionCommitTarget],
    lang: Lang,
) -> LogsActionOutcome {
    let total = commits_newest_first.len();
    let mut steps: Vec<ActionStepResult> = Vec::with_capacity(total);
    let mut log_chunks: Vec<String> = Vec::new();
    let mut applied = 0usize;

    for (idx, target) in commits_newest_first.iter().enumerate() {
        let mut cmd = GitRepo::new(working_dir).command(false);
        cmd.args(["revert", "--no-edit"]);
        let mut cmd_desc = String::from("git revert --no-edit");
        if target.is_merge {
            cmd.args(["-m", "1"]);
            cmd_desc.push_str(" -m 1");
        }
        cmd.args(["--", &target.full_hash]);
        cmd_desc.push_str(&format!(" -- {}", target.full_hash));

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
                let has_revert_head = repo
                    .git_dir()
                    .is_some_and(|d| d.join("REVERT_HEAD").exists());
                let is_conflict = has_revert_head && repo.has_unmerged_files();
                log_chunks.push(format_command_output(&cmd_desc, &o));
                // 空コミット停止等の非コンフリクト停止で REVERT_HEAD が残留した場合は自動クリーンアップする
                if has_revert_head && !is_conflict {
                    let _ = repo.command(false).args(["revert", "--abort"]).output();
                }
                return build_revert_abort_outcome(
                    commits_newest_first,
                    idx,
                    applied,
                    is_conflict,
                    steps,
                    log_chunks.join("\n\n"),
                    lang,
                );
            }
            Err(e) => {
                log_chunks.push(format_command_spawn_error(&cmd_desc, &e));
                return build_revert_abort_outcome(
                    commits_newest_first,
                    idx,
                    applied,
                    false,
                    steps,
                    log_chunks.join("\n\n"),
                    lang,
                );
            }
        }
    }

    if total == 1 {
        LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
            tr(lang, TextKey::RevertResultTitle),
            tr_revert_success(lang, total),
            Some(log_chunks.join("\n\n")),
            false,
        ))
    } else {
        LogsActionOutcome::RefreshWithResult(ActionResultSummary {
            status: ActionResultStatus::Success,
            title: tr(lang, TextKey::RevertResultTitle).to_string(),
            summary_line: tr_revert_success(lang, total),
            steps,
            detail_output: Some(log_chunks.join("\n\n")),
            offer_open_changes: false,
        })
    }
}

/// `git cherry-pick -x` を 1 コミットずつ順次実行し、ステップ別の結果サマリーを返します。
pub(super) fn run_cherry_pick_sync(
    working_dir: &Path,
    commits_oldest_first: &[ActionCommitTarget],
    lang: Lang,
) -> LogsActionOutcome {
    let total = commits_oldest_first.len();
    let mut steps: Vec<ActionStepResult> = Vec::with_capacity(total);
    let mut log_chunks: Vec<String> = Vec::new();
    let mut applied = 0usize;

    for (idx, target) in commits_oldest_first.iter().enumerate() {
        let mut cmd = GitRepo::new(working_dir).command(false);
        cmd.args(["cherry-pick", "-x", "--", &target.full_hash]);
        let cmd_desc = format!("git cherry-pick -x -- {}", target.full_hash);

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
                let has_cp_head = repo
                    .git_dir()
                    .is_some_and(|d| d.join("CHERRY_PICK_HEAD").exists());
                let is_conflict = has_cp_head && repo.has_unmerged_files();
                log_chunks.push(format_command_output(&cmd_desc, &o));
                // 空コミット停止等の非コンフリクト停止で CHERRY_PICK_HEAD が残留した場合は自動クリーンアップする
                if has_cp_head && !is_conflict {
                    let _ = repo
                        .command(false)
                        .args(["cherry-pick", "--abort"])
                        .output();
                }
                return build_cherry_pick_abort_outcome(
                    commits_oldest_first,
                    idx,
                    applied,
                    is_conflict,
                    steps,
                    log_chunks.join("\n\n"),
                    lang,
                );
            }
            Err(e) => {
                log_chunks.push(format_command_spawn_error(&cmd_desc, &e));
                return build_cherry_pick_abort_outcome(
                    commits_oldest_first,
                    idx,
                    applied,
                    false,
                    steps,
                    log_chunks.join("\n\n"),
                    lang,
                );
            }
        }
    }

    if total == 1 {
        LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
            tr(lang, TextKey::CherryPickResultTitle),
            tr_cherry_pick_success(lang, total),
            Some(log_chunks.join("\n\n")),
            false,
        ))
    } else {
        LogsActionOutcome::RefreshWithResult(ActionResultSummary {
            status: ActionResultStatus::Success,
            title: tr(lang, TextKey::CherryPickResultTitle).to_string(),
            summary_line: tr_cherry_pick_success(lang, total),
            steps,
            detail_output: Some(log_chunks.join("\n\n")),
            offer_open_changes: false,
        })
    }
}

/// 指定コミットから作業ツリーへファイルをチャンク分割しつつ復元します（`git checkout <hash> -- <paths>`）。
pub(super) fn run_restore_files_sync(
    working_dir: &Path,
    newest_full_hash: &str,
    newest_short_hash: &str,
    paths: &[String],
    lang: Lang,
) -> LogsActionOutcome {
    let count = paths.len();
    let chunks =
        crate::git::command::build_chunked_git_commands(&["checkout", newest_full_hash, "--"], paths);
    let single_chunk = chunks.len() <= 1;
    let mut log_chunks: Vec<String> = Vec::with_capacity(chunks.len());

    for chunk in &chunks {
        let chunk_files = chunk.len() - 3;
        let cmd_desc = if single_chunk {
            format!("git checkout {newest_full_hash} -- <{count} file(s)>")
        } else {
            format!("git checkout {newest_full_hash} -- <{chunk_files} file(s)>")
        };
        match GitRepo::new(working_dir).command(false).args(chunk).output() {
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
pub(super) fn spawn_changes_window(working_dir: &Path) -> Result<(), String> {
    match std::env::current_exe() {
        Ok(exe) => match std::process::Command::new(exe)
            .arg("changes")
            .arg(working_dir)
            .spawn()
        {
            Ok(_) => Ok(()),
            Err(e) => {
                let msg = format!(
                    "Failed to launch Changes window for {}: {e}",
                    working_dir.display()
                );
                crate::logger::log_line("ERROR", &msg);
                Err(msg)
            }
        },
        Err(e) => {
            let msg = format!("Failed to resolve current executable path for Changes window: {e}");
            crate::logger::log_line("ERROR", &msg);
            Err(msg)
        }
    }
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
        let description =
            tr_revert_commits_desc(lang, current_branch, commits_newest_first.len());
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
    pub fn open_cherry_pick(&mut self, selected: &[&CommitEntry], current_branch: &str, lang: Lang) {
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
                    && let Some(tag_name) = tags.get(selected_idx).cloned() {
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
                if let Err(conflict) =
                    GitRepo::new(&wd).check_ref_name_conflict(&branch_name, RefTargetKind::Branch, None)
                {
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
                        let msg = if switch_after_create
                            && stderr.contains("would be overwritten by")
                        {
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
                            Ok(po) if po.status.success() => LogsActionOutcome::RefreshWithResult(
                                ActionResultSummary::success(
                                    tr(lang, TextKey::CreateTagResultTitle),
                                    tr_tag_created(lang, &tag_name, Some(&remote)),
                                    Some(format!(
                                        "{tag_log}\n\n{}",
                                        format_command_output(&push_cmd_desc, &po)
                                    )),
                                    false,
                                ),
                            ),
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
                    && let Err(e) = std::fs::create_dir_all(tmp_dir) {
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
                    Ok(detail) => LogsActionOutcome::RefreshWithResult(ActionResultSummary::success(
                        tr(lang, TextKey::EditMessageResultTitle),
                        tr_edit_message_completed(lang, &short_hash),
                        Some(detail),
                        false,
                    )),
                    Err((summary, detail)) => LogsActionOutcome::ShowResult(ActionResultSummary::error(
                        tr(lang, TextKey::EditMessageResultTitle),
                        summary,
                        detail,
                    )),
                }
            },
            LogsActionMessage::ActionCompleted,
        )
    }

    /// 現在開いているモーダルがあれば `iced::Element` として返します。
    pub fn view_modal(&self, lang: Lang) -> Option<Element<'_, LogsActionMessage>> {
        let modal = self.modal.as_ref()?;
        let body: Element<'_, LogsActionMessage> = match modal {
            // --- 1. Revert 確認モーダル ---
            LogsActionModal::Revert {
                commits_newest_first,
                has_merge,
                description,
            } => {
                let mut col = Column::new().spacing(10).width(480);
                // タイトル・対象コミット説明
                col = col.push(text(tr(lang, TextKey::RevertCommitsTitle)).size(16));
                col = col.push(text(description.as_str()).size(13));
                // 対象コミット一覧（縦積み・高さ上限＋スクロール）
                col = col.push(view_commit_targets_list(commits_newest_first));
                // マージコミットを含む場合の `-m 1` 注記（アンバー背景＋白文字バッジ）
                if *has_merge {
                    col = col.push(modal_alert_badge(
                        tr(lang, TextKey::RevertMergeMainlineNote),
                        ColorKey::BadgeWarningBg,
                    ));
                }
                // フッターボタン群（右寄せ: Revert 確定 / キャンセル）
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(lang, TextKey::RevertButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmRevert),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            // --- 2. Reset 確認・モード選択モーダル ---
            LogsActionModal::Reset {
                short_hash,
                title_prefix,
                mode,
                is_pushed,
                ..
            } => {
                let mut col = Column::new().spacing(10).width(460);
                // タイトル
                col = col.push(
                    row![
                        text(title_prefix.as_str()).size(16),
                        text(short_hash.as_str())
                            .font(crate::fonts::mono_font())
                            .size(16),
                    ]
                    .align_y(Alignment::Center),
                );
                // Push 済みコミットに対する警告（アンバー背景＋白文字バッジ）
                if *is_pushed {
                    col = col.push(modal_alert_badge(
                        tr(lang, TextKey::RewriteHistoryWarning),
                        ColorKey::BadgeWarningBg,
                    ));
                }
                // Hard モード選択時の破壊的変更警告（クリムゾン背景＋白文字バッジ）
                if *mode == ResetMode::Hard {
                    col = col.push(modal_alert_badge(
                        tr(lang, TextKey::ResetHardWarning),
                        ColorKey::BadgeErrorBg,
                    ));
                }
                // リセットモード選択ラジオボタン群（Soft / Mixed / Hard）
                col = col.push(
                    column![
                        radio(
                            tr(lang, TextKey::ResetSoftOption),
                            ResetMode::Soft,
                            Some(*mode),
                            LogsActionMessage::ResetModeChanged,
                        )
                        .size(14),
                        radio(
                            tr(lang, TextKey::ResetMixedOption),
                            ResetMode::Mixed,
                            Some(*mode),
                            LogsActionMessage::ResetModeChanged,
                        )
                        .size(14),
                        radio(
                            tr(lang, TextKey::ResetHardOption),
                            ResetMode::Hard,
                            Some(*mode),
                            LogsActionMessage::ResetModeChanged,
                        )
                        .size(14),
                    ]
                    .spacing(6),
                );
                // フッターボタン群（右寄せ: Reset 確定 / キャンセル）
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(mode.button_label()).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmReset),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            // --- 3. Cherry-pick 確認モーダル ---
            LogsActionModal::CherryPick {
                commits_oldest_first,
                description,
            } => {
                let mut col = Column::new().spacing(10).width(480);
                // タイトル・適用件数説明
                col = col.push(text(tr(lang, TextKey::CherryPickCommitsTitle)).size(16));
                col = col.push(text(description.as_str()).size(13));
                // 対象コミット一覧（適用順＝古い順・高さ上限＋スクロール）
                col = col.push(view_commit_targets_list(commits_oldest_first));
                // フッターボタン群（右寄せ: Cherry-pick 確定 / キャンセル）
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(lang, TextKey::CherryPickButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmCherryPick),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            // --- 4. Restore Files 確認モーダル ---
            LogsActionModal::RestoreFiles {
                newest_short_hash,
                desc_prefix,
                desc_suffix,
                more_label,
                paths,
                ..
            } => {
                let mut col = Column::new().spacing(10).width(500);
                // タイトル・復元対象件数説明
                col = col.push(text(tr(lang, TextKey::RestoreFilesTitle)).size(16));
                col = col.push(
                    row![
                        text(*desc_prefix).size(13),
                        text(newest_short_hash.as_str())
                            .font(crate::fonts::mono_font())
                            .size(13),
                        text(desc_suffix.as_str()).size(13),
                    ]
                    .align_y(Alignment::Center),
                );
                // 復元対象ファイルパスのスクロール可能プレビュー（最大 10 件表示）
                let mut list = Column::new().spacing(2);
                for p in paths.iter().take(10) {
                    list = list.push(text(p.as_str()).size(12));
                }
                if let Some(more) = more_label {
                    list = list.push(text(more.as_str()).size(12));
                }
                col = col.push(
                    container(scrollable(list).height(Length::Shrink)).max_height(140.0),
                );
                col = col.push(modal_alert_badge(
                    tr(lang, TextKey::RestoreOverwriteWarning),
                    ColorKey::BadgeWarningBg,
                ));
                // フッターボタン群（右寄せ: Restore 確定 / キャンセル）
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(lang, TextKey::RestoreButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmRestoreFiles),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            // --- 5. Create Tag モーダル ---
            LogsActionModal::CreateTag {
                title,
                tag_name,
                annotation,
                push_to_remote,
                remote_name,
                push_label,
                ..
            } => {
                let can_ok = !tag_name.trim().is_empty();
                let mut col = Column::new().spacing(10).width(440);
                // タイトル（`Create Tag (<short_hash>)`）
                col = col.push(text(title.as_str()).size(16));
                // タグ名入力欄（on_input で ASCII 参照名フィルタリング）
                col = col.push(
                    text_input(
                        tr(lang, TextKey::TagNamePlaceholder),
                        tag_name,
                    )
                    .on_input(LogsActionMessage::TagNameChanged)
                    .size(13)
                    .padding(6),
                );
                // 注釈メッセージ入力欄（空なら軽量タグ）
                col = col.push(
                    text_input(
                        tr(lang, TextKey::TagAnnotationPlaceholder),
                        annotation,
                    )
                    .on_input(LogsActionMessage::TagAnnotationChanged)
                    .size(13)
                    .padding(6),
                );
                // リモート未登録時は非活性状態で表示する（docs/ui.md 6.1節）
                let mut push_cb = checkbox(*push_to_remote)
                    .label(push_label.as_str())
                    .size(15)
                    .text_size(13);
                if remote_name.is_some() {
                    push_cb = push_cb.on_toggle(LogsActionMessage::TagPushToggled);
                }
                col = col.push(push_cb);
                // 作成ボタン（タグ名が空の間は on_press を付けず無効化）
                let mut ok_btn = button(
                    text(tr(lang, TextKey::CreateButton)).size(13),
                )
                .padding([6, 14]);
                if can_ok {
                    ok_btn = ok_btn.on_press(LogsActionMessage::ConfirmCreateTag);
                }
                col = col.push(
                    row![
                        space::horizontal(),
                        ok_btn,
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            LogsActionModal::DeleteTagSingle {
                confirm_message, ..
            } => {
                let mut col = Column::new().spacing(10).width(400);
                col = col.push(text(tr(lang, TextKey::DeleteTagTitle)).size(16));
                col = col.push(text(confirm_message.as_str()).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmDeleteTagSingle),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            LogsActionModal::DeleteTagSelect { tags, selected_idx } => {
                let mut col = Column::new().spacing(10).width(400);
                col = col.push(text(tr(lang, TextKey::SelectTagToDeleteTitle)).size(16));
                let mut list = Column::new().spacing(4);
                for (i, t) in tags.iter().enumerate() {
                    list = list.push(
                        radio(
                            t.as_str(),
                            i,
                            Some(*selected_idx),
                            LogsActionMessage::DeleteTagSelected,
                        )
                        .size(14),
                    );
                }
                col = col.push(scrollable(list).height(Length::Fixed(120.0)));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::ConfirmDeleteTagSelect),
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            LogsActionModal::EditMessage {
                title,
                message,
                is_pushed,
                other_author_warning,
                ..
            } => {
                let can_ok = !message.text().trim().is_empty();
                // docs/ui.md 6.6節: 初期 520 x 300 px（card padding 16*2 を引いて幅 488）
                let mut col = Column::new().spacing(10).width(488);
                col = col.push(text(title.as_str()).size(16));
                if *is_pushed {
                    col = col.push(modal_alert_badge(
                        tr(lang, TextKey::RewriteHistoryWarning),
                        ColorKey::BadgeWarningBg,
                    ));
                }
                if let Some(warning) = other_author_warning {
                    col = col.push(modal_alert_badge(
                        warning.as_str(),
                        ColorKey::BadgeWarningBg,
                    ));
                }
                col = col.push(
                    text_editor(message)
                        .placeholder(tr(lang, TextKey::CommitMessagePlaceholder))
                        .on_action(LogsActionMessage::EditMessageAction)
                        .size(13)
                        .padding(6)
                        .height(Length::Fixed(120.0)),
                );
                let mut ok_btn = button(
                    text(tr(lang, TextKey::SaveButton)).size(13),
                )
                .padding([6, 14]);
                if can_ok {
                    ok_btn = ok_btn.on_press(LogsActionMessage::ConfirmEditMessage);
                }
                col = col.push(
                    row![
                        space::horizontal(),
                        ok_btn,
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
            LogsActionModal::CreateBranch {
                base_label,
                base_tooltip,
                branch_name,
                switch_after_create,
                ..
            } => {
                let can_ok = !branch_name.trim().is_empty();
                let resolved = current_resolved_theme();
                let secondary_color = color(resolved, ColorKey::TextSecondary);
                let base_info = info_tooltip(
                    row![
                        text(base_label.as_str())
                            .size(12)
                            .color(secondary_color),
                        text(ICON_INFO)
                            .font(ICON_FONT)
                            .size(12)
                            .color(secondary_color),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    base_tooltip.as_str(),
                );
                let mut col = Column::new().spacing(10).width(440);
                col = col.push(text(tr(lang, TextKey::CreateNewBranchTitle)).size(16));
                col = col.push(base_info);
                col = col.push(
                    text_input(
                        tr(lang, TextKey::BranchNamePlaceholder),
                        branch_name,
                    )
                    .on_input(LogsActionMessage::CreateBranchNameChanged)
                    .size(13)
                    .padding(6),
                );
                col = col.push(
                    checkbox(*switch_after_create)
                        .label(tr(lang, TextKey::SwitchAfterCreate))
                        .on_toggle(LogsActionMessage::CreateBranchSwitchToggled)
                        .size(15)
                        .text_size(13),
                );
                let mut ok_btn = button(
                    text(tr(lang, TextKey::CreateButton)).size(13),
                )
                .padding([6, 14]);
                if can_ok {
                    ok_btn = ok_btn.on_press(LogsActionMessage::ConfirmCreateBranch);
                }
                col = col.push(
                    row![
                        space::horizontal(),
                        ok_btn,
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(LogsActionMessage::CloseModal),
                    ]
                    .spacing(8),
                );
                col.into()
            }
        };

        // モーダル本体をカード型のコンテナで包む（背景色・枠線・角丸を適用）
        let card = container(body)
            .padding(16)
            .style(crate::views::card_container_style);

        Some(crate::views::modal_backdrop(card))
    }
}

/// `Edit Message` の同期実行本体（`HEAD` なら `--amend`、過去コミットなら `rebase -i`）。
pub(super) fn run_edit_message_sync(
    working_dir: &Path,
    full_hash: &str,
    tmp_msg_path: &Path,
    lang: Lang,
) -> Result<String, (String, Option<String>)> {
    // 1. 現在の HEAD ハッシュを取得し、対象が HEAD 自身なら `commit --amend` で即座に更新する
    let head_hash = GitRepo::new(working_dir).command(false)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    if head_hash == full_hash {
        let cmd_desc = "git commit --amend --only -F <msg>";
        let out = GitRepo::new(working_dir).command(false)
            .args(["commit", "--amend", "--only", "-F"])
            .arg(tmp_msg_path)
            .output()
            .map_err(|e| (e.to_string(), Some(format_command_spawn_error(cmd_desc, &e))))?;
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
    let status_out = GitRepo::new(working_dir).command(false)
        .args(["--no-optional-locks", "status", "--porcelain", "--untracked-files=no"])
        .output()
        .map_err(|e| (e.to_string(), Some(format_command_spawn_error(status_cmd_desc, &e))))?;
    if !String::from_utf8_lossy(&status_out.stdout).trim().is_empty() {
        return Err((tr(lang, TextKey::EditMessageUncommittedBlocked).to_string(), None));
    }

    // 対象範囲にマージコミットが含まれる場合は履歴破壊を防ぐためブロックする
    let merges_cmd_desc = format!("git rev-list --merges {full_hash}..HEAD");
    let merges_out = GitRepo::new(working_dir).command(false)
        .args(["rev-list", "--merges", &format!("{full_hash}..HEAD")])
        .output()
        .map_err(|e| (e.to_string(), Some(format_command_spawn_error(&merges_cmd_desc, &e))))?;
    if !String::from_utf8_lossy(&merges_out.stdout).trim().is_empty() {
        return Err((tr(lang, TextKey::EditMessageMergeCommitBlocked).to_string(), None));
    }

    let exe = std::env::current_exe().map_err(|e| (e.to_string(), None))?;
    let exe_quoted = normalize_exe_for_git_sh(&exe);

    let has_parent = GitRepo::new(working_dir).command(false)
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

    let out = cmd
        .output()
        .map_err(|e| (e.to_string(), Some(format_command_spawn_error(&cmd_desc, &e))))?;
    if !out.status.success() {
        // フック等で失敗し rebase-merge が残留した場合は自動でロールバックする
        let has_rebase_merge = GitRepo::new(working_dir).git_dir()
            .map(|d| d.join("rebase-merge").exists())
            .unwrap_or(false);
        if has_rebase_merge {
            let _ = GitRepo::new(working_dir).command(false)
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
fn check_other_author(working_dir: &Path, commit: &CommitEntry) -> Option<String> {
    let git_email = GitRepo::new(working_dir).command(false)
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

    let git_name = GitRepo::new(working_dir).command(false)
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
