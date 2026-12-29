//! Logs 画面アクションモジュールで使用する公開データ型・メッセージ・内部モーダル状態。

use iced::widget::text_editor;

use crate::i18n::{Lang, TextKey, tr};
use crate::views::ModalSeverity;

use super::super::data::CommitEntry;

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
    pub(super) fn as_flag(self) -> &'static str {
        match self {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        }
    }

    /// UI 上の確定ボタンに表示する静的ラベル文字列を返します（描画時のヒープ確保を回避）。
    pub(super) fn button_label(self) -> &'static str {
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
    pub fn error(
        title: impl Into<String>,
        summary: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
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
        if let Some(detail) = self
            .detail_output
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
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
    /// Reset モーダル向けの Push 済み判定が完了した。
    ResetPushedLoaded {
        full_hash: String,
        is_pushed: bool,
    },
    /// Edit Message モーダル向けの事前チェック（Push 済み・別作成者）が完了した。
    EditMessageChecksLoaded {
        full_hash: String,
        is_pushed: bool,
        other_author_warning: Option<String>,
    },
}

/// 実行中のモーダルダイアログ状態。
#[derive(Debug)]
pub(super) enum LogsActionModal {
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
