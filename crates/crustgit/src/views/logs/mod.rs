//! Logs 画面（履歴・検索・コミット詳細・変更ファイル一覧）ビューモジュール。
//!
//! `docs/ui.md` 3節準拠の 3 ペイン構成（コミット一覧 / 詳細プレビュー / 変更ファイル一覧）と
//! 上部固定ヘッダー・検索・日付フィルタ・各種履歴改変アクションを提供します。


mod actions;
mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use iced::keyboard::{self, Modifiers};
use iced::widget::scrollable;
use iced::{Pixels, Point, Subscription, Task};

use crate::i18n::{tr, Lang, TextKey};
use crate::selection::SelectionState;
use crate::settings::AppSettings;
use crate::views::components::table_utils::{
    app_default_font, fit_text_with_ellipsis, FilesColTarget, FilesTableColumns,
};

use actions::{ActionResultSummary, LogsActionController, LogsActionMessage};
use data::{CommitEntry, LogFileChange, LogsHeaderSnapshot, MergedSubCommit, SearchKind};
use update::{listen_events_dragging, listen_events_idle};
use view::compute_target_dropdown_width;

/// 1回のログ取得で読み込むデフォルトのコミット件数。
const DEFAULT_LIMIT: usize = 1000;
/// `Copy Details` で一度に処理できるコミット件数の上限。
pub(super) const MAX_COPY_DETAILS_COMMITS: usize = 100;

/// Logs 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 800.0;
/// Logs 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 660.0;
/// Logs 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 780.0;
/// Logs 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 460.0;

/// リモート追跡ブランチと比較した際のコミット同期状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitSyncStatus {
    /// ローカルにのみ存在する未プッシュのコミット。
    Unpushed,
    /// リモートにのみ存在する未プルのコミット。
    Unpulled,
}

/// コミット一覧ペインにおける1行の高さ（px）。
const COMMIT_ROW_HEIGHT: f32 = 22.0;
/// 変更ファイル一覧ペインにおける1行の高さ（px）。
const FILE_ROW_HEIGHT: f32 = 22.0;
/// 仮想スクロール時に可視範囲の前後へ余分に描画するオーバースキャン行数。
const VIRTUAL_OVERSCAN_ROWS: usize = 3;

/// コミット一覧の表示モード。
#[derive(Debug, Clone, PartialEq, Eq)]
enum SpecialViewMode {
    /// 通常の履歴一覧表示。
    Normal,
    /// 指定コミットの前後（周辺）コミットを表示するモード。
    Surrounding(String),
    /// 指定マージコミットに取り込まれたサブコミット一覧を表示するモード。
    MergedCommits(String),
}

/// 特殊表示モード（周辺コミット／マージ内訳）突入時に一時退避するフィルタ・選択・スクロール条件。
#[derive(Debug, Clone, PartialEq)]
struct SavedLogFilters {
    search_kind: SearchKind,
    search_query: String,
    start_date: String,
    end_date: String,
    limit: usize,
    selected_hashes: Vec<String>,
    last_clicked_hash: Option<String>,
    scroll_offset_y: f32,
}

/// ログ一覧読み込み完了時の選択・スクロール復元方針。
#[derive(Debug, Clone)]
pub enum LogsLoadRestore {
    /// 指定インデックス（未指定時は先頭）を選択し、必要なら中央へスクロールする。
    SelectIndex(Option<usize>),
    /// 退避していた選択コミット（ハッシュ群）とスクロール位置を復元する。
    RestoreSelection {
        selected_hashes: Vec<String>,
        last_clicked_hash: Option<String>,
        scroll_offset_y: f32,
    },
}

/// 変更ファイル一覧のソート対象カラム。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSortColumn {
    /// ファイル名（`File` 列）。
    File,
    /// ディレクトリ名（`Directory` 列）。
    Directory,
}

/// テーブルソート方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    /// 昇順。
    Asc,
    /// 降順。
    Desc,
}

/// ドラッグリサイズ対象となるペイン境界スプリッター。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragTarget {
    /// 上段（コミット一覧）と中段（詳細）の境界。
    SplitTopMid,
    /// 中段（詳細）と下段（変更ファイル一覧）の境界。
    SplitMidBottom,
}

/// 右クリックで表示するコンテキストメニューの種類と表示位置。
#[derive(Debug, Clone)]
enum ContextMenuState {
    /// コミット一覧上の右クリックメニュー。
    Commit { pos: Point },
    /// 変更ファイル一覧上の右クリックメニュー。
    File { pos: Point },
}

/// 日付範囲ダイアログ内でカレンダーピッカーを紐づける対象フィールド。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatePickerTarget {
    /// 開始日（From）。
    Start,
    /// 終了日（To）。
    End,
}

/// カレンダー型日付ピッカーの表示状態。
#[derive(Debug, Clone)]
struct DatePickerState {
    /// 選択結果を反映する対象（開始日 / 終了日）。
    target: DatePickerTarget,
    /// 現在表示中の年。
    year: i32,
    /// 現在表示中の月（1〜12）。
    month: u32,
    /// 既に選択されている年月日（ハイライト表示用）。
    selected: Option<(i32, u32, u32)>,
}

/// 日付範囲指定ダイアログの入力状態。
#[derive(Debug, Clone)]
struct DateRangeDialogState {
    /// 開始日テキスト入力値（YYYY/MM/DD 等）。
    start_date: String,
    /// 終了日テキスト入力値（YYYY/MM/DD 等）。
    end_date: String,
    /// 開いているカレンダーピッカーの状態（閉じている場合は `None`）。
    picker: Option<DatePickerState>,
}

/// Export 処理の完了サマリー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSummary {
    /// エクスポート先のルートディレクトリ。
    pub dest_dir: PathBuf,
    /// エクスポートに成功したファイル数。
    pub exported_count: usize,
    /// エクスポートに失敗したファイル数。
    pub failed_count: usize,
    /// 最初に発生したエラーの詳細（失敗があった場合のみ `Some`）。
    pub first_error: Option<String>,
}

/// ステップ別操作結果モーダルの表示状態。
#[derive(Debug, Clone)]
struct ResultModalState {
    summary: ActionResultSummary,
    details_expanded: bool,
    copied: bool,
}

impl ResultModalState {
    fn new(summary: ActionResultSummary) -> Self {
        let has_detail = summary
            .detail_output
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let details_expanded = has_detail
            && matches!(
                summary.status.severity(),
                crate::views::ModalSeverity::Error | crate::views::ModalSeverity::Warning
            );
        Self {
            summary,
            details_expanded,
            copied: false,
        }
    }
}

/// Logs 画面で発生するすべての UI・非同期・キーボード・マウスイベント。
#[derive(Debug, Clone)]
pub enum Message {
    /// ヘッダー情報とコミットログを強制再読み込みする（F5 / 更新ボタン）。
    Refresh,
    /// ヘッダースナップショット（現在ブランチ・ブランチ一覧等）の非同期取得完了。
    HeaderLoaded(LogsHeaderSnapshot),
    /// コミットログ一覧および同期状態の非同期取得完了。
    LogsLoaded {
        req_id: u64,
        entries: Vec<CommitEntry>,
        sync_map: HashMap<String, CommitSyncStatus>,
        first_parent_hashes: HashSet<String>,
        restore: LogsLoadRestore,
    },
    /// 対象ブランチ・タグ（Target）の選択変更。
    TargetChanged(String),
    /// パスフィルタ範囲外のコミットも表示するかのチェックボックス切り替え。
    ShowOutOfScopeToggled(bool),
    /// 検索種別（Message / Author / Hash）の変更。
    SearchKindChanged(SearchKind),
    /// 検索クエリ文字列の入力変更。
    SearchQueryChanged(String),
    /// 検索入力欄での Enter 確定。
    SearchSubmitted,
    /// 検索クエリのクリアと再取得。
    ClearSearch,
    /// 日付範囲ダイアログを開く。
    OpenDateDialog,
    /// 日付範囲ダイアログの開始日入力変更。
    DateDialogStartChanged(String),
    /// 日付範囲ダイアログの終了日入力変更。
    DateDialogEndChanged(String),
    /// 日付範囲ダイアログの開始日クリア。
    DateDialogStartClear,
    /// 日付範囲ダイアログの終了日クリア。
    DateDialogEndClear,
    /// カレンダーピッカーを開く（開始日 / 終了日）。
    DatePickerOpen(DatePickerTarget),
    /// カレンダーピッカーを前月へ移動。
    DatePickerPrevMonth,
    /// カレンダーピッカーを翌月へ移動。
    DatePickerNextMonth,
    /// カレンダーピッカーで日付セルをクリック選択。
    DatePickerSelectDay(i32, u32, u32),
    /// カレンダーピッカーを閉じる。
    DatePickerClose,
    /// 日付範囲ダイアログの入力を確定してログを再取得する。
    DateDialogApply,
    /// 日付範囲ダイアログをキャンセルして閉じる。
    DateDialogClose,
    /// 日付フィルタをクリアしてログを再取得する。
    ClearDateFilter,
    /// コミット取得上限を増やして追加読み込みする。
    LoadMoreCommits,
    /// コミット行の左クリック（単一選択 / Ctrl・Shift 複数選択）。
    CommitClicked(usize),
    /// コミット行の右クリック（選択更新＋コンテキストメニュー表示）。
    CommitRightClicked(usize),
    /// 変更ファイル行の左クリック（シングルクリック選択 / ダブルクリックで Diff 起動）。
    FileClicked(usize),
    /// 変更ファイル行のダブルクリック（またはメニューからの Diff 起動）。
    FileDoubleClicked(usize),
    /// 変更ファイル行の右クリック（選択更新＋コンテキストメニュー表示）。
    FileRightClicked(usize),
    /// 変更ファイル一覧のフィルタ文字列変更。
    FileFilterChanged(String),
    /// 変更ファイル一覧のフィルタ文字列クリア。
    ClearFileFilter,
    /// マージコミットの手動解決差分のみ表示するかのトグル。
    MergeManualOnlyToggled(bool),
    /// 複数コミット選択時に最古選択コミットの親からの差分も含めるかのトグル。
    MultiIncludeParentToggled(bool),
    /// 選択中コミットの変更ファイル一覧・マージサブコミット取得完了。
    CommitFilesLoaded {
        req_id: u64,
        files: Vec<LogFileChange>,
        merged_subs: Vec<MergedSubCommit>,
    },
    /// 選択コミットの祖先・第1親本線判定キャッシュの非同期取得完了。
    AncestorCacheLoaded {
        request_id: u64,
        key: Vec<String>,
        all_ancestors: bool,
        any_ancestor: bool,
        single_on_first_parent: bool,
    },
    /// コンテキストメニューを閉じる。
    CloseContextMenu,
    /// 指定コミットの周辺コミット表示モードへ切り替え。
    ShowSurrounding(String),
    /// 指定マージコミットの取り込みコミット一覧表示モードへ切り替え。
    ShowMergedCommits(String),
    /// 選択中コミットの指定親コミットへ移動（一覧内にない場合は周辺表示へフォールバック）。
    MoveToParentCommit(String),
    /// 特殊表示モードから通常のログ一覧表示へ戻る。
    BackToNormalLogs,
    /// コミットハッシュやファイルパスをクリップボードへコピー。
    CopyHash(String),
    /// 選択中コミットの詳細情報を整形してコピーするための非同期取得開始。
    CopyDetailsSelected,
    /// 整形済みコミット詳細文字列をクリップボードへ書き込む。
    CopyDetails(String),
    /// コミット詳細のクリップボード書き込み完了通知。
    CopyDetailsFinished,
    /// 全コミットを選択する（Ctrl+A / Cmd+A）。
    SelectAllCommits,
    /// 上下キーでコミット選択を移動する（-1: 上, +1: 下）。
    MoveCommitSelection(i32),
    /// Revert アクションモーダルを開く。
    OpenActionRevert,
    /// Reset アクションモーダルを開く。
    OpenActionReset,
    /// Cherry-pick アクションモーダルを開く。
    OpenActionCherryPick,
    /// ブランチ作成アクションモーダルを開く。
    OpenActionCreateBranch,
    /// コミットメッセージ編集アクションモーダルを開く。
    #[allow(clippy::enum_variant_names)]
    OpenActionEditMessage,
    /// タグ作成アクションモーダルを開く。
    OpenActionCreateTag,
    /// タグ削除アクションモーダルを開く。
    OpenActionDeleteTag,
    /// 選択ファイルの復元アクションモーダルを開く。
    OpenActionRestoreFiles,
    /// 選択ファイルをユーザが指定したフォルダへエクスポートする。
    ExportSelectedFiles,
    /// エクスポート先フォルダ選択ダイアログの結果通知。
    ExportFolderPicked {
        full_hash: String,
        paths: Vec<String>,
        dest_dir: Option<PathBuf>,
    },
    /// 非同期エクスポート処理の完了通知。
    ExportFinished(Result<ExportSummary, String>),
    /// 選択ファイルの親ディレクトリを OS のファイラで開く。
    OpenContainingFolder,
    /// 選択ファイルの履歴を別ウィンドウの Logs 画面で開く。
    OpenFileHistory(String),
    /// 選択ファイルの指定コミット時点での Blame（`git gui blame`）を起動する。
    BlameSelectedFile(String),
    /// 非同期 Blame 起動処理の完了通知。
    BlameFinished(Result<(), String>),
    /// 履歴改変アクションコントローラ（`LogsActionController`）からのメッセージ。
    ActionMsg(LogsActionMessage),
    /// 結果モーダル内の詳細出力表示を切り替える。
    ToggleResultDetails,
    /// 結果モーダルの内容（サマリー・ステップ・詳細出力）をクリップボードへコピー。
    CopyResultSummary,
    /// 結果モーダルから Changes 画面を起動する。
    OpenChangesFromResult,
    /// 結果モーダルを閉じる。
    CloseResultModal,
    /// 通知ダイアログの本文をクリップボードへコピー。
    CopyNotice,
    /// 通知ダイアログを閉じる。
    CloseNotice,
    /// Esc キー押下（最前面のオーバーレイ／モーダルを1段階閉じる）。
    EscapePressed,
    /// Enter キー押下（他モーダル非表示時に結果モーダルを閉じる）。
    EnterPressed,
    /// キーボード修飾キー（Ctrl / Shift / Alt 等）の状態変化。
    ModifiersChanged(Modifiers),
    /// マウスカーソル移動（スプリッタードラッグやメニュー表示位置に使用）。
    CursorMoved(Point),
    /// ペイン境界スプリッターの押下開始。
    SplitterPressed(DragTarget),
    /// マウス左ボタン解放（ドラッグ終了）。
    MouseReleased,
    /// ウィンドウリサイズ（メッセージ列の省略幅計算・仮想スクロール高さに使用）。
    WindowResized(iced::Size),
    /// ウィンドウの閉じるボタン押下（実行中はクローズをブロック）。
    WindowCloseRequested(iced::window::Id),
    /// 上段コミット一覧のスクロール位置・ビューポートサイズ変化。
    CommitsScrolled(scrollable::Viewport),
    /// 下段変更ファイル一覧のスクロール位置・ビューポートサイズ変化。
    FilesScrolled(scrollable::Viewport),
    /// 変更ファイル一覧のカラム境界押下（ダブルクリックで最大幅展開、ドラッグで幅調整）。
    FilesColHandlePressed(FilesColTarget),
    /// 変更ファイル一覧のカラムヘッダークリック（ソート切り替え）。
    FilesSortClicked(FileSortColumn),
}

impl std::fmt::Display for SearchKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SearchKind::Message => write!(f, "Message"),
            SearchKind::Author => write!(f, "Author"),
            SearchKind::Hash => write!(f, "Hash"),
            SearchKind::Path => write!(f, "Path"),
        }
    }
}

/// Target ドロップダウン用の表示オプション（元値と末尾省略済みラベルを分離保持）。
#[derive(Debug, Clone)]
struct TargetOption {
    value: String,
    label: String,
}

impl PartialEq for TargetOption {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for TargetOption {}

impl std::fmt::Display for TargetOption {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}


/// Logs 画面のアプリケーション状態全体を保持する構造体。
pub struct LogsViewApp {
    /// Git リポジトリのルート作業ディレクトリ。
    working_dir: PathBuf,
    /// ヘッダー表示用にキャッシュした対象パス文字列。
    anchor_path_display: String,
    /// `working_dir` からの相対パス（リポジトリルートの場合は空文字）。
    rel_anchor: String,
    /// UI 表示言語。
    lang: Lang,
    /// アプリケーション設定（外部 Diff ツール等）。
    settings: AppSettings,
    /// 上部ヘッダーに表示するリポジトリ状態スナップショット。
    header: LogsHeaderSnapshot,
    /// 現在ログを表示している対象リファレンス（ブランチ名・タグ・HEAD 等）。
    target_ref: String,
    /// パスフィルタ範囲外のコミットも表示するかどうか。
    show_out_of_scope: bool,
    /// 検索対象種別（Message / Author / Hash）。
    search_kind: SearchKind,
    /// 検索クエリ文字列。
    search_query: String,
    /// 日付フィルタ開始日。
    start_date: String,
    /// 日付フィルタ終了日。
    end_date: String,
    /// 特殊表示モード突入時に一時退避した検索・日付フィルタ条件。
    saved_filters: Option<SavedLogFilters>,
    /// 現在のコミット取得上限件数。
    limit: usize,
    /// 現在の表示モード（通常 / 周辺コミット / マージコミット内訳）。
    special_mode: SpecialViewMode,
    /// 取得済みのコミット一覧。
    commits: Vec<CommitEntry>,
    /// コミットハッシュごとの同期状態（Unpushed / Unpulled）。
    sync_map: HashMap<String, CommitSyncStatus>,
    /// 対象ブランチの第1親本線に含まれるコミットハッシュ集合。
    first_parent_hashes: HashSet<String>,
    /// 上段コミット一覧の選択状態。
    commit_selection: SelectionState,
    /// 下段ファイル一覧の選択状態。
    file_selection: SelectionState,
    /// 選択中コミットの変更ファイル一覧。
    commit_files: Vec<LogFileChange>,
    /// 単一マージコミット選択時の取り込みサブコミット一覧。
    merged_sub_commits: Vec<MergedSubCommit>,
    /// 下段ファイル一覧のパスフィルタ文字列。
    file_filter: String,
    /// マージコミット選択時に手動解決差分のみを表示するかどうか。
    merge_manual_only: bool,
    /// 複数コミット選択時に最古選択コミットの親（`oldest^1`）からの差分も含めるかどうか。
    multi_include_parent: bool,
    /// コミットログの非同期読み込み中フラグ。
    is_loading_logs: bool,
    /// 変更ファイル一覧の非同期読み込み中フラグ。
    is_loading_files: bool,
    /// 非同期エクスポート処理の実行中フラグ。
    is_exporting: bool,
    /// `Copy Details` の非同期一括取得処理の実行中フラグ。
    is_copying_details: bool,
    /// コミットログ取得リクエストの世代 ID（古いレスポンス破棄用）。
    logs_req_id: u64,
    /// 変更ファイル取得リクエストの世代 ID（古いレスポンス破棄用）。
    files_req_id: u64,
    /// 履歴改変アクション（Revert / Reset / Cherry-pick 等）の制御コントローラ。
    action_ctrl: LogsActionController,
    /// 祖先・第1親本線判定リクエストの世代 ID（古いレスポンス破棄用）。
    ancestor_request_id: u64,
    /// 表示中の右クリックコンテキストメニュー。
    context_menu: Option<ContextMenuState>,
    /// 表示中の日付範囲指定ダイアログ。
    date_dialog: Option<DateRangeDialogState>,
    /// 表示中の通知・エラーダイアログメッセージ。
    notice_dialog: Option<String>,
    /// 表示中のステップ別操作結果モーダル。
    result_modal: Option<ResultModalState>,
    /// 現在のキーボード修飾キー状態。
    modifiers: Modifiers,
    /// ドラッグ中のスプリッター種別。
    dragging: Option<DragTarget>,
    /// 上段（コミット一覧）ペインの高さ（px）。
    top_pane_height: f32,
    /// 中段（コミット詳細）ペインの高さ（px）。
    mid_pane_height: f32,
    /// 現在のウィンドウ幅（px）。
    window_width: f32,
    /// 現在のウィンドウ高さ（px）。
    window_height: f32,
    /// Target ドロップダウンの算出済み表示幅（px）。
    target_dropdown_width: f32,
    /// 末尾省略済み Target ドロップダウン候補一覧キャッシュ。
    cached_target_options: Vec<TargetOption>,
    /// 末尾省略済み 選択中 Target キャッシュ。
    cached_selected_target: TargetOption,
    /// 上段コミット一覧のスクロール領域 ID。
    commits_scroll_id: iced::widget::Id,
    /// 上段コミット一覧の縦スクロールオフセット（px）。
    commits_scroll_offset_y: f32,
    /// 上段コミット一覧のビューポート高さ（px）。
    commits_viewport_height: f32,
    /// 下段変更ファイル一覧のスクロール領域 ID。
    files_scroll_id: iced::widget::Id,
    /// 下段変更ファイル一覧の縦スクロールオフセット（px）。
    files_scroll_offset_y: f32,
    /// 下段変更ファイル一覧のビューポート高さ（px）。
    files_viewport_height: f32,
    /// 下段変更ファイル一覧のカラム幅・横スクロール同期管理（将来のテーブルコントロール置換用分離モジュール）。
    files_table_cols: FilesTableColumns,
    /// `file_filter` 適用後の `commit_files` インデックスキャッシュ。
    cached_filtered_files: Vec<usize>,
    /// 変更ファイル一覧のソート状態（`None` は取得時のフルパス昇順）。
    file_sort: Option<(FileSortColumn, SortDirection)>,
    /// ファイル行のダブルクリック判定用（前回クリックした行インデックスと時刻）。
    last_file_click: Option<(usize, Instant)>,
}

impl LogsViewApp {
    /// `LogsViewApp` を初期化し、初回のヘッダー・ログ取得タスクを返します。
    fn new(working_dir: PathBuf, anchor_path: PathBuf, initial_target: Option<String>) -> (Self, Task<Message>) {
        let settings = AppSettings::load();
        let lang = settings.language;
        // 作業ディレクトリからの相対パスを算出し、パス区切りを '/' に統一する
        let rel_anchor = anchor_path
            .strip_prefix(&working_dir)
            .ok()
            .and_then(|p| p.to_str())
            .unwrap_or("")
            .replace('\\', "/");
        let target_ref = initial_target.unwrap_or_else(|| "HEAD".to_string());

        let anchor_path_display = anchor_path.to_string_lossy().into_owned();
        let mut app = Self {
            working_dir,
            anchor_path_display,
            rel_anchor,
            lang,
            settings,
            header: LogsHeaderSnapshot::default(),
            target_ref,
            show_out_of_scope: false,
            search_kind: SearchKind::Message,
            search_query: String::new(),
            start_date: String::new(),
            end_date: String::new(),
            saved_filters: None,
            limit: DEFAULT_LIMIT,
            special_mode: SpecialViewMode::Normal,
            commits: Vec::new(),
            sync_map: HashMap::new(),
            first_parent_hashes: HashSet::new(),
            commit_selection: SelectionState::default(),
            file_selection: SelectionState::default(),
            commit_files: Vec::new(),
            merged_sub_commits: Vec::new(),
            file_filter: String::new(),
            merge_manual_only: false,
            multi_include_parent: false,
            is_loading_logs: true,
            is_loading_files: false,
            is_exporting: false,
            is_copying_details: false,
            logs_req_id: 0,
            files_req_id: 0,
            action_ctrl: LogsActionController::new(),
            ancestor_request_id: 0,
            context_menu: None,
            date_dialog: None,
            notice_dialog: None,
            result_modal: None,
            modifiers: Modifiers::default(),
            dragging: None,
            top_pane_height: 190.0,
            mid_pane_height: 145.0,
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            target_dropdown_width: 320.0,
            cached_target_options: Vec::new(),
            cached_selected_target: TargetOption {
                value: String::new(),
                label: String::new(),
            },
            commits_scroll_id: iced::widget::Id::unique(),
            commits_scroll_offset_y: 0.0,
            commits_viewport_height: 260.0,
            files_scroll_id: iced::widget::Id::unique(),
            files_scroll_offset_y: 0.0,
            files_viewport_height: 260.0,
            files_table_cols: FilesTableColumns::new(DEFAULT_WINDOW_WIDTH),
            cached_filtered_files: Vec::new(),
            file_sort: None,
            last_file_click: None,
        };
        // 起動直後にヘッダー情報とコミット一覧を並列取得する
        app.rebuild_target_options_cache();
        let task = app.trigger_refresh_all();
        (app, task)
    }

    /// キーボードショートカット・マウス移動・ウィンドウリサイズ等のグローバルイベントを購読します。
    fn subscription(&self) -> Subscription<Message> {
        // キーボードイベント購読: F5(更新), Esc(閉じる), 上下矢印(選択移動), Ctrl/Cmd+A(全選択), 修飾キー追跡
        let kb = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            } => Some(Message::EscapePressed),
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Enter),
                ..
            } => Some(Message::EnterPressed),
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::F5),
                ..
            } => Some(Message::Refresh),
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::ArrowUp),
                ..
            } => Some(Message::MoveCommitSelection(-1)),
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::ArrowDown),
                ..
            } => Some(Message::MoveCommitSelection(1)),
            keyboard::Event::KeyPressed {
                key: keyboard::Key::Character(ref c),
                modifiers,
                ..
            } if modifiers.command() && c.eq_ignore_ascii_case("a") => {
                Some(Message::SelectAllCommits)
            }
            keyboard::Event::KeyPressed { modifiers, .. } => {
                Some(Message::ModifiersChanged(modifiers))
            }
            _ => None,
        });
        // マウス・ウィンドウイベント購読: 通常時は CursorMoved を座標保存のみに留めて再構築を抑止し、
        // スプリッター / カラム境界のドラッグ中のみ CursorMoved・ButtonReleased(Left) を流す。
        let is_dragging = self.dragging.is_some() || self.files_table_cols.dragging.is_some();
        let ms = if is_dragging {
            iced::event::listen_with(listen_events_dragging)
        } else {
            iced::event::listen_with(listen_events_idle)
        };
        let close_sub = iced::window::close_requests().map(Message::WindowCloseRequested);
        Subscription::batch([kb, ms, close_sub])
    }

    /// 現在選択中のコミットのフルハッシュ一覧と `last_clicked` に対応するハッシュを返します。
    fn capture_commit_selection(&self) -> (Vec<String>, Option<String>) {
        let mut indices: Vec<usize> = self.commit_selection.selected.iter().copied().collect();
        indices.sort_unstable();
        let selected_hashes = indices
            .into_iter()
            .filter_map(|i| self.commits.get(i).map(|c| c.full_hash.clone()))
            .collect();
        let last_clicked_hash = self
            .commit_selection
            .last_clicked
            .and_then(|i| self.commits.get(i))
            .map(|c| c.full_hash.clone());
        (selected_hashes, last_clicked_hash)
    }

    /// Target ドロップダウンの幅および末尾省略済みオプション一覧キャッシュを再構築します。
    fn rebuild_target_options_cache(&mut self) {
        let has_scope_checkbox = !self.rel_anchor.is_empty();
        let in_special_mode = self.special_mode != SpecialViewMode::Normal;
        let width = compute_target_dropdown_width(
            self.window_width,
            has_scope_checkbox,
            tr(self.lang, TextKey::ShowOutOfScope),
            in_special_mode,
            tr(self.lang, TextKey::ExitFocusedView),
        );
        self.target_dropdown_width = width;
        // padding([3, 8]) の左右合計 16px + 右端の矢印アイコン領域 24px を差し引いた幅で省略する
        let text_max_w = (width - 40.0).max(40.0);
        let font = app_default_font();
        let size = Pixels(13.0);

        let mut raw_options = self.header.branches.clone();
        if !raw_options.contains(&self.target_ref) {
            raw_options.insert(0, self.target_ref.clone());
        }

        self.cached_target_options = raw_options
            .into_iter()
            .map(|value| {
                let label = fit_text_with_ellipsis(&value, text_max_w, font, size);
                TargetOption { value, label }
            })
            .collect();

        let selected_label = fit_text_with_ellipsis(&self.target_ref, text_max_w, font, size);
        self.cached_selected_target = TargetOption {
            value: self.target_ref.clone(),
            label: selected_label,
        };
    }

    /// 選択中のコミットを古い順（リスト下側→上側）に並べて返します。
    ///
    /// Cherry-pick や詳細コピーなどで時系列順が必要な処理で使用します。
    fn selected_commits_oldest_to_newest(&self) -> Vec<&CommitEntry> {
        let mut indices: Vec<usize> = self.commit_selection.selected.iter().copied().collect();
        indices.sort_unstable();
        indices
            .into_iter()
            .rev()
            .filter_map(|i| self.commits.get(i))
            .collect()
    }

    /// いずれかのモーダルダイアログ（日付範囲・アクション・結果・通知）が開いているかを返します。
    fn has_open_modal(&self) -> bool {
        self.date_dialog.is_some()
            || self.action_ctrl.has_open_modal()
            || self.result_modal.is_some()
            || self.notice_dialog.is_some()
    }

    /// 履歴改変アクション・エクスポート・詳細コピー処理が実行中かを返します。
    fn is_busy(&self) -> bool {
        self.action_ctrl.is_busy() || self.is_exporting || self.is_copying_details
    }
}

/// Logs ウィンドウを起動します。
pub fn run_logs_view(working_dir: PathBuf, anchor_path: PathBuf, target_ref: Option<String>) {
    let _ = iced::application(
        move || LogsViewApp::new(working_dir.clone(), anchor_path.clone(), target_ref.clone()),
        LogsViewApp::update,
        LogsViewApp::view,
    )
    .title("CrustGit - Logs")
    .subscription(LogsViewApp::subscription)
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        exit_on_close_request: false,
        ..Default::default()
    })
    .settings({
        let (app_fonts, default_font) = crate::fonts::load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &LogsViewApp| t.clone()
    })
    .run();
}
