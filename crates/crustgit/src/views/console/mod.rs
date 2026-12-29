//! コンソール画面（実行ログストリーミング＆設定・確認ダイアログ）UI モジュール。
//!
//! Clone, Init, Fetch, Pull, Push, Cleanup, Switch, Merge などの各種 Git コマンド実行時の
//! パラメータ設定ダイアログ表示、コマンドストリーミング実行、カラーコンソール出力を担当します。

mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use iced::futures::channel::mpsc::{self, UnboundedReceiver};
use iced::{Subscription, Task};

use crate::cli::Action;
use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::git::stream::{
    spawn_streaming_git_sequence_with_stdin, GitStreamEvent, StreamCancelHandle,
};
use crate::git::validate::{
    validate_clone_dir_name, validate_git_ref_name, validate_git_url, validate_remote_name,
};
use crate::i18n::{
    tr, tr_failed_remove_index_lock, tr_ref_conflict, Lang, TextKey,
};
use crate::settings::AppSettings;

use data::{
    build_git_stream, cleanup_target_arg, detect_pull_conflict, detect_push_rejected,
    StreamSubData,
};

/// コマンド実行フェーズ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExecPhase {
    /// パラメータ設定中（実行前）。
    Configuring,
    /// バックグラウンドで Git コマンドを実行中。
    Running,
    /// コマンド実行完了（終了コードおよび警告検知結果）。
    Finished { exit_code: i32, has_warning: bool },
}

/// Cleanup アクションのクリーニングモード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupMode {
    /// 無視ファイルのみ削除（`git clean -fdX`）。
    IgnoredOnly,
    /// 未追跡ファイルをすべて削除（`git clean -fdx`）。
    AllUntracked,
    /// 未追跡ファイル全削除 ＋ 追跡済み変更を HEAD へリセット。
    AllAndReset,
}

/// `ConsoleMode::Push` で `--target` から指定された Push 対象参照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PushTarget {
    /// ローカルブランチ（`refs/heads/<name>`）。
    Branch(String),
    /// タグ（`refs/tags/<name>`）。
    Tag(String),
}

/// 確認ダイアログの種別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ConfirmDialog {
    /// `index.lock` 残留検知時の削除確認。
    IndexLock(PathBuf),
    /// `--force-with-lease` Push 実行前の確認。
    ForcePush,
}

/// ConsoleView が扱う個々の機能モード。
#[derive(Debug, Clone)]
pub(super) enum ConsoleMode {
    /// クローン操作。
    Clone {
        url: String,
        use_dir_name: bool,
        dir_name: String,
        dir_name_edited: bool,
        use_depth: bool,
        depth: String,
        use_branch: bool,
        branch: String,
        clone_submodules: bool,
        sparse_checkout: bool,
    },
    /// Sparse Checkout 操作（set / disable）。
    SparseCheckout {
        disable: bool,
        no_cone: bool,
        paths: Vec<String>,
    },
    /// リポジトリ初期化操作。
    Init,
    /// フェッチ操作。
    Fetch {
        all: bool,
        prune: bool,
        tags: bool,
        prune_tags: bool,
        recurse_submodules: bool,
    },
    /// プル操作。
    Pull {
        ff_only: bool,
        rebase: bool,
        autostash: bool,
        recurse_submodules: bool,
        has_uncommitted: bool,
        ahead_count: usize,
        has_unpushed_merges: bool,
    },
    /// プッシュ操作。
    Push {
        force_with_lease: bool,
        include_tags: bool,
        needs_remote_setup: bool,
        set_upstream: bool,
        remote_name: String,
        remote_url: String,
        target_ref: Option<PushTarget>,
    },
    /// クリーンアップ操作（`git clean`）。
    Cleanup {
        mode: CleanupMode,
    },
    /// ブランチ/タグ/リモート参照への切り替え（Switch）。
    Switch {
        target: String,
    },
    /// マージ操作。
    Merge {
        target: String,
        ff_only: bool,
        no_commit: bool,
        squash: bool,
    },
    /// リモートブランチ削除操作。
    DeleteRemoteBranch {
        remote: String,
        branch: String,
    },
    /// サブモジュール更新操作。
    SubmoduleUpdate {
        remote: bool,
        recursive: bool,
        paths: Vec<String>,
    },
}

impl ConsoleMode {
    /// 認証プロンプト（Askpass）が発生し得るリモート通信を伴うモードかを返します。
    fn requires_askpass(&self) -> bool {
        matches!(
            self,
            ConsoleMode::Clone { .. }
                | ConsoleMode::Fetch { .. }
                | ConsoleMode::Pull { .. }
                | ConsoleMode::Push { .. }
                | ConsoleMode::DeleteRemoteBranch { .. }
                | ConsoleMode::SubmoduleUpdate { .. }
                | ConsoleMode::SparseCheckout { .. }
        )
    }

    /// 実行時に `.git/index` を更新し得る（`index.lock` チェックが必要な）モードかを返します。
    fn requires_index_lock(&self) -> bool {
        matches!(
            self,
            ConsoleMode::Pull { .. }
                | ConsoleMode::Cleanup { .. }
                | ConsoleMode::Switch { .. }
                | ConsoleMode::Merge { .. }
                | ConsoleMode::SubmoduleUpdate { .. }
                | ConsoleMode::SparseCheckout { .. }
        )
    }
}

/// コンソールビューのメッセージ型。
#[derive(Debug, Clone)]
pub enum Message {
    // Clone 設定
    ClipboardUrlLoaded(Option<String>),
    CloneUrlChanged(String),
    CloneUseDirNameToggled(bool),
    CloneDirNameChanged(String),
    CloneUseDepthToggled(bool),
    CloneDepthChanged(String),
    CloneUseBranchToggled(bool),
    CloneBranchChanged(String),
    CloneSubmodulesToggled(bool),
    CloneSparseCheckoutToggled(bool),
    // Fetch 設定
    FetchAllToggled(bool),
    FetchPruneToggled(bool),
    FetchPruneTagsToggled(bool),
    FetchTagsToggled(bool),
    FetchRecurseSubmodulesToggled(bool),
    // Pull 設定
    PullFfOnlyToggled(bool),
    PullRebaseToggled(bool),
    PullAutostashToggled(bool),
    PullRecurseSubmodulesToggled(bool),
    // Push 設定
    PushRemoteNameChanged(String),
    PushRemoteUrlChanged(String),
    PushForceWithLeaseToggled(bool),
    PushIncludeTagsToggled(bool),
    PushSetUpstreamToggled(bool),
    // Cleanup 設定
    CleanupModeSelected(CleanupMode),
    // Switch 設定
    SwitchTargetChanged(String),
    // Merge 設定
    MergeTargetChanged(String),
    MergeFfOnlyToggled(bool),
    MergeNoCommitToggled(bool),
    MergeSquashToggled(bool),
    // DeleteRemoteBranch 設定
    DeleteRemoteChanged(String),
    DeleteBranchChanged(String),
    // 実行・ダイアログ・ログ操作
    ExecutePressed,
    CancelPressed,
    ConfirmYes,
    ConfirmNo,
    PullAfterReject { rebase: bool },
    CopyLog,
    ConfigureSparse,
    OpenChanges,
    CloseWindow,
    StreamEvent(GitStreamEvent),
    WindowCloseRequested(iced::window::Id),
}

/// Push 拒否時の Pull 提案種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PullRejectSuggestion {
    None,
    Rebase,
    Merge,
}

/// コンソール画面に保持する最大ログ行数（超過時は古い行から破棄）。
pub(super) const MAX_LOG_LINES: usize = 10_000;

/// ANSI パース結果とフォールバック色をキャッシュしたコンソールログ 1 行分。
#[derive(Debug, Clone)]
pub(super) struct ConsoleLogLine {
    /// 生のログ行（ANSI エスケープシーケンス含む）。
    pub(super) raw: String,
    /// 先頭キーワード等から推論されたフォールバック色。
    pub(super) fallback_color: Option<iced::Color>,
    /// ANSI エスケープ解析済みのスパン一覧。
    pub(super) spans: Vec<crate::views::components::ansi::AnsiSpan>,
}

impl ConsoleLogLine {
    fn from_raw(raw: String) -> Self {
        let fallback_color = crate::views::components::ansi::infer_line_fallback_color(&raw);
        let spans = crate::views::components::ansi::parse_ansi_line(&raw);
        Self {
            raw,
            fallback_color,
            spans,
        }
    }
}

/// コンソールビュー構造体。
pub struct ConsoleView {
    /// 作業ディレクトリパス。
    pub(super) working_dir: PathBuf,
    /// アプリケーション表示言語。
    pub(super) lang: Lang,
    /// 操作起点となったディレクトリまたはファイルパス。
    pub(super) anchor_path: PathBuf,
    /// 実行中の機能モード。
    pub(super) mode: ConsoleMode,
    /// コマンド実行フェーズ。
    pub(super) phase: ExecPhase,
    /// 初回起動時に即時実行するかどうか。
    pending_auto_exec: bool,
    /// 表示中の確認ダイアログ。
    pub(super) confirm_dialog: Option<ConfirmDialog>,
    /// プッシュ拒否時に Pull の実行を提案するかどうか。
    pub(super) pull_reject_suggestion: PullRejectSuggestion,
    /// Pull 実行時にコンフリクトを検知したかどうか。
    pub(super) pull_conflict_detected: bool,
    /// コンソールログ出力行のリングバッファ（最大 `MAX_LOG_LINES` 行、パース結果キャッシュ付き）。
    pub(super) logs: VecDeque<ConsoleLogLine>,
    /// ストリーミング出力受信用レシーバ。
    stream_rx: Option<Arc<Mutex<Option<UnboundedReceiver<GitStreamEvent>>>>>,
    /// 実行中コマンド列のキャンセル制御ハンドル。
    cancel_handle: Option<StreamCancelHandle>,
    /// キャンセル処理中フラグ（ボタン二重押し防止用）。
    pub(super) cancelling: bool,
    /// ストリーミングサブスクリプション識別用 ID。
    run_id: u64,
    /// ログスクロール領域の ID（末尾自動スクロール用）。
    pub(super) log_scroll_id: iced::widget::Id,
}

impl ConsoleView {
    /// Action と各種引数から ConsoleView を初期化・生成します。
    pub fn new(
        action: Action,
        working_dir: PathBuf,
        anchor_path: PathBuf,
        target: Option<String>,
        exec_immediately: bool,
    ) -> Self {
        // アクション種別ごとに対応する ConsoleMode を構築する
        let mode = match action {
            Action::Clone => ConsoleMode::Clone {
                url: String::new(),
                use_dir_name: true,
                dir_name: String::new(),
                dir_name_edited: false,
                use_depth: false,
                depth: "1".to_string(),
                use_branch: false,
                branch: String::new(),
                clone_submodules: false,
                sparse_checkout: false,
            },
            Action::SparseCheckout => ConsoleMode::SparseCheckout {
                disable: false,
                no_cone: false,
                paths: Vec::new(),
            },
            Action::Init => ConsoleMode::Init,
            Action::Fetch => ConsoleMode::Fetch {
                all: false,
                prune: false,
                tags: false,
                prune_tags: false,
                recurse_submodules: false,
            },
            Action::Pull => {
                let repo = GitRepo::new(&working_dir);
                ConsoleMode::Pull {
                    ff_only: true,
                    rebase: false,
                    autostash: false,
                    recurse_submodules: false,
                    has_uncommitted: repo.has_uncommitted_changes(),
                    ahead_count: repo.ahead_commit_count(),
                    has_unpushed_merges: repo.has_unpushed_merge_commits(),
                }
            }
            Action::Push => {
                let repo = GitRepo::new(&working_dir);
                let resolved = repo.default_remote();
                let needs_remote_setup = resolved.is_none();
                let default_remote = resolved.unwrap_or_else(|| "origin".to_string());
                let target_ref = target.map(|t| {
                    if let Some(branch) = t.strip_prefix("refs/heads/") {
                        PushTarget::Branch(branch.to_string())
                    } else if let Some(tag) = t.strip_prefix("refs/tags/") {
                        PushTarget::Tag(tag.to_string())
                    } else {
                        PushTarget::Tag(t)
                    }
                });
                let set_upstream = match &target_ref {
                    None => needs_remote_setup || !repo.has_upstream_branch(),
                    Some(PushTarget::Branch(_)) => true,
                    Some(PushTarget::Tag(_)) => false,
                };
                ConsoleMode::Push {
                    force_with_lease: false,
                    include_tags: false,
                    needs_remote_setup,
                    set_upstream,
                    remote_name: default_remote,
                    remote_url: String::new(),
                    target_ref,
                }
            }
            Action::Cleanup => ConsoleMode::Cleanup {
                mode: CleanupMode::IgnoredOnly,
            },
            Action::Switch => ConsoleMode::Switch {
                target: target.unwrap_or_default(),
            },
            Action::Merge => ConsoleMode::Merge {
                target: target.unwrap_or_default(),
                ff_only: true,
                no_commit: false,
                squash: false,
            },
            Action::DeleteRemoteBranch => {
                let raw = target.unwrap_or_default();
                let (remote, branch) = raw
                    .split_once('/')
                    .map(|(r, b)| (r.to_string(), b.to_string()))
                    .unwrap_or_else(|| ("origin".to_string(), raw));
                ConsoleMode::DeleteRemoteBranch { remote, branch }
            }
            Action::SubmoduleUpdate => ConsoleMode::SubmoduleUpdate {
                remote: false,
                recursive: true,
                paths: Vec::new(),
            },
            _ => ConsoleMode::Init,
        };

        Self {
            working_dir,
            lang: AppSettings::load().language,
            anchor_path,
            mode,
            phase: ExecPhase::Configuring,
            pending_auto_exec: exec_immediately,
            confirm_dialog: None,
            pull_reject_suggestion: PullRejectSuggestion::None,
            pull_conflict_detected: false,
            logs: VecDeque::new(),
            stream_rx: None,
            cancel_handle: None,
            cancelling: false,
            run_id: 0,
            log_scroll_id: iced::widget::Id::unique(),
        }
    }

    /// `SubmoduleUpdate` モード時のオプション（`--remote` / `--recursive` / 対象パス）を設定します。
    pub fn with_submodule_opts(
        mut self,
        remote: bool,
        recursive: bool,
        paths: Vec<String>,
    ) -> Self {
        if let ConsoleMode::SubmoduleUpdate {
            remote: ref mut r,
            recursive: ref mut rec,
            paths: ref mut p,
        } = self.mode
        {
            *r = remote;
            *rec = recursive;
            *p = paths;
        }
        self
    }

    /// Sparse Checkout 操作用のオプションを設定します。
    pub fn with_sparse_opts(mut self, disable: bool, no_cone: bool, paths: Vec<String>) -> Self {
        if let ConsoleMode::SparseCheckout {
            disable: ref mut d,
            no_cone: ref mut nc,
            paths: ref mut p,
        } = self.mode
        {
            *d = disable;
            *nc = no_cone;
            *p = paths;
        }
        self
    }

    /// 現在の `ConsoleMode` と設定値から実行すべき Git コマンド引数配列のリストを組み立てます。
    fn build_git_commands(&self) -> Result<Vec<Vec<String>>, String> {
        match &self.mode {
            // Clone: URL検証、浅いクローン (--depth)、サブモジュール再帰取得、出力ディレクトリ名を反映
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
                let trimmed_url = url.trim();
                if trimmed_url.is_empty() {
                    return Err(tr(self.lang, TextKey::CloneUrlRequired).to_string());
                }
                if validate_git_url(trimmed_url).is_err() {
                    return Err(tr(self.lang, TextKey::CloneUrlInvalid).to_string());
                }
                let mut args = vec!["clone".to_string(), "--progress".to_string()];
                if *sparse_checkout {
                    args.push("--filter=blob:none".to_string());
                    args.push("--sparse".to_string());
                }
                if *use_depth {
                    let parsed: u32 = depth
                        .trim()
                        .parse()
                        .map_err(|_| tr(self.lang, TextKey::CloneDepthInvalid).to_string())?;
                    if parsed == 0 {
                        return Err(tr(self.lang, TextKey::CloneDepthMin).to_string());
                    }
                    args.push("--depth".to_string());
                    args.push(parsed.to_string());
                }
                if *use_branch {
                    let b = branch.trim();
                    if !b.is_empty() {
                        if validate_git_ref_name(b).is_err() {
                            return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                        }
                        args.push("--branch".to_string());
                        args.push(b.to_string());
                        args.push("--single-branch".to_string());
                    }
                }
                if *clone_submodules {
                    args.push("--recurse-submodules".to_string());
                    if *use_depth {
                        args.push("--shallow-submodules".to_string());
                    }
                }
                args.push("--".to_string());
                args.push(trimmed_url.to_string());
                if *use_dir_name {
                    let d = dir_name.trim();
                    if !d.is_empty() {
                        if validate_clone_dir_name(d).is_err() {
                            return Err(tr(self.lang, TextKey::CloneDirNameInvalid).to_string());
                        }
                        args.push(d.to_string());
                    }
                }
                Ok(vec![args])
            }
            // Init: 単純な git init を実行
            ConsoleMode::Init => Ok(vec![vec!["init".to_string()]]),
            // Fetch: 選択されたオプションを付与（--prune-tags は必ず --prune と併用）
            ConsoleMode::Fetch {
                all,
                prune,
                tags,
                prune_tags,
                recurse_submodules,
            } => {
                let mut args = vec!["fetch".to_string(), "--progress".to_string()];
                if *all {
                    args.push("--all".to_string());
                }
                if *prune || *prune_tags {
                    args.push("--prune".to_string());
                }
                if *tags {
                    args.push("--tags".to_string());
                }
                if *prune_tags {
                    args.push("--prune-tags".to_string());
                }
                if *recurse_submodules {
                    args.push("--recurse-submodules".to_string());
                }
                Ok(vec![args])
            }
            // Pull: --ff-only / --rebase / --autostash / --recurse-submodules オプションを付与
            ConsoleMode::Pull {
                ff_only,
                rebase,
                autostash,
                recurse_submodules,
                ..
            } => {
                let mut args = vec!["pull".to_string(), "--progress".to_string()];
                if *ff_only {
                    args.push("--ff-only".to_string());
                }
                if *rebase {
                    args.push("--rebase".to_string());
                }
                if *autostash {
                    args.push("--autostash".to_string());
                }
                if *recurse_submodules {
                    args.push("--recurse-submodules".to_string());
                }
                Ok(vec![args])
            }
            // Push: タグ/ブランチ指定Push・新規リモート追加・上流追跡設定・強制Pushフラグを解決
            ConsoleMode::Push {
                force_with_lease,
                include_tags,
                needs_remote_setup,
                set_upstream,
                remote_name,
                remote_url,
                target_ref,
            } => {
                if let Some(PushTarget::Tag(tag)) = target_ref {
                    let r_name = remote_name.trim();
                    if validate_remote_name(r_name).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRemoteName).to_string());
                    }
                    if validate_git_ref_name(tag).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                    }
                    let mut push_args = vec!["push".to_string(), "--progress".to_string()];
                    if *force_with_lease {
                        push_args.push("--force-with-lease".to_string());
                    }
                    push_args.extend([
                        "--".to_string(),
                        r_name.to_string(),
                        format!("refs/tags/{tag}"),
                    ]);
                    return Ok(vec![push_args]);
                }
                let refspec = match target_ref {
                    Some(PushTarget::Branch(branch)) => {
                        if validate_git_ref_name(branch).is_err() {
                            return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                        }
                        format!("refs/heads/{branch}")
                    }
                    None => "HEAD".to_string(),
                    Some(PushTarget::Tag(_)) => unreachable!(),
                };
                let mut cmds = Vec::new();
                let mut push_args = vec!["push".to_string(), "--progress".to_string()];
                let mut positional_remote: Option<String> = None;
                if *needs_remote_setup {
                    let r_name = remote_name.trim();
                    let r_url = remote_url.trim();
                    if r_name.is_empty() {
                        return Err(tr(self.lang, TextKey::PushRemoteNameRequired).to_string());
                    }
                    if validate_remote_name(r_name).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRemoteName).to_string());
                    }
                    if r_url.is_empty() {
                        return Err(tr(self.lang, TextKey::PushRemoteUrlRequired).to_string());
                    }
                    if validate_git_url(r_url).is_err() {
                        return Err(tr(self.lang, TextKey::PushRemoteUrlInvalid).to_string());
                    }
                    cmds.push(vec![
                        "remote".to_string(),
                        "add".to_string(),
                        "--".to_string(),
                        r_name.to_string(),
                        r_url.to_string(),
                    ]);
                    push_args.push("-u".to_string());
                    positional_remote = Some(r_name.to_string());
                } else if *set_upstream {
                    let r_name = remote_name.trim();
                    if !r_name.is_empty() {
                        if validate_remote_name(r_name).is_err() {
                            return Err(tr(self.lang, TextKey::InvalidRemoteName).to_string());
                        }
                        push_args.push("-u".to_string());
                        positional_remote = Some(r_name.to_string());
                    }
                } else if matches!(target_ref, Some(PushTarget::Branch(_))) {
                    let r_name = remote_name.trim();
                    if validate_remote_name(r_name).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRemoteName).to_string());
                    }
                    positional_remote = Some(r_name.to_string());
                }
                if *force_with_lease {
                    push_args.push("--force-with-lease".to_string());
                }
                if *include_tags {
                    push_args.push("--tags".to_string());
                }
                if let Some(r_name) = positional_remote {
                    push_args.extend(["--".to_string(), r_name, refspec]);
                }
                cmds.push(push_args);
                Ok(cmds)
            }
            // Cleanup: モードに応じた clean 引数生成と、全リセット時の checkout HEAD 併用
            ConsoleMode::Cleanup { mode } => {
                let target_rel = cleanup_target_arg(&self.working_dir, &self.anchor_path);
                let mut clean_args = vec!["clean".to_string()];
                match mode {
                    CleanupMode::IgnoredOnly => clean_args.push("-fdX".to_string()),
                    CleanupMode::AllUntracked | CleanupMode::AllAndReset => {
                        clean_args.push("-fdx".to_string())
                    }
                }
                if let Some(ref rel) = target_rel {
                    clean_args.push("--".to_string());
                    clean_args.push(rel.clone());
                }

                if *mode == CleanupMode::AllAndReset {
                    let checkout_target = target_rel.unwrap_or_else(|| ".".to_string());
                    Ok(vec![
                        vec![
                            "checkout".to_string(),
                            "--progress".to_string(),
                            "HEAD".to_string(),
                            "--".to_string(),
                            checkout_target,
                        ],
                        clean_args,
                    ])
                } else {
                    Ok(vec![clean_args])
                }
            }
            // Switch: タグの場合は --detach、リモート追跡ブランチの場合は --track を付与。
            // 標準 refs/... 形式・短縮名自動解決・--track 時の衝突チェックにも対応する。
            ConsoleMode::Switch { target } => {
                let repo = GitRepo::new(&self.working_dir);
                let ref_exists = |full_ref: &str| -> bool {
                    repo.command(false)
                        .args(["rev-parse", "--verify", "--quiet", full_ref])
                        .output()
                        .is_ok_and(|o| o.status.success())
                };
                let check_remote_track_conflict = |remote_ref: &str| -> Result<(), String> {
                    if let Some((_, local_short)) = remote_ref.split_once('/')
                        && let Err(conflict) = repo.check_ref_name_conflict(
                            local_short,
                            RefTargetKind::Branch,
                            None,
                        )
                    {
                        return Err(tr_ref_conflict(self.lang, &conflict));
                    }
                    Ok(())
                };

                if let Some(tag) = target
                    .strip_prefix("refs/tags/")
                    .or_else(|| target.strip_prefix("tags/"))
                {
                    if validate_git_ref_name(tag).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                    }
                    Ok(vec![vec![
                        "switch".to_string(),
                        "--progress".to_string(),
                        "--detach".to_string(),
                        "--".to_string(),
                        format!("refs/tags/{tag}"),
                    ]])
                } else if let Some(remote_ref) = target
                    .strip_prefix("refs/remotes/")
                    .or_else(|| target.strip_prefix("remotes/"))
                {
                    if validate_git_ref_name(remote_ref).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                    }
                    check_remote_track_conflict(remote_ref)?;
                    Ok(vec![vec![
                        "switch".to_string(),
                        "--progress".to_string(),
                        "--track".to_string(),
                        "--".to_string(),
                        format!("refs/remotes/{remote_ref}"),
                    ]])
                } else if let Some(branch) = target.strip_prefix("refs/heads/") {
                    if validate_git_ref_name(branch).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                    }
                    Ok(vec![vec![
                        "switch".to_string(),
                        "--progress".to_string(),
                        "--".to_string(),
                        branch.to_string(),
                    ]])
                } else {
                    if validate_git_ref_name(target).is_err() {
                        return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                    }
                    if ref_exists(&format!("refs/heads/{target}")) {
                        Ok(vec![vec![
                            "switch".to_string(),
                            "--progress".to_string(),
                            "--".to_string(),
                            target.clone(),
                        ]])
                    } else if ref_exists(&format!("refs/remotes/{target}")) {
                        check_remote_track_conflict(target)?;
                        Ok(vec![vec![
                            "switch".to_string(),
                            "--progress".to_string(),
                            "--track".to_string(),
                            "--".to_string(),
                            format!("refs/remotes/{target}"),
                        ]])
                    } else if ref_exists(&format!("refs/tags/{target}")) {
                        Ok(vec![vec![
                            "switch".to_string(),
                            "--progress".to_string(),
                            "--detach".to_string(),
                            "--".to_string(),
                            format!("refs/tags/{target}"),
                        ]])
                    } else {
                        Ok(vec![vec![
                            "switch".to_string(),
                            "--progress".to_string(),
                            "--".to_string(),
                            target.clone(),
                        ]])
                    }
                }
            }
            // Merge: --ff-only / --no-commit / --squash オプションを付与
            ConsoleMode::Merge {
                target,
                ff_only,
                no_commit,
                squash,
            } => {
                if validate_git_ref_name(target).is_err() {
                    return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
                let mut args = vec!["merge".to_string(), "--progress".to_string()];
                if *ff_only {
                    args.push("--ff-only".to_string());
                }
                if *no_commit {
                    args.push("--no-commit".to_string());
                }
                if *squash {
                    args.push("--squash".to_string());
                }
                args.push("--".to_string());
                args.push(target.clone());
                Ok(vec![args])
            }
            // DeleteRemoteBranch: git push --delete -- <remote> <ref> を実行
            ConsoleMode::DeleteRemoteBranch { remote, branch } => {
                if validate_remote_name(remote).is_err() {
                    return Err(tr(self.lang, TextKey::InvalidRemoteName).to_string());
                }
                if validate_git_ref_name(branch).is_err() {
                    return Err(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
                let delete_ref = if branch.starts_with("refs/") {
                    branch.clone()
                } else {
                    format!("refs/heads/{branch}")
                };
                Ok(vec![vec![
                    "push".to_string(),
                    "--progress".to_string(),
                    "--delete".to_string(),
                    "--".to_string(),
                    remote.clone(),
                    delete_ref,
                ]])
            }
            // SubmoduleUpdate: git submodule update --init [--recursive] [--remote] [-- <paths...>]
            ConsoleMode::SubmoduleUpdate {
                remote,
                recursive,
                paths,
            } => {
                let mut cmd = vec![
                    "submodule".to_string(),
                    "update".to_string(),
                    "--init".to_string(),
                ];
                if *recursive {
                    cmd.push("--recursive".to_string());
                }
                if *remote {
                    cmd.push("--remote".to_string());
                }
                cmd.push("--progress".to_string());
                if !paths.is_empty() {
                    cmd.push("--".to_string());
                    cmd.extend(paths.iter().cloned());
                }
                Ok(vec![cmd])
            }
            // SparseCheckout: git sparse-checkout disable | set [--cone|--no-cone] -- <paths...>
            ConsoleMode::SparseCheckout {
                disable,
                no_cone,
                paths,
            } => {
                let mut cmd = vec!["sparse-checkout".to_string()];
                if *disable {
                    cmd.push("disable".to_string());
                } else {
                    cmd.push("set".to_string());
                    if *no_cone {
                        cmd.push("--no-cone".to_string());
                    } else {
                        cmd.push("--cone".to_string());
                    }
                    if !paths.is_empty() {
                        cmd.push("--stdin".to_string());
                    }
                }
                Ok(vec![cmd])
            }
        }
    }

    /// Sparse Checkout 操作用のオプションを設定し、即座に実行を開始します。
    pub fn start_sparse(
        working_dir: PathBuf,
        anchor_path: PathBuf,
        disable: bool,
        no_cone: bool,
        paths: Vec<String>,
    ) -> (Self, Task<Message>) {
        let mut view = Self::new(Action::SparseCheckout, working_dir, anchor_path, None, false);
        view = view.with_sparse_opts(disable, no_cone, paths);
        view.start_execution(false, false);
        (view, Task::none())
    }

    /// 初期化済みの `ConsoleView` について、`pending_auto_exec` が有効なら即時実行を開始します。
    /// Clone モード時はクリップボードからの Git URL 自動取得タスクも返します。
    pub fn into_started(mut self) -> (Self, Task<Message>) {
        if self.pending_auto_exec {
            self.pending_auto_exec = false;
            self.start_execution(true, false);
        }
        let task = if matches!(self.mode, ConsoleMode::Clone { .. }) {
            iced::clipboard::read().map(Message::ClipboardUrlLoaded)
        } else {
            Task::none()
        };
        (self, task)
    }

    pub(super) fn push_log(&mut self, line: String) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(ConsoleLogLine::from_raw(line));
    }

    fn replace_last_log(&mut self, line: String) {
        let parsed = ConsoleLogLine::from_raw(line);
        if let Some(last) = self.logs.back_mut() {
            *last = parsed;
        } else {
            self.logs.push_back(parsed);
        }
    }

    pub(super) fn start_execution(&mut self, skip_force_confirm: bool, remove_lock: bool) {
        // コマンド引数の組み立てに失敗した場合はエラーログを出力して中断
        let cmds = match self.build_git_commands() {
            Ok(c) => c,
            Err(msg) => {
                self.push_log(format!("\x1b[31m{msg}\x1b[0m"));
                return;
            }
        };

        // 強制Pushフラグが付いている場合は事前の確認ダイアログを挟む
        if !skip_force_confirm
            && let ConsoleMode::Push {
                force_with_lease: true,
                ..
            } = self.mode
            {
                self.confirm_dialog = Some(ConfirmDialog::ForcePush);
                return;
            }

        // index.lock の存在を検知した場合は削除確認ダイアログを表示（インデックスを更新し得るモードのみ）
        let repo = GitRepo::new(&self.working_dir);
        if self.mode.requires_index_lock()
            && let Some(lock_path) = repo.index_lock_path()
        {
            if remove_lock {
                if let Err(e) = std::fs::remove_file(&lock_path) {
                    let msg = tr_failed_remove_index_lock(self.lang, &e.to_string());
                    self.push_log(format!("\x1b[31m{msg}\x1b[0m"));
                    return;
                }
            } else {
                self.confirm_dialog = Some(ConfirmDialog::IndexLock(lock_path));
                return;
            }
        }

        // 実行状態へ遷移し、バックグラウンドストリーミングスレッドを開始
        self.pull_reject_suggestion = PullRejectSuggestion::None;
        self.pull_conflict_detected = false;
        self.logs.clear();
        self.phase = ExecPhase::Running;

        let stdin_data = match &self.mode {
            ConsoleMode::SparseCheckout {
                disable: false,
                no_cone,
                paths,
            } if !paths.is_empty() => {
                let mut buf = String::new();
                for p in paths {
                    if *no_cone && !p.starts_with('/') {
                        buf.push('/');
                    }
                    buf.push_str(p);
                    buf.push('\n');
                }
                Some(buf)
            }
            _ => None,
        };

        let (tx, rx) = mpsc::unbounded();
        self.run_id = self.run_id.wrapping_add(1);
        self.cancelling = false;
        self.stream_rx = Some(Arc::new(Mutex::new(Some(rx))));
        let handle = spawn_streaming_git_sequence_with_stdin(
            &self.working_dir,
            cmds,
            stdin_data,
            self.mode.requires_askpass(),
            move |ev| {
                let _ = tx.unbounded_send(ev);
            },
        );
        self.cancel_handle = Some(handle);
    }

    /// 実行中の Git コマンド列をキャンセルし、ログに記録して完了状態へ遷移します。
    pub(super) fn cancel_execution(&mut self) {
        if self.phase != ExecPhase::Running || self.cancelling {
            return;
        }
        self.cancelling = true;
        if let Some(handle) = self.cancel_handle.take() {
            handle.cancel();
        }
        self.stream_rx = None;
        self.push_log("\x1b[33mCancelled\x1b[0m".to_string());
        self.phase = ExecPhase::Finished {
            exit_code: -1,
            has_warning: false,
        };
        self.cancelling = false;
    }

    /// ストリーミングワーカーからの出力行および完了イベントを受信してログとフェーズを更新します。
    pub(super) fn handle_stream_event(&mut self, ev: GitStreamEvent) {
        let mut finished = false;
        match ev {
            // 通常の行追記
            GitStreamEvent::AppendLine(line) => self.push_log(line),
            // プログレスバー等の \r による末尾行上書き
            GitStreamEvent::ReplaceLastLine(line) => self.replace_last_log(line),
            // プロセス正常終了・警告検知・Push 拒否検知
            GitStreamEvent::Finished {
                exit_code,
                has_warning,
            } => {
                let result_line = if exit_code == 0 && has_warning {
                    "\x1b[33mCompleted with warnings (exit code: 0)\x1b[0m".to_string()
                } else if exit_code == 0 {
                    "\x1b[32mSuccess (exit code: 0)\x1b[0m".to_string()
                } else {
                    format!("\x1b[31mFailed (exit code: {exit_code})\x1b[0m")
                };
                self.push_log(result_line);
                self.phase = ExecPhase::Finished {
                    exit_code,
                    has_warning,
                };
                if exit_code != 0
                    && matches!(
                        self.mode,
                        ConsoleMode::Push {
                            target_ref: None,
                            ..
                        }
                    )
                    && detect_push_rejected(self.logs.iter().map(|l| l.raw.as_str()))
                {
                    self.pull_reject_suggestion =
                        if GitRepo::new(&self.working_dir).has_unpushed_merge_commits() {
                            PullRejectSuggestion::Merge
                        } else {
                            PullRejectSuggestion::Rebase
                        };
                }
                if matches!(self.mode, ConsoleMode::Pull { .. })
                    && detect_pull_conflict(self.logs.iter().map(|l| l.raw.as_str()))
                {
                    self.pull_conflict_detected = true;
                }
                finished = true;
            }
            // プロセス起動失敗
            GitStreamEvent::SpawnError(msg) => {
                self.push_log(format!("\x1b[31m{msg}\x1b[0m"));
                self.phase = ExecPhase::Finished {
                    exit_code: -1,
                    has_warning: false,
                };
                finished = true;
            }
        }
        if finished {
            self.stream_rx = None;
            self.cancel_handle = None;
            self.cancelling = false;
        }
    }


    /// `iced` サブスクリプション（ストリーミング出力・ウィンドウクローズ保護）。
    pub fn subscription(&self) -> Subscription<Message> {
        let close_sub = iced::window::close_requests().map(Message::WindowCloseRequested);

        if self.phase == ExecPhase::Running
            && let Some(rx_arc) = self.stream_rx.clone() {
                let run_id = self.run_id;
                let stream_sub =
                    Subscription::run_with(StreamSubData(run_id, rx_arc), build_git_stream)
                        .map(Message::StreamEvent);
                return Subscription::batch([close_sub, stream_sub]);
            }

        close_sub
    }
}
