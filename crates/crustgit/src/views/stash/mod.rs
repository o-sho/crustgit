//! Stash Manager 独立ウィンドウ UI モジュール。
//!
//! - `StashManagerApp` / `StashManagerState`: 独立ウィンドウ版 Stash Manager（一覧、変更ファイル一覧、Diff 起動、Apply / Pop / Create branch / Drop / Clear All）
//! - Create Stash モーダル（`CreateStashState`）は `crate::views::components::create_stash` へ切り出し済み。

mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::path::PathBuf;
use std::time::Instant;

use iced::widget::scrollable;
use iced::{Point, Size, Task};

use crate::git::command::strip_unc_prefix;
use crate::i18n::Lang;
use crate::settings::{AppSettings, DetectedTools, DiffMergeToolKind, detect_external_tools};

#[allow(unused_imports)]
pub use data::{
    format_stash_date, load_stash_detail_list, load_stash_files,
    parse_gitlink_paths_from_diff_tree_raw_z, parse_stash_list_z, parse_stash_show_z,
};

use data::{run_git_simple, run_stash_apply_or_pop};

/// Stash Manager 画面のデフォルトウィンドウ幅。
pub(super) const DEFAULT_WINDOW_WIDTH: f32 = 780.0;
/// Stash Manager 画面のデフォルトウィンドウ高さ。
pub(super) const DEFAULT_WINDOW_HEIGHT: f32 = 520.0;
/// Stash Manager 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 520.0;
/// Stash Manager 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 360.0;
/// 上ペイン（Stash 一覧）の固定行高（上下パディング込み）。
pub(super) const STASH_ROW_HEIGHT: f32 = 26.0;
/// 下ペイン（変更ファイル一覧）の固定行高（上下パディング込み）。
pub(super) const FILE_ROW_HEIGHT: f32 = 24.0;
/// 仮想スクロールの前後オーバースキャン行数。
pub(super) const VIRTUAL_OVERSCAN: usize = 3;

/// Stash Manager 用詳細 Stash エントリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashDetailEntry {
    /// Stash セレクタ（例: `stash@{0}`）。
    pub selector: String,
    /// Stash コミットハッシュ（`%H`）。
    pub hash: String,
    /// Stash メッセージ（`%gs`）。
    pub message: String,
    /// 整形済み作成日時（`yyyy/MM/dd HH:mm:ss`）。
    pub date_formatted: String,
}

/// 選択中の Stash に含まれる変更ファイル情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashChangedFile {
    /// ステータスコード（`M`, `A`, `D`, `R100` 等）。
    pub status_code: String,
    /// 変更後パス（または通常パス）。
    pub path: String,
    /// リネーム・コピー元のパス（`R` / `C` の場合のみ）。
    pub orig_path: Option<String>,
    /// `-u` オプションで保存された未追跡ファイル（`^3` ツリー由来）かどうか。
    pub is_untracked: bool,
    /// Submodule（gitlink / モード `160000`）かどうか。
    pub is_submodule: bool,
}

// ============================================================================
// Stash Manager モーダル
// ============================================================================

/// `apply` / `pop` 実行結果（成功またはコンフリクト発生）。
#[derive(Debug, Clone)]
pub enum ApplyOutcome {
    Success,
    Conflict,
}

/// `Create Branch from Stash` サブダイアログの状態。
#[derive(Debug, Clone)]
pub(super) struct StashBranchDialogState {
    /// ブランチ作成元の Stash セレクタ（例: `stash@{0}`）。
    pub(super) selector: String,
    /// `From: stash@{n}` 横のインフォアイコンに表示するツールチップ文字列。
    pub(super) tooltip: Option<String>,
    /// 入力中の新しいブランチ名。
    pub(super) branch_name: String,
}

/// Stash Manager 内の右クリックコンテキストメニュー対象。
#[derive(Debug, Clone)]
pub(super) enum StashContextTarget {
    /// 上ペインの Stash 行（インデックス）。
    Stash(usize),
    /// 下ペインの変更ファイル行（インデックス）。
    File(usize),
}

/// Stash Manager 内の右クリックコンテキストメニュー状態。
#[derive(Debug, Clone)]
pub(super) struct StashContextMenu {
    /// メニューを表示するウィンドウ内の座標。
    pub(super) position: Point,
    /// 右クリックされた対象（Stash または File）。
    pub(super) target: StashContextTarget,
}

/// `StashManagerState` 用のメッセージ。
#[derive(Debug, Clone)]
pub enum StashManagerMsg {
    /// Stash 一覧の非同期読み込み完了（リクエスト ID、結果）。
    ListLoaded(u64, Result<Vec<StashDetailEntry>, String>),
    /// 選択中 Stash の変更ファイル一覧の非同期読み込み完了（リクエスト ID、結果）。
    FilesLoaded(u64, Result<Vec<StashChangedFile>, String>),
    /// 上ペインで Stash 行が左クリックされた。
    SelectStash(usize),
    /// 下ペインで変更ファイル行が左クリックされた（ダブルクリックで Diff 起動）。
    SelectFile(usize),
    /// 上ペインで Stash 行が右クリックされた（コンテキストメニュー表示）。
    RightClickStash(usize),
    /// 下ペインで変更ファイル行が右クリックされた（コンテキストメニュー表示）。
    RightClickFile(usize),
    /// コンテキストメニュー外クリック等によるメニュー閉じ。
    CloseContextMenu,
    /// 上ペインの余白クリックによる Stash 選択解除。
    ClearStashSelection,
    /// 下ペインの余白クリックによるファイル選択解除。
    ClearFileSelection,
    /// ヘッダーの更新（Refresh）ボタン押下。
    Refresh,
    /// `git stash apply` / `pop` の非同期実行完了（リクエスト ID、pop かどうか、結果）。
    ApplyOrPopFinished(u64, bool, Result<ApplyOutcome, String>),
    /// コンテキストメニューから「Apply」が選択された。
    ContextApply(usize),
    /// コンテキストメニューから「Pop」が選択された。
    ContextPop(usize),
    /// コンテキストメニューから「Create branch...」が選択された（サブダイアログを開く）。
    ContextCreateBranch(usize),
    /// ブランチ作成ダイアログのブランチ名入力変更。
    BranchNameChanged(String),
    /// ブランチ作成ダイアログの確定（Create ボタンまたは Enter）。
    SubmitCreateBranch,
    /// ブランチ作成ダイアログのキャンセル。
    CancelCreateBranch,
    /// `git stash branch` の非同期実行完了。
    CreateBranchFinished(u64, Result<(), String>),
    /// コンテキストメニューから「Drop」が選択された（確認ダイアログを開く）。
    ContextDrop(usize),
    /// Drop 確認ダイアログで「Drop」が確定された。
    ConfirmDrop,
    /// Drop 確認ダイアログがキャンセルされた。
    CancelDrop,
    /// ヘッダーの「Clear All」ボタン押下（確認ダイアログを開く）。
    RequestClearAll,
    /// Clear All 確認ダイアログで「Clear All」が確定された。
    ConfirmClearAll,
    /// Clear All 確認ダイアログがキャンセルされた。
    CancelClearAll,
    /// `drop` / `clear` 等のリスト変更操作の非同期実行完了。
    MutateListFinished(u64, Result<(), String>),
    /// コンテキストメニューから「Diff」が選択された。
    ContextDiff(usize),
    /// 上ペイン（Stash 一覧）のスクロール位置変更。
    StashListScrolled(scrollable::Viewport),
    /// 下ペイン（変更ファイル一覧）のスクロール位置変更。
    FilesListScrolled(scrollable::Viewport),
}

/// `Stash Manager` の更新結果。
pub enum StashManagerOutcome {
    /// 継続表示。
    Open,
    /// 操作完了によりウィンドウを閉じる（コンフリクト時等の通知メッセージ付き）。
    Closed { info_notice: Option<String> },
    /// 共通エラーダイアログ表示を依頼する。
    ShowError(String),
}

/// Stash 一覧閲覧・変更ファイル確認・Apply/Pop/Branch/Drop/Clear 操作モーダル状態。
#[derive(Debug, Clone)]
pub struct StashManagerState {
    /// 対象 Git リポジトリの作業ディレクトリ。
    pub(super) working_dir: PathBuf,
    /// ヘッダー表示用の作業ディレクトリ文字列（UNC プレフィックス除去済みキャッシュ）。
    pub(super) working_dir_display: String,
    /// 読み込まれた Stash エントリ一覧。
    pub(super) stashes: Vec<StashDetailEntry>,
    /// 上ペインで選択中の Stash インデックス。
    pub(super) selected_stash_idx: Option<usize>,
    /// 選択中 Stash に含まれる変更ファイル一覧。
    pub(super) files: Vec<StashChangedFile>,
    /// 下ペインで選択中の変更ファイルインデックス。
    pub(super) selected_file_idx: Option<usize>,
    /// Stash 一覧を読み込み中かどうか。
    pub(super) loading_list: bool,
    /// 変更ファイル一覧を読み込み中かどうか。
    pub(super) loading_files: bool,
    /// Apply / Pop / Branch / Drop / Clear 等の変更系アクションを実行中かどうか。
    pub(super) loading_action: bool,
    /// Stash 一覧読み込みリクエストの世代管理 ID。
    pub(super) list_request_id: u64,
    /// 変更ファイル一覧読み込みリクエストの世代管理 ID。
    pub(super) files_request_id: u64,
    /// 変更系アクションリクエストの世代管理 ID。
    pub(super) action_request_id: u64,
    /// 「Create Branch from Stash」サブダイアログの表示状態。
    pub(super) create_branch_dialog: Option<StashBranchDialogState>,
    /// 「Drop Stash」確認ダイアログの対象セレクタ（`Some` で表示中）。
    pub(super) drop_confirm: Option<String>,
    /// 「Clear All Stashes」確認ダイアログの表示フラグ。
    pub(super) clear_confirm: bool,
    /// 現在のウィンドウサイズ（コンテキストメニューが画面外にはみ出さないようクランプする用）。
    pub(super) window_size: Size,
    /// 上ペインのスクロール Y オフセット（仮想スクロール用）。
    pub(super) stash_scroll_offset: f32,
    /// 上ペインのビューポート高さ（仮想スクロール用）。
    pub(super) stash_viewport_height: f32,
    /// 上ペインのスクロールコンテナ ID。
    pub(super) stash_scroll_id: iced::widget::Id,
    /// 下ペインのスクロール Y オフセット（仮想スクロール用）。
    pub(super) files_scroll_offset: f32,
    /// 下ペインのビューポート高さ（仮想スクロール用）。
    pub(super) files_viewport_height: f32,
    /// 下ペインのスクロールコンテナ ID。
    pub(super) files_scroll_id: iced::widget::Id,
    /// 表示中の右クリックコンテキストメニュー。
    pub(super) context_menu: Option<StashContextMenu>,
    /// ファイル行のダブルクリック判定用（最後にクリックしたインデックスと時刻）。
    pub(super) last_file_click: Option<(usize, Instant)>,
    /// 設定されている Diff/Merge ツール種別（BuiltIn / VSCode / WinMerge）。
    pub(super) tool_kind: DiffMergeToolKind,
    /// 環境で検出された外部ツールのパス情報。
    pub(super) detected_tools: DetectedTools,
}

impl StashManagerState {
    /// 新しい `StashManagerState` を生成し、初期 Stash 一覧の非同期読み込みタスクを返します。
    pub fn new(working_dir: PathBuf) -> (Self, Task<StashManagerMsg>) {
        let settings = AppSettings::load();
        let detected_tools = detect_external_tools();
        let working_dir_display = strip_unc_prefix(&working_dir).to_string_lossy().to_string();
        let mut state = Self {
            working_dir,
            working_dir_display,
            stashes: Vec::new(),
            selected_stash_idx: None,
            files: Vec::new(),
            selected_file_idx: None,
            loading_list: false,
            loading_files: false,
            loading_action: false,
            list_request_id: 0,
            files_request_id: 0,
            action_request_id: 0,
            create_branch_dialog: None,
            drop_confirm: None,
            clear_confirm: false,
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            stash_scroll_offset: 0.0,
            stash_viewport_height: 200.0,
            stash_scroll_id: iced::widget::Id::unique(),
            files_scroll_offset: 0.0,
            files_viewport_height: 240.0,
            files_scroll_id: iced::widget::Id::unique(),
            context_menu: None,
            last_file_click: None,
            tool_kind: settings.tool_kind,
            detected_tools,
        };
        let task = state.trigger_load_list();
        (state, task)
    }

    /// 親画面からウィンドウサイズを同期します（コンテキストメニューの端クランプ用）。
    pub fn set_window_size(&mut self, size: Size) {
        self.window_size = size;
    }

    /// Stash 一覧を非同期で再読み込みするタスクを生成します。
    pub(super) fn trigger_load_list(&mut self) -> Task<StashManagerMsg> {
        self.list_request_id += 1;
        let req_id = self.list_request_id;
        self.loading_list = true;
        let dir = self.working_dir.clone();
        Task::perform(async move { load_stash_detail_list(&dir) }, move |res| {
            StashManagerMsg::ListLoaded(req_id, res)
        })
    }

    /// 指定された Stash セレクタの変更ファイル一覧を非同期で読み込むタスクを生成します。
    pub(super) fn trigger_load_files(&mut self, selector: &str) -> Task<StashManagerMsg> {
        self.files_request_id += 1;
        let req_id = self.files_request_id;
        self.loading_files = true;
        self.files.clear();
        self.selected_file_idx = None;
        self.files_scroll_offset = 0.0;
        let dir = self.working_dir.clone();
        let sel = selector.to_string();
        Task::perform(async move { load_stash_files(&dir, &sel) }, move |res| {
            StashManagerMsg::FilesLoaded(req_id, res)
        })
    }

    /// 指定された Stash に対して `git stash apply` または `pop` を非同期実行するタスクを生成します。
    pub(super) fn trigger_apply_or_pop(
        &mut self,
        selector: &str,
        is_pop: bool,
    ) -> Task<StashManagerMsg> {
        self.action_request_id += 1;
        let req_id = self.action_request_id;
        self.loading_action = true;
        let dir = self.working_dir.clone();
        let sel = selector.to_string();
        Task::perform(
            async move {
                let subcmd = if is_pop { "pop" } else { "apply" };
                run_stash_apply_or_pop(&dir, subcmd, &sel)
            },
            move |res| StashManagerMsg::ApplyOrPopFinished(req_id, is_pop, res),
        )
    }

    /// 指定された Stash から新しいブランチを作成する（`git stash branch`）非同期タスクを生成します。
    pub(super) fn trigger_create_branch(
        &mut self,
        branch: &str,
        selector: &str,
    ) -> Task<StashManagerMsg> {
        self.action_request_id += 1;
        let req_id = self.action_request_id;
        self.loading_action = true;
        let dir = self.working_dir.clone();
        let args = vec![
            "stash".to_string(),
            "branch".to_string(),
            "--".to_string(),
            branch.to_string(),
            selector.to_string(),
        ];
        Task::perform(async move { run_git_simple(&dir, &args) }, move |res| {
            StashManagerMsg::CreateBranchFinished(req_id, res)
        })
    }

    /// 指定された Stash を削除する（`git stash drop`）非同期タスクを生成します。
    pub(super) fn trigger_drop(&mut self, selector: &str) -> Task<StashManagerMsg> {
        self.action_request_id += 1;
        let req_id = self.action_request_id;
        self.loading_action = true;
        let dir = self.working_dir.clone();
        let args = vec![
            "stash".to_string(),
            "drop".to_string(),
            "--".to_string(),
            selector.to_string(),
        ];
        Task::perform(async move { run_git_simple(&dir, &args) }, move |res| {
            StashManagerMsg::MutateListFinished(req_id, res)
        })
    }

    /// すべての Stash を削除する（`git stash clear`）非同期タスクを生成します。
    pub(super) fn trigger_clear_all(&mut self) -> Task<StashManagerMsg> {
        self.action_request_id += 1;
        let req_id = self.action_request_id;
        self.loading_action = true;
        let dir = self.working_dir.clone();
        let args = vec!["stash".to_string(), "clear".to_string()];
        Task::perform(async move { run_git_simple(&dir, &args) }, move |res| {
            StashManagerMsg::MutateListFinished(req_id, res)
        })
    }
}

// ============================================================================
// Stash Manager 独立ウィンドウアプリケーション
// ============================================================================

/// 独立ウィンドウ版 Stash Manager のメッセージ。
#[derive(Debug, Clone)]
pub enum StashManagerAppMsg {
    /// 内部の `StashManagerState` へ委譲するメッセージ。
    Inner(StashManagerMsg),
    /// ウィンドウリサイズイベント（メニュークランプ用）。
    WindowResized(Size),
    /// エラーダイアログの「Close」ボタン押下。
    DismissError,
    /// エラーダイアログの「Copy」ボタン押下。
    CopyError(String),
    /// 通知ダイアログの「Copy」ボタン押下。
    CopyNotice(String),
    /// 通知ダイアログの「Close」ボタン押下（ウィンドウを閉じる）。
    DismissNotice,
    /// `Escape` キー押下（エラー・通知ダイアログ → モーダル → コンテキストメニューの順に 1 段階閉じる）。
    EscapePressed,
    /// `F5` キー押下（モーダル非表示・非ビジー時のみ一覧更新）。
    Refresh,
}

/// 独立ウィンドウ版 Stash Manager アプリケーション状態。
pub struct StashManagerApp {
    /// Stash Manager 本体の UI・ビジネスロジック状態。
    pub(super) state: StashManagerState,
    /// UI 表示言語。
    pub(super) lang: Lang,
    /// 表示中のエラーダイアログメッセージ。
    pub(super) error_dialog: Option<String>,
    /// 表示中の通知ダイアログメッセージ（コンフリクト発生時など）。
    pub(super) notice_dialog: Option<String>,
}

impl StashManagerApp {
    /// ウィンドウアプリケーションを初期化し、初期ロードを実行します。
    fn new(working_dir: PathBuf) -> (Self, Task<StashManagerAppMsg>) {
        let settings = AppSettings::load();
        let (mut state, task) = StashManagerState::new(working_dir);
        state.set_window_size(Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT));
        let app = Self {
            state,
            lang: settings.language,
            error_dialog: None,
            notice_dialog: None,
        };
        (app, task.map(StashManagerAppMsg::Inner))
    }
}

/// Stash Manager を独立ウィンドウとして起動します（初期 `780 x 520` / 最小 `520 x 360`）。
pub fn run_stash_manager_view(working_dir: PathBuf) {
    crate::app_runner::run_app_with_subscription(
        "CrustGit - Stash Manager",
        crate::app_runner::WindowConfig::new(Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || StashManagerApp::new(working_dir.clone()),
        StashManagerApp::update,
        StashManagerApp::view,
        StashManagerApp::subscription,
    );
}
