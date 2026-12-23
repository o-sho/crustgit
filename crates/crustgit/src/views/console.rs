//! コンソール画面（実行ログストリーミング＆設定・確認ダイアログ）UI モジュール。
//!
//! Clone, Init, Fetch, Pull, Push, Cleanup, Switch, Merge などの各種 Git コマンド実行時の
//! パラメータ設定ダイアログ表示、コマンドストリーミング実行、カラーコンソール出力を担当します。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use iced::futures::channel::mpsc::{self, UnboundedReceiver};
use iced::futures::{stream, StreamExt};
use iced::widget::{
    button, checkbox, column, container, radio, rich_text, row, scrollable, span, text,
    text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};

use crate::cli::Action;
use crate::fonts::{icons, ICON_FONT};
use crate::git::output::strip_ansi;
use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::git::stream::{spawn_streaming_git_sequence_with_stdin, GitStreamEvent};
use crate::git::validate::{
    sanitize_dir_name_input, sanitize_url_input, validate_clone_dir_name, validate_git_ref_name,
    validate_git_url, validate_remote_name,
};
use crate::views::components::ansi::{infer_line_fallback_color, parse_ansi_line};
use crate::i18n::{
    tr, tr_failed_remove_index_lock, tr_pull_unpushed_banner, tr_push_no_upstream, tr_ref_conflict,
    Lang, TextKey,
};
use crate::settings::AppSettings;

/// コマンド実行フェーズ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExecPhase {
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

/// 確認ダイアログの種別。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ConfirmDialog {
    /// `index.lock` 残留検知時の削除確認。
    IndexLock(PathBuf),
    /// `--force-with-lease` Push 実行前の確認。
    ForcePush,
}

/// ConsoleView が扱う個々の機能モード。
#[allow(dead_code)]
#[derive(Debug, Clone)]
enum ConsoleMode {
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
        target_tag: Option<String>,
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
    ConfirmYes,
    ConfirmNo,
    PullAfterReject { rebase: bool },
    CopyLog,
    ConfigureSparse,
    OpenChanges,
    CloseWindow,
    StreamEvent(GitStreamEvent),
    WindowCloseRequested(iced::window::Id),
    Noop,
}

/// Push 拒否時の Pull 提案種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PullRejectSuggestion {
    None,
    Rebase,
    Merge,
}

/// コンソールビュー構造体。
pub struct ConsoleView {
    /// 作業ディレクトリパス。
    working_dir: PathBuf,
    /// アプリケーション表示言語。
    lang: Lang,
    /// 操作起点となったディレクトリまたはファイルパス。
    anchor_path: PathBuf,
    /// 実行中の機能モード。
    mode: ConsoleMode,
    /// コマンド実行フェーズ。
    phase: ExecPhase,
    /// 初回起動時に即時実行するかどうか。
    pending_auto_exec: bool,
    /// 表示中の確認ダイアログ。
    confirm_dialog: Option<ConfirmDialog>,
    /// プッシュ拒否時に Pull の実行を提案するかどうか。
    pull_reject_suggestion: PullRejectSuggestion,
    /// Pull 実行時にコンフリクトを検知したかどうか。
    pull_conflict_detected: bool,
    /// 実行するコマンドのプレビュー文字列。
    command_preview: String,
    /// コンソールログ出力行のリスト（ANSI エスケープ含む）。
    logs: Vec<String>,
    /// ストリーミング出力受信用レシーバ。
    stream_rx: Option<Arc<Mutex<Option<UnboundedReceiver<GitStreamEvent>>>>>,
    /// ストリーミングサブスクリプション識別用 ID。
    run_id: u64,
    /// ログスクロール領域の ID（末尾自動スクロール用）。
    log_scroll_id: iced::widget::Id,
}

/// `Subscription::run_with` へ `run_id` と `rx_arc` を渡すための `Hash` 対応ラッパ。
struct StreamSubData(
    u64,
    Arc<Mutex<Option<UnboundedReceiver<GitStreamEvent>>>>,
);

impl std::hash::Hash for StreamSubData {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

fn build_git_stream(
    data: &StreamSubData,
) -> iced::futures::stream::BoxStream<'static, GitStreamEvent> {
    let rx_opt = data.1.lock().ok().and_then(|mut g| g.take());
    match rx_opt {
        Some(rx) => rx.boxed(),
        None => stream::empty().boxed(),
    }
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
                let set_upstream =
                    target.is_none() && (needs_remote_setup || !repo.has_upstream_branch());
                ConsoleMode::Push {
                    force_with_lease: false,
                    include_tags: false,
                    needs_remote_setup,
                    set_upstream,
                    remote_name: default_remote,
                    remote_url: String::new(),
                    target_tag: target,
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
            command_preview: String::new(),
            logs: Vec::new(),
            stream_rx: None,
            run_id: 0,
            log_scroll_id: iced::widget::Id::unique(),
        }
    }

    /// `SubmoduleUpdate` モード時のオプション（`--remote` / `--recursive` / 対象パス）を設定します。
    #[allow(dead_code)]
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
    #[allow(dead_code)]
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
            // Push: タグPush・新規リモート追加・上流追跡設定・強制Pushフラグを解決
            ConsoleMode::Push {
                force_with_lease,
                include_tags,
                needs_remote_setup,
                set_upstream,
                remote_name,
                remote_url,
                target_tag,
            } => {
                if let Some(tag) = target_tag {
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
                }
                if *force_with_lease {
                    push_args.push("--force-with-lease".to_string());
                }
                if *include_tags {
                    push_args.push("--tags".to_string());
                }
                if let Some(r_name) = positional_remote {
                    push_args.extend(["--".to_string(), r_name, "HEAD".to_string()]);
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

    fn start_execution(&mut self, skip_force_confirm: bool, remove_lock: bool) {
        // コマンド引数の組み立てに失敗した場合はエラーログを出力して中断
        let cmds = match self.build_git_commands() {
            Ok(c) => c,
            Err(msg) => {
                self.logs.push(format!("\x1b[31m{msg}\x1b[0m"));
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
                    self.logs.push(format!("\x1b[31m{msg}\x1b[0m"));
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
        self.command_preview = if cmds.len() == 1 {
            crate::logger::mask_url_credentials(&format!("git {}", cmds[0].join(" ")))
        } else {
            String::new()
        };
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
        self.stream_rx = Some(Arc::new(Mutex::new(Some(rx))));
        spawn_streaming_git_sequence_with_stdin(
            &self.working_dir,
            cmds,
            stdin_data,
            self.mode.requires_askpass(),
            move |ev| {
                let _ = tx.unbounded_send(ev);
            },
        );
    }

    /// ストリーミングワーカーからの出力行および完了イベントを受信してログとフェーズを更新します。
    fn handle_stream_event(&mut self, ev: GitStreamEvent) {
        let mut finished = false;
        match ev {
            // 通常の行追記
            GitStreamEvent::AppendLine(line) => self.logs.push(line),
            // プログレスバー等の \r による末尾行上書き
            GitStreamEvent::ReplaceLastLine(line) => {
                if let Some(last) = self.logs.last_mut() {
                    *last = line;
                } else {
                    self.logs.push(line);
                }
            }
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
                self.logs.push(result_line);
                self.phase = ExecPhase::Finished {
                    exit_code,
                    has_warning,
                };
                if exit_code != 0
                    && matches!(self.mode, ConsoleMode::Push { .. })
                    && detect_push_rejected(&self.logs)
                {
                    self.pull_reject_suggestion =
                        if GitRepo::new(&self.working_dir).has_unpushed_merge_commits() {
                            PullRejectSuggestion::Merge
                        } else {
                            PullRejectSuggestion::Rebase
                        };
                }
                if matches!(self.mode, ConsoleMode::Pull { .. })
                    && detect_pull_conflict(&self.logs)
                {
                    self.pull_conflict_detected = true;
                }
                finished = true;
            }
            // プロセス起動失敗
            GitStreamEvent::SpawnError(msg) => {
                self.logs.push(format!("\x1b[31m{msg}\x1b[0m"));
                self.phase = ExecPhase::Finished {
                    exit_code: -1,
                    has_warning: false,
                };
                finished = true;
            }
        }
        if finished {
            self.stream_rx = None;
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
            Message::Noop => {}
        }
        Task::none()
    }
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
            iced::widget::stack![
                base,
                crate::views::modal_backdrop(modal, Message::Noop),
            ]
            .into()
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
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text(mode_title).size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(format!("{}", self.working_dir.display()))
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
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
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                            icons::INFO,
                            tr(lang, TextKey::PullAutostashBanner),
                        )
                    } else {
                        (
                            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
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
                target_tag,
            } => {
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
                        row![
                            text("Remote:").size(13),
                            rn,
                            text("URL:").size(13),
                            ru,
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                } else if *set_upstream && target_tag.is_none() {
                    col = col.push(view_banner(
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg),
                        icons::INFO,
                        &tr_push_no_upstream(lang, remote_name),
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
                if target_tag.is_none() {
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
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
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
                    row![
                        text("Remote:").size(13),
                        ri,
                        text("Branch:").size(13),
                        bi,
                    ]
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
        for line in &self.logs {
            let fallback = infer_line_fallback_color(line);
            let spans_data = parse_ansi_line(line);
            let mut spans = Vec::with_capacity(spans_data.len().max(1));
            if spans_data.is_empty() {
                spans.push(span::<(), iced::Font>(" ").size(13));
            } else {
                for s in spans_data {
                    let color = s
                        .color
                        .or(fallback)
                        .unwrap_or_else(|| crate::theme::color(crate::theme::ResolvedTheme::Dark, crate::theme::ColorKey::ConsoleDefaultText));
                    let sp = span::<(), iced::Font>(s.text).color(color).size(13);
                    spans.push(sp);
                }
            }
            let console_font = crate::fonts::mono_font();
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
            background: Some(Background::Color(crate::theme::ColorKey::ConsoleBg.from_iced(theme))),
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
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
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
                    text(label)
                        .size(12)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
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
                text(title)
                    .size(15)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary)),
                text(body)
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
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
            background: Some(Background::Color(crate::theme::ColorKey::SurfaceCardBg.from_iced(theme))),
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
            text(icon.to_string())
                .font(ICON_FONT)
                .size(12)
                .color(fg),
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

fn cleanup_target_arg(working_dir: &Path, anchor_path: &Path) -> Option<String> {
    if anchor_path == working_dir {
        return None;
    }
    if let Ok(rel) = anchor_path.strip_prefix(working_dir) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() && s != "." {
            return Some(s);
        }
    }
    None
}

fn detect_push_rejected(logs: &[String]) -> bool {
    logs.iter().any(|l| {
        let plain = strip_ansi(l);
        plain.contains("[rejected]")
            || plain.contains("fetch first")
            || plain.contains("non-fast-forward")
    })
}

fn detect_pull_conflict(logs: &[String]) -> bool {
    logs.iter().any(|l| {
        let plain = strip_ansi(l);
        plain.contains("CONFLICT")
            || plain.contains("Applying autostash resulted in conflicts")
            || plain.contains("Merge conflict")
    })
}

/// 指定文字列が Git URL (http/https/ssh/git/git@) の安全なフォーマットかを判定します。
pub fn is_git_url(s: &str) -> bool {
    validate_git_url(s).is_ok()
}

/// Git URL からリポジトリ名を抽出します（例: `.../repo.git` -> `repo`）。
/// 抽出した名前が安全な単一ディレクトリ名でない場合は `None` を返します。
pub fn extract_repo_name(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let last = trimmed.rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    if validate_clone_dir_name(name).is_ok() {
        Some(name.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_git_url() {
        assert!(is_git_url("https://github.com/user/repo.git"));
        assert!(is_git_url("git@github.com:user/repo.git"));
        assert!(is_git_url("ssh://git@example.com/repo.git"));
        assert!(!is_git_url("hello world"));
        assert!(!is_git_url("--upload-pack=evil"));
        assert!(!is_git_url("ext::sh -c evil"));
        assert!(!is_git_url("https://github.com/user/repo.git\n--upload-pack=evil"));
    }

    #[test]
    fn test_extract_repo_name() {
        assert_eq!(
            extract_repo_name("https://github.com/user/crustgit.git"),
            Some("crustgit".to_string())
        );
        assert_eq!(
            extract_repo_name("git@github.com:user/my-app/"),
            Some("my-app".to_string())
        );
        assert_eq!(extract_repo_name(""), None);
        assert_eq!(extract_repo_name("https://example.com/-evil.git"), None);
        assert_eq!(extract_repo_name("https://example.com/.."), None);
    }

    #[test]
    fn test_console_clone_build_commands_uses_double_dash_and_validates() {
        let mut view = ConsoleView::new(
            Action::Clone,
            PathBuf::from("/tmp"),
            PathBuf::from("/tmp"),
            None,
            false,
        );
        view.mode = ConsoleMode::Clone {
            url: "https://github.com/user/crustgit.git".to_string(),
            use_dir_name: true,
            dir_name: "my-dir".to_string(),
            dir_name_edited: true,
            use_depth: true,
            depth: "1".to_string(),
            use_branch: false,
            branch: String::new(),
            clone_submodules: false,
            sparse_checkout: false,
        };
        let cmds = view.build_git_commands().unwrap();
        assert_eq!(
            cmds,
            vec![vec![
                "clone",
                "--progress",
                "--depth",
                "1",
                "--",
                "https://github.com/user/crustgit.git",
                "my-dir",
            ]]
        );

        // Branch/Tag 指定時は --branch <ref> --single-branch を付与すること
        if let ConsoleMode::Clone {
            use_branch, branch, ..
        } = &mut view.mode
        {
            *use_branch = true;
            *branch = "release/v1.0".to_string();
        }
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "clone",
                "--progress",
                "--depth",
                "1",
                "--branch",
                "release/v1.0",
                "--single-branch",
                "--",
                "https://github.com/user/crustgit.git",
                "my-dir",
            ]]
        );

        // Branch/Tag チェック ON でも空欄時は省略されること（案B）
        if let ConsoleMode::Clone { branch, .. } = &mut view.mode {
            *branch = "   ".to_string();
        }
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "clone",
                "--progress",
                "--depth",
                "1",
                "--",
                "https://github.com/user/crustgit.git",
                "my-dir",
            ]]
        );

        // 不正な Branch/Tag 名は拒否されること
        if let ConsoleMode::Clone { branch, .. } = &mut view.mode {
            *branch = "-evil-ref".to_string();
        }
        assert!(view.build_git_commands().is_err());

        // 元の有効状態に戻してから URL / ディレクトリ名チェック
        if let ConsoleMode::Clone {
            use_branch, branch, ..
        } = &mut view.mode
        {
            *use_branch = false;
            branch.clear();
        }

        // `-` 始まりの URL やディレクトリ名は拒否されること
        if let ConsoleMode::Clone { url, .. } = &mut view.mode {
            *url = "--upload-pack=evil".to_string();
        }
        assert!(view.build_git_commands().is_err());

        if let ConsoleMode::Clone { url, dir_name, .. } = &mut view.mode {
            *url = "https://github.com/user/crustgit.git".to_string();
            *dir_name = "-evil-dir".to_string();
        }
        assert!(view.build_git_commands().is_err());
    }

    #[test]
    fn test_console_push_switch_merge_delete_remote_branch_double_dash() {
        let mut view = ConsoleView::new(
            Action::Switch,
            PathBuf::from("/tmp"),
            PathBuf::from("/tmp"),
            Some("tags/v1.0.0".to_string()),
            false,
        );
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "switch",
                "--progress",
                "--detach",
                "--",
                "refs/tags/v1.0.0"
            ]]
        );

        view.mode = ConsoleMode::Switch {
            target: "refs/tags/v2.0.0".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "switch",
                "--progress",
                "--detach",
                "--",
                "refs/tags/v2.0.0"
            ]]
        );

        view.mode = ConsoleMode::Switch {
            target: "remotes/origin/main".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "switch",
                "--progress",
                "--track",
                "--",
                "refs/remotes/origin/main"
            ]]
        );

        view.mode = ConsoleMode::Switch {
            target: "refs/remotes/origin/topic".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "switch",
                "--progress",
                "--track",
                "--",
                "refs/remotes/origin/topic"
            ]]
        );

        view.mode = ConsoleMode::Switch {
            target: "refs/heads/main".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["switch", "--progress", "--", "main"]]
        );

        view.mode = ConsoleMode::Switch {
            target: "feature/local".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["switch", "--progress", "--", "feature/local"]]
        );

        view.mode = ConsoleMode::Switch {
            target: "-evil".to_string(),
        };
        assert!(view.build_git_commands().is_err());

        view.mode = ConsoleMode::Merge {
            target: "feature/x".to_string(),
            ff_only: true,
            no_commit: false,
            squash: false,
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["merge", "--progress", "--ff-only", "--", "feature/x"]]
        );

        view.mode = ConsoleMode::Merge {
            target: "refs/heads/feature/x".to_string(),
            ff_only: false,
            no_commit: false,
            squash: false,
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["merge", "--progress", "--", "refs/heads/feature/x"]]
        );

        view.mode = ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "feat/y".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "push",
                "--progress",
                "--delete",
                "--",
                "origin",
                "refs/heads/feat/y"
            ]]
        );

        view.mode = ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "refs/heads/feat/y".to_string(),
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "push",
                "--progress",
                "--delete",
                "--",
                "origin",
                "refs/heads/feat/y"
            ]]
        );

        view.mode = ConsoleMode::Push {
            force_with_lease: true,
            include_tags: false,
            needs_remote_setup: true,
            set_upstream: true,
            remote_name: "origin".to_string(),
            remote_url: "https://github.com/user/repo.git".to_string(),
            target_tag: None,
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![
                vec!["remote", "add", "--", "origin", "https://github.com/user/repo.git"],
                vec!["push", "--progress", "-u", "--force-with-lease", "--", "origin", "HEAD"],
            ]
        );
    }

    #[test]
    fn test_cleanup_target_arg() {
        assert_eq!(
            cleanup_target_arg(Path::new("/repo"), Path::new("/repo")),
            None
        );
        assert_eq!(
            cleanup_target_arg(Path::new("/repo"), Path::new("/repo/src/sub")),
            Some("src/sub".to_string())
        );
    }

    #[test]
    fn test_detect_push_rejected() {
        assert!(detect_push_rejected(&[
            " ! [rejected] main -> main (non-fast-forward)".to_string()
        ]));
        assert!(!detect_push_rejected(&["Everything up-to-date".to_string()]));
    }

    #[test]
    fn test_console_mode_requires_askpass() {
        assert!(ConsoleMode::Clone {
            url: String::new(),
            use_dir_name: false,
            dir_name: String::new(),
            dir_name_edited: false,
            use_depth: false,
            depth: String::new(),
            use_branch: false,
            branch: String::new(),
            clone_submodules: false,
            sparse_checkout: false,
        }
        .requires_askpass());
        assert!(ConsoleMode::Fetch {
            all: false,
            prune: false,
            tags: false,
            prune_tags: false,
            recurse_submodules: false,
        }
        .requires_askpass());
        assert!(ConsoleMode::Pull {
            ff_only: true,
            rebase: false,
            autostash: false,
            recurse_submodules: false,
            has_uncommitted: false,
            ahead_count: 0,
            has_unpushed_merges: false,
        }
        .requires_askpass());
        assert!(ConsoleMode::Push {
            force_with_lease: false,
            include_tags: false,
            needs_remote_setup: false,
            set_upstream: false,
            remote_name: String::new(),
            remote_url: String::new(),
            target_tag: None,
        }
        .requires_askpass());
        assert!(ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "feat".to_string(),
        }
        .requires_askpass());
        assert!(ConsoleMode::SubmoduleUpdate {
            remote: false,
            recursive: false,
            paths: vec![],
        }
        .requires_askpass());
        assert!(ConsoleMode::SparseCheckout {
            disable: false,
            no_cone: false,
            paths: vec![],
        }
        .requires_askpass());

        assert!(!ConsoleMode::Init.requires_askpass());
        assert!(!ConsoleMode::Cleanup {
            mode: CleanupMode::IgnoredOnly,
        }
        .requires_askpass());
        assert!(!ConsoleMode::Switch {
            target: "main".to_string(),
        }
        .requires_askpass());
        assert!(!ConsoleMode::Merge {
            target: "main".to_string(),
            ff_only: true,
            no_commit: false,
            squash: false,
        }
        .requires_askpass());
    }

    #[test]
    fn test_console_mode_requires_index_lock() {
        assert!(!ConsoleMode::Push {
            force_with_lease: false,
            include_tags: false,
            needs_remote_setup: false,
            set_upstream: false,
            remote_name: String::new(),
            remote_url: String::new(),
            target_tag: None,
        }
        .requires_index_lock());
        assert!(!ConsoleMode::Fetch {
            all: false,
            prune: false,
            tags: false,
            prune_tags: false,
            recurse_submodules: false,
        }
        .requires_index_lock());
        assert!(!ConsoleMode::Init.requires_index_lock());
        assert!(!ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "feat".to_string(),
        }
        .requires_index_lock());
        assert!(!ConsoleMode::Clone {
            url: String::new(),
            use_dir_name: false,
            dir_name: String::new(),
            dir_name_edited: false,
            use_depth: false,
            depth: String::new(),
            use_branch: false,
            branch: String::new(),
            clone_submodules: false,
            sparse_checkout: false,
        }
        .requires_index_lock());

        assert!(ConsoleMode::Pull {
            ff_only: true,
            rebase: false,
            autostash: false,
            recurse_submodules: false,
            has_uncommitted: false,
            ahead_count: 0,
            has_unpushed_merges: false,
        }
        .requires_index_lock());
        assert!(ConsoleMode::Merge {
            target: "main".to_string(),
            ff_only: true,
            no_commit: false,
            squash: false,
        }
        .requires_index_lock());
        assert!(ConsoleMode::Switch {
            target: "main".to_string(),
        }
        .requires_index_lock());
        assert!(ConsoleMode::Cleanup {
            mode: CleanupMode::IgnoredOnly,
        }
        .requires_index_lock());
        assert!(ConsoleMode::SubmoduleUpdate {
            remote: false,
            recursive: false,
            paths: vec![],
        }
        .requires_index_lock());
        assert!(ConsoleMode::SparseCheckout {
            disable: false,
            no_cone: false,
            paths: vec![],
        }
        .requires_index_lock());
    }

    #[test]
    fn test_fetch_build_git_commands_and_prune_tags_dependency() {
        let mut view = ConsoleView::new(
            Action::Fetch,
            PathBuf::from("."),
            PathBuf::from("."),
            None,
            false,
        );

        // 既定: すべて OFF
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["fetch".to_string(), "--progress".to_string()]]
        );

        // --prune が OFF のときは --prune-tags を有効化できない
        let _ = view.update(Message::FetchPruneTagsToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec!["fetch".to_string(), "--progress".to_string()]]
        );

        // --all / --prune / --prune-tags / --tags / --recurse-submodules をすべて ON
        let _ = view.update(Message::FetchAllToggled(true));
        let _ = view.update(Message::FetchPruneToggled(true));
        let _ = view.update(Message::FetchPruneTagsToggled(true));
        let _ = view.update(Message::FetchTagsToggled(true));
        let _ = view.update(Message::FetchRecurseSubmodulesToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "fetch".to_string(),
                "--progress".to_string(),
                "--all".to_string(),
                "--prune".to_string(),
                "--tags".to_string(),
                "--prune-tags".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );

        // --prune を OFF にすると --prune-tags も自動解除される
        let _ = view.update(Message::FetchPruneToggled(false));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "fetch".to_string(),
                "--progress".to_string(),
                "--all".to_string(),
                "--tags".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );

        // 防御的確認: 内部状態が prune: false, prune_tags: true でも --prune を必ず併用する
        view.mode = ConsoleMode::Fetch {
            all: false,
            prune: false,
            tags: false,
            prune_tags: true,
            recurse_submodules: false,
        };
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "fetch".to_string(),
                "--progress".to_string(),
                "--prune".to_string(),
                "--prune-tags".to_string(),
            ]]
        );

        // 実行完了後（Finished）はメッセージによる変更を無視する
        view.phase = ExecPhase::Finished {
            exit_code: 0,
            has_warning: false,
        };
        let _ = view.update(Message::FetchAllToggled(true));
        let _ = view.update(Message::FetchPruneToggled(true));
        let _ = view.update(Message::FetchTagsToggled(true));
        let _ = view.update(Message::FetchPruneTagsToggled(false));
        let _ = view.update(Message::FetchRecurseSubmodulesToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "fetch".to_string(),
                "--progress".to_string(),
                "--prune".to_string(),
                "--prune-tags".to_string(),
            ]]
        );
    }

    #[test]
    fn test_pull_build_git_commands() {
        let mut view = ConsoleView::new(
            Action::Pull,
            PathBuf::from("."),
            PathBuf::from("."),
            None,
            false,
        );

        // 既定: --ff-only のみ ON
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--ff-only".to_string(),
            ]]
        );

        // --recurse-submodules を ON
        let _ = view.update(Message::PullRecurseSubmodulesToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--ff-only".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );

        // --rebase を ON にすると --ff-only は自動解除される
        let _ = view.update(Message::PullRebaseToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--rebase".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );

        // --autostash を ON / OFF できる（他オプションと独立）
        let _ = view.update(Message::PullAutostashToggled(true));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--rebase".to_string(),
                "--autostash".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );
        let _ = view.update(Message::PullAutostashToggled(false));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--rebase".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );

        // 実行完了後（Finished）はメッセージによる変更を無視する
        view.phase = ExecPhase::Finished {
            exit_code: 0,
            has_warning: false,
        };
        let _ = view.update(Message::PullFfOnlyToggled(true));
        let _ = view.update(Message::PullAutostashToggled(true));
        let _ = view.update(Message::PullRecurseSubmodulesToggled(false));
        assert_eq!(
            view.build_git_commands().unwrap(),
            vec![vec![
                "pull".to_string(),
                "--progress".to_string(),
                "--rebase".to_string(),
                "--recurse-submodules".to_string(),
            ]]
        );
    }

    #[test]
    fn test_detect_pull_conflict() {
        assert!(detect_pull_conflict(&[
            "CONFLICT (content): Merge conflict in src/main.rs".to_string(),
        ]));
        assert!(detect_pull_conflict(&[
            "\x1b[31mApplying autostash resulted in conflicts.\x1b[0m".to_string(),
        ]));
        assert!(!detect_pull_conflict(&[
            "Already up to date.".to_string(),
        ]));
    }

    #[test]
    fn test_pull_autostash_conflict_with_exit_code_zero_sets_flag() {
        let mut view = ConsoleView::new(
            Action::Pull,
            PathBuf::from("/tmp"),
            PathBuf::from("/tmp"),
            None,
            false,
        );
        assert!(matches!(view.mode, ConsoleMode::Pull { .. }));
        view.handle_stream_event(GitStreamEvent::AppendLine(
            "Applying autostash resulted in conflicts.".to_string(),
        ));
        view.handle_stream_event(GitStreamEvent::Finished {
            exit_code: 0,
            has_warning: true,
        });
        assert!(view.pull_conflict_detected);

        let mut ok_view = ConsoleView::new(
            Action::Pull,
            PathBuf::from("/tmp"),
            PathBuf::from("/tmp"),
            None,
            false,
        );
        ok_view.handle_stream_event(GitStreamEvent::AppendLine(
            "Already up to date.".to_string(),
        ));
        ok_view.handle_stream_event(GitStreamEvent::Finished {
            exit_code: 0,
            has_warning: false,
        });
        assert!(!ok_view.pull_conflict_detected);
    }
}
