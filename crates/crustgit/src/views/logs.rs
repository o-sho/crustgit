//! Logs 画面（履歴・検索・コミット詳細・変更ファイル一覧）ビューモジュール。
//!
//! `docs/ui.md` 3節準拠の 3 ペイン構成（コミット一覧 / 詳細プレビュー / 変更ファイル一覧）と
//! 上部固定ヘッダー・検索・日付フィルタ・各種履歴改変アクションを提供します。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use iced::keyboard::{self, Modifiers};
use iced::mouse;
use iced::widget::{
    button, checkbox, column, container, mouse_area, pick_list, row, rule, scrollable, space,
    stack, text, text_input, Column, Row, Space,
};
use iced::{Alignment, Background, Border, Element, Length, Pixels, Point, Subscription, Task};

use crate::fonts::{icons, ICON_FONT};
use crate::i18n::{tr, Lang, TextKey};
use crate::selection::SelectionState;
use crate::settings::{AppSettings, DiffMergeToolKind};
use crate::views::diff_view::{launch_external_diff, spawn_builtin_diff, DiffRequest};
use crate::views::logs_actions::{LogsActionController, LogsActionMessage, LogsActionOutcome};
use crate::views::logs_data::{
    fetch_branch_divergence_sets, fetch_commit_file_changes, fetch_commit_logs,
    fetch_first_parent_hashes, fetch_logs_header_snapshot, fetch_merge_resolution_file_changes,
    fetch_merged_commit_entries, fetch_merged_subcommits, fetch_surrounding_commits, is_remote_ref,
    resolve_upstream_branch, CommitEntry, LogFileChange, LogsHeaderSnapshot, MergedSubCommit,
    RefBadge, SearchKind,
};
use crate::views::table_utils::{
    app_default_font, col_resize_handle, ellipsized_text, fit_text_with_ellipsis,
    measure_text_width, FilesColTarget, FilesTableColumns,
};
use crate::views::{
    badge_container, compute_fixed_virtual_window, icon_menu_button, info_tooltip,
    load_last_cursor, store_last_cursor,
};

/// 1回のログ取得で読み込むデフォルトのコミット件数。
const DEFAULT_LIMIT: usize = 1000;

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
    /// モーダル背景クリック吸収用の何もしないメッセージ。
    Noop,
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
    /// 通知ダイアログの本文をクリップボードへコピー。
    CopyNotice,
    /// 通知ダイアログを閉じる。
    CloseNotice,
    /// Esc キー押下（最前面のオーバーレイ／モーダルを1段階閉じる）。
    EscapePressed,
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

/// ウィンドウ幅と同列要素の実測幅から、Target ドロップダウンの適切な幅（px）を算出します。
fn compute_target_dropdown_width(
    window_width: f32,
    has_scope_checkbox: bool,
    scope_label: &str,
    in_special_mode: bool,
    exit_label: &str,
) -> f32 {
    let font = app_default_font();
    let header_padding_x = 24.0;
    let target_label_w = measure_text_width("Target:", font, Pixels(13.0));
    let mut used = header_padding_x + target_label_w + 8.0;

    if has_scope_checkbox {
        let cb_text_w = measure_text_width(scope_label, font, Pixels(13.0));
        // spacing(8) + checkbox(15) + inner_spacing(8) + text + 安全余白(8)
        used += 8.0 + 15.0 + 8.0 + cb_text_w + 8.0;
    }

    if in_special_mode {
        let exit_text_w = measure_text_width(exit_label, font, Pixels(12.0));
        // spacing(8) + button padding_x(16) + text + 安全余白(8)
        used += 8.0 + 16.0 + exit_text_w + 8.0;
    }

    let available = (window_width - used).max(120.0);
    let preferred_max = if has_scope_checkbox { 320.0 } else { 360.0 };
    if available < 180.0 {
        available
    } else {
        available.clamp(180.0, preferred_max)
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
            logs_req_id: 0,
            files_req_id: 0,
            action_ctrl: LogsActionController::new(),
            ancestor_request_id: 0,
            context_menu: None,
            date_dialog: None,
            notice_dialog: None,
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
        Subscription::batch([kb, ms])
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

    /// 特殊表示モードへ切り替え、現在の検索・日付フィルタ・上限・選択・スクロール位置を一時退避します。
    fn enter_special_view_mode(&mut self, mode: SpecialViewMode) {
        self.special_mode = mode;
        self.rebuild_target_options_cache();
        if self.saved_filters.is_none() {
            let (selected_hashes, last_clicked_hash) = self.capture_commit_selection();
            self.saved_filters = Some(SavedLogFilters {
                search_kind: self.search_kind,
                search_query: std::mem::take(&mut self.search_query),
                start_date: std::mem::take(&mut self.start_date),
                end_date: std::mem::take(&mut self.end_date),
                limit: self.limit,
                selected_hashes,
                last_clicked_hash,
                scroll_offset_y: self.commits_scroll_offset_y,
            });
        } else {
            self.search_query.clear();
            self.start_date.clear();
            self.end_date.clear();
        }
    }

    /// 特殊表示モード突入前に退避していた検索・日付フィルタと上限を復元し、退避情報を返します。
    fn restore_saved_filters(&mut self) -> Option<SavedLogFilters> {
        let saved = self.saved_filters.take()?;
        self.search_kind = saved.search_kind;
        self.search_query = saved.search_query.clone();
        self.start_date = saved.start_date.clone();
        self.end_date = saved.end_date.clone();
        self.limit = saved.limit;
        Some(saved)
    }

    /// 指定コミットの前後（周辺）コミット表示モードへ切り替え、非同期取得タスクを返します。
    fn show_surrounding_commits(&mut self, center_hash: String) -> Task<Message> {
        self.enter_special_view_mode(SpecialViewMode::Surrounding(center_hash.clone()));
        let scroll_reset_task = self.reset_commits_scroll();
        self.is_loading_logs = true;
        self.logs_req_id += 1;
        let req_id = self.logs_req_id;
        let wd = self.working_dir.clone();
        let target = self.target_ref.clone();
        let fetch_task = Task::perform(
            async move {
                let (entries, center_idx) = fetch_surrounding_commits(&wd, &target, &center_hash)
                    .unwrap_or_else(|_| (Vec::new(), None));
                let upstream = resolve_upstream_branch(&wd, &target);
                let is_remote = is_remote_ref(&wd, &target);
                let (unpushed, unpulled) =
                    fetch_branch_divergence_sets(&wd, &target, upstream.as_deref(), is_remote);
                let mut sync_map = HashMap::new();
                for h in unpushed {
                    sync_map.insert(h, CommitSyncStatus::Unpushed);
                }
                for h in unpulled {
                    sync_map.insert(h, CommitSyncStatus::Unpulled);
                }
                let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, None);
                (req_id, entries, sync_map, first_parent_hashes, center_idx)
            },
            |(req_id, entries, sync_map, first_parent_hashes, center_idx)| Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore: LogsLoadRestore::SelectIndex(center_idx),
            },
        );
        Task::batch([scroll_reset_task, fetch_task])
    }

    /// 通常モードへ戻し、ヘッダースナップショットとコミットログ全体を再取得します。
    fn trigger_refresh_all(&mut self) -> Task<Message> {
        self.special_mode = SpecialViewMode::Normal;
        let _ = self.restore_saved_filters();
        self.rebuild_target_options_cache();
        self.ancestor_request_id += 1;
        self.action_ctrl.invalidate_cache();
        let wd = self.working_dir.clone();
        let header_task = Task::perform(
            async move { fetch_logs_header_snapshot(&wd) },
            Message::HeaderLoaded,
        );
        let logs_task = self.trigger_fetch_logs(true);
        Task::batch([header_task, logs_task])
    }

    /// 上段コミット一覧のスクロール位置を先頭へリセットします。
    fn reset_commits_scroll(&mut self) -> Task<Message> {
        self.commits_scroll_offset_y = 0.0;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    /// 上段コミット一覧を指定した縦スクロールオフセット（範囲内クランプ済み）へ移動します。
    fn scroll_commits_to_offset(&mut self, offset_y: f32) -> Task<Message> {
        let vp_h = self
            .commits_viewport_height
            .max(self.top_pane_height)
            .max(100.0);
        let max_y = ((self.commits.len() as f32 * COMMIT_ROW_HEIGHT) - vp_h).max(0.0);
        let target_y = offset_y.clamp(0.0, max_y);
        self.commits_scroll_offset_y = target_y;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: target_y },
        )
    }

    /// 指定インデックスのコミットが可視範囲（中央付近）に入るようスクロールします。
    fn scroll_commits_to_index(&mut self, index: usize) -> Task<Message> {
        let vp_h = self
            .commits_viewport_height
            .max(self.top_pane_height)
            .max(100.0);
        let target_y =
            compute_commit_scroll_offset(index, self.commits.len(), COMMIT_ROW_HEIGHT, vp_h);
        self.commits_scroll_offset_y = target_y;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: target_y },
        )
    }

    /// 下段変更ファイル一覧のスクロール位置を先頭へリセットします。
    fn reset_files_scroll(&mut self) -> Task<Message> {
        self.files_scroll_offset_y = 0.0;
        Task::batch([
            iced::widget::operation::scroll_to(
                self.files_scroll_id.clone(),
                iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
            ),
            self.files_table_cols.reset_scroll_x(),
        ])
    }

    /// 現在のフィルタ条件（Target・検索・日付・スコープ）でコミットログと同期状態を非同期取得します。
    fn trigger_fetch_logs(&mut self, reset_limit: bool) -> Task<Message> {
        self.trigger_fetch_logs_with_restore(
            reset_limit,
            reset_limit,
            LogsLoadRestore::SelectIndex(Some(0)),
        )
    }

    /// 復元方針を指定して、現在のフィルタ条件でコミットログと同期状態を非同期取得します。
    fn trigger_fetch_logs_with_restore(
        &mut self,
        reset_limit: bool,
        reset_scroll: bool,
        restore: LogsLoadRestore,
    ) -> Task<Message> {
        self.special_mode = SpecialViewMode::Normal;
        self.rebuild_target_options_cache();
        if reset_limit {
            self.limit = DEFAULT_LIMIT;
        }
        let scroll_reset_task = if reset_scroll {
            self.reset_commits_scroll()
        } else {
            Task::none()
        };
        self.is_loading_logs = true;
        // 世代 ID をインクリメントし、古い非同期レスポンスを無視できるようにする
        self.logs_req_id += 1;
        let req_id = self.logs_req_id;
        let wd = self.working_dir.clone();
        let target = self.target_ref.clone();
        // 「範囲外を表示」がオフかつ対象がサブパス指定の場合はパスフィルタを有効化
        let path_filter = if !self.show_out_of_scope && !self.rel_anchor.is_empty() {
            Some(self.rel_anchor.clone())
        } else {
            None
        };
        let search_kind = self.search_kind;
        let search_query = self.search_query.clone();
        let start_date = if self.start_date.is_empty() {
            None
        } else {
            Some(self.start_date.clone())
        };
        let end_date = if self.end_date.is_empty() {
            None
        } else {
            Some(self.end_date.clone())
        };
        let limit = self.limit;

        let show_out = self.show_out_of_scope;
        let fetch_task = Task::perform(
            async move {
                let entries = fetch_commit_logs(
                    &wd,
                    &target,
                    limit,
                    start_date.as_deref(),
                    end_date.as_deref(),
                    search_kind,
                    &search_query,
                    show_out,
                    path_filter.as_deref(),
                )
                .unwrap_or_default();
                // リモート追跡ブランチとの差分（未プッシュ / 未プル）を計算する
                let upstream = resolve_upstream_branch(&wd, &target);
                let is_remote = is_remote_ref(&wd, &target);
                let (unpushed, unpulled) =
                    fetch_branch_divergence_sets(&wd, &target, upstream.as_deref(), is_remote);
                let mut sync_map = HashMap::new();
                for h in unpushed {
                    sync_map.insert(h, CommitSyncStatus::Unpushed);
                }
                for h in unpulled {
                    sync_map.insert(h, CommitSyncStatus::Unpulled);
                }
                let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, Some(limit));
                (req_id, entries, sync_map, first_parent_hashes)
            },
            move |(req_id, entries, sync_map, first_parent_hashes)| Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore: restore.clone(),
            },
        );
        Task::batch([scroll_reset_task, fetch_task])
    }

    /// 選択中コミットの変更ファイル一覧（および単一マージ時はサブコミット一覧）を非同期取得します。
    fn trigger_fetch_selected_files(&mut self) -> Task<Message> {
        self.files_req_id += 1;
        let req_id = self.files_req_id;
        let selected = self.selected_commits_oldest_to_newest();
        if selected.is_empty() {
            self.is_loading_files = false;
            self.commit_files.clear();
            self.cached_filtered_files.clear();
            self.merged_sub_commits.clear();
            return Task::none();
        }
        let wd = self.working_dir.clone();
        let hashes: Vec<String> = selected.iter().map(|c| c.full_hash.clone()).collect();
        let is_single_merge = selected.len() == 1 && selected[0].is_merge();
        let manual_only = is_single_merge && self.merge_manual_only;
        let include_parent = self.multi_include_parent;
        let single_hash = selected[0].full_hash.clone();
        self.is_loading_files = true;

        Task::perform(
            async move {
                let files = if manual_only {
                    // マージコミットで「手動解決のみ」が有効な場合は remerge 差分を取得
                    fetch_merge_resolution_file_changes(&wd, &single_hash).unwrap_or_default()
                } else {
                    fetch_commit_file_changes(&wd, &hashes, include_parent).unwrap_or_default()
                };
                let merged_subs = if is_single_merge {
                    fetch_merged_subcommits(&wd, &single_hash).unwrap_or_default()
                } else {
                    Vec::new()
                };
                (req_id, files, merged_subs)
            },
            |(req_id, files, merged_subs)| Message::CommitFilesLoaded {
                req_id,
                files,
                merged_subs,
            },
        )
    }

    /// 選択中コミットに対する祖先・第1親本線判定キャッシュをバックグラウンドで非同期更新します。
    fn trigger_refresh_ancestor_cache(&mut self) -> Task<Message> {
        let key: Vec<String> = self
            .selected_commits_oldest_to_newest()
            .iter()
            .map(|c| c.full_hash.clone())
            .collect();
        if key.is_empty() {
            self.ancestor_request_id += 1;
            self.action_ctrl.invalidate_cache();
            return Task::none();
        }
        if self.action_ctrl.cached_ancestor_key() == key.as_slice() {
            return Task::none();
        }
        // 判定完了までは安全側（false）にリセットしておく
        self.action_ctrl.invalidate_cache();
        self.ancestor_request_id += 1;
        let request_id = self.ancestor_request_id;
        let wd = self.working_dir.clone();
        Task::perform(
            async move {
                let (all_ancestors, any_ancestor, single_on_first_parent) =
                    crate::views::logs_actions::compute_ancestor_cache(&wd, &key);
                (
                    request_id,
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                )
            },
            |(request_id, key, all_ancestors, any_ancestor, single_on_first_parent)| {
                Message::AncestorCacheLoaded {
                    request_id,
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                }
            },
        )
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

    /// `commit_files` に現在の `file_filter` と `file_sort` を適用し、`cached_filtered_files` を再構築します。
    fn rebuild_filtered_files_cache(&mut self) {
        let q = self.file_filter.trim().to_lowercase();
        self.cached_filtered_files = self
            .commit_files
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                if q.is_empty() {
                    return true;
                }
                f.path.to_lowercase().contains(&q)
                    || f.old_path
                        .as_deref()
                        .map(|o| o.to_lowercase().contains(&q))
                        .unwrap_or(false)
            })
            .map(|(idx, _)| idx)
            .collect();

        if let Some((col, dir)) = self.file_sort {
            let files = &self.commit_files;
            self.cached_filtered_files.sort_by(|&a_idx, &b_idx| {
                let (file_a, dir_a) = split_file_and_dir(&files[a_idx].path);
                let (file_b, dir_b) = split_file_and_dir(&files[b_idx].path);
                let ord = match col {
                    FileSortColumn::File => {
                        compare_ci(file_a, file_b).then_with(|| compare_ci(dir_a, dir_b))
                    }
                    FileSortColumn::Directory => {
                        compare_ci(dir_a, dir_b).then_with(|| compare_ci(file_a, file_b))
                    }
                };
                let ord = match dir {
                    SortDirection::Asc => ord,
                    SortDirection::Desc => ord.reverse(),
                };
                ord.then_with(|| a_idx.cmp(&b_idx))
            });
        }
    }

    /// いずれかのモーダルダイアログ（日付範囲・アクション・通知）が開いているかを返します。
    fn has_open_modal(&self) -> bool {
        self.date_dialog.is_some()
            || self.action_ctrl.has_open_modal()
            || self.notice_dialog.is_some()
    }

    /// すべての UI イベント・非同期完了イベントを処理して状態を更新します。
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // --- ヘッダー・ログ一覧の読み込み・フィルタ操作 ---
            Message::Refresh => {
                if self.has_open_modal() {
                    return Task::none();
                }
                return self.trigger_refresh_all();
            }
            Message::HeaderLoaded(snap) => {
                // 初回起動時（target_ref == "HEAD"）は非 Detached 時のみ現在のブランチ名へ自動解決する
                if self.target_ref == "HEAD" && !snap.is_detached && !snap.current_branch.is_empty() {
                    self.target_ref = snap.current_branch.clone();
                }
                self.header = snap;
                self.rebuild_target_options_cache();
            }
            Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore,
            } => {
                // 古いリクエストの結果は無視する
                if req_id != self.logs_req_id {
                    return Task::none();
                }
                self.is_loading_logs = false;
                self.commits = entries;
                self.sync_map = sync_map;
                self.first_parent_hashes = first_parent_hashes;
                self.commit_selection.clear();
                self.file_selection.clear();
                self.commit_files.clear();
                self.cached_filtered_files.clear();
                self.files_scroll_offset_y = 0.0;
                self.files_table_cols.scroll_offset_x = 0.0;
                self.merged_sub_commits.clear();
                self.action_ctrl.invalidate_cache();
                // 取得結果が空でなければ復元方針に従って選択・スクロールし、詳細・ファイルを取得
                if !self.commits.is_empty() {
                    let mut scroll_task: Option<Task<Message>> = None;
                    match restore {
                        LogsLoadRestore::SelectIndex(auto_select_index) => {
                            let target_idx = auto_select_index
                                .filter(|&i| i < self.commits.len())
                                .unwrap_or(0);
                            self.commit_selection.selected.insert(target_idx);
                            self.commit_selection.last_clicked = Some(target_idx);
                            if target_idx > 0 {
                                scroll_task = Some(self.scroll_commits_to_index(target_idx));
                            }
                        }
                        LogsLoadRestore::RestoreSelection {
                            selected_hashes,
                            last_clicked_hash,
                            scroll_offset_y,
                        } => {
                            let wanted: std::collections::HashSet<&str> =
                                selected_hashes.iter().map(String::as_str).collect();
                            let mut restored_first: Option<usize> = None;
                            let mut restored_last_clicked: Option<usize> = None;
                            for (idx, entry) in self.commits.iter().enumerate() {
                                if wanted.contains(entry.full_hash.as_str()) {
                                    self.commit_selection.selected.insert(idx);
                                    if restored_first.is_none() {
                                        restored_first = Some(idx);
                                    }
                                }
                                if last_clicked_hash.as_deref() == Some(entry.full_hash.as_str()) {
                                    restored_last_clicked = Some(idx);
                                }
                            }
                            if self.commit_selection.selected.is_empty() {
                                // 復元対象が見つからない場合は先頭へフォールバック
                                self.commit_selection.selected.insert(0);
                                self.commit_selection.last_clicked = Some(0);
                                scroll_task = Some(self.reset_commits_scroll());
                            } else {
                                self.commit_selection.last_clicked =
                                    restored_last_clicked.or(restored_first);
                                scroll_task = Some(self.scroll_commits_to_offset(scroll_offset_y));
                            }
                        }
                    }
                    let mut tasks = vec![
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ];
                    if let Some(t) = scroll_task {
                        tasks.push(t);
                    }
                    return Task::batch(tasks);
                } else {
                    self.files_req_id += 1;
                    self.is_loading_files = false;
                    self.ancestor_request_id += 1;
                }
            }
            Message::TargetChanged(t) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.target_ref = t;
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::ShowOutOfScopeToggled(v) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.show_out_of_scope = v;
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::SearchKindChanged(k) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_kind = k;
                if !self.search_query.trim().is_empty() {
                    self.saved_filters = None;
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::SearchQueryChanged(q) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_query = q;
            }
            Message::SearchSubmitted => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::ClearSearch => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_query.clear();
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::OpenDateDialog => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.date_dialog = Some(DateRangeDialogState {
                    start_date: self.start_date.clone(),
                    end_date: self.end_date.clone(),
                    picker: None,
                });
            }
            Message::DateDialogStartChanged(s) => {
                if let Some(d) = &mut self.date_dialog {
                    d.start_date = s;
                }
            }
            Message::DateDialogEndChanged(s) => {
                if let Some(d) = &mut self.date_dialog {
                    d.end_date = s;
                }
            }
            Message::DateDialogStartClear => {
                if let Some(d) = &mut self.date_dialog {
                    d.start_date.clear();
                }
            }
            Message::DateDialogEndClear => {
                if let Some(d) = &mut self.date_dialog {
                    d.end_date.clear();
                }
            }
            Message::DatePickerOpen(target) => {
                if let Some(d) = &mut self.date_dialog {
                    let raw = match target {
                        DatePickerTarget::Start => d.start_date.trim(),
                        DatePickerTarget::End => d.end_date.trim(),
                    };
                    let parsed = parse_ymd(raw);
                    let (year, month) = if let Some((y, m, _)) = parsed {
                        (y, m)
                    } else {
                        today_ym()
                    };
                    d.picker = Some(DatePickerState {
                        target,
                        year,
                        month,
                        selected: parsed,
                    });
                }
            }
            Message::DatePickerPrevMonth => {
                if let Some(d) = &mut self.date_dialog
                    && let Some(p) = &mut d.picker {
                        if p.month == 1 {
                            p.month = 12;
                            p.year -= 1;
                        } else {
                            p.month -= 1;
                        }
                    }
            }
            Message::DatePickerNextMonth => {
                if let Some(d) = &mut self.date_dialog
                    && let Some(p) = &mut d.picker {
                        if p.month == 12 {
                            p.month = 1;
                            p.year += 1;
                        } else {
                            p.month += 1;
                        }
                    }
            }
            Message::DatePickerSelectDay(y, m, day) => {
                if let Some(d) = &mut self.date_dialog {
                    let formatted = format!("{:04}/{:02}/{:02}", y, m, day);
                    if let Some(p) = d.picker.take() {
                        match p.target {
                            DatePickerTarget::Start => d.start_date = formatted,
                            DatePickerTarget::End => d.end_date = formatted,
                        }
                    }
                }
            }
            Message::DatePickerClose => {
                if let Some(d) = &mut self.date_dialog {
                    d.picker = None;
                }
            }
            Message::DateDialogApply => {
                if self.special_mode != SpecialViewMode::Normal {
                    self.date_dialog = None;
                    return Task::none();
                }
                if let Some(d) = self.date_dialog.take() {
                    self.start_date = d.start_date.trim().to_string();
                    self.end_date = d.end_date.trim().to_string();
                    self.saved_filters = None;
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::DateDialogClose => {
                self.date_dialog = None;
            }
            Message::Noop => {}
            Message::ClearDateFilter => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.start_date.clear();
                self.end_date.clear();
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::LoadMoreCommits => {
                let (selected_hashes, last_clicked_hash) = self.capture_commit_selection();
                let scroll_offset_y = self.commits_scroll_offset_y;
                self.limit += DEFAULT_LIMIT;
                return self.trigger_fetch_logs_with_restore(
                    false,
                    false,
                    LogsLoadRestore::RestoreSelection {
                        selected_hashes,
                        last_clicked_hash,
                        scroll_offset_y,
                    },
                );
            }
            Message::CommitClicked(idx) => {
                self.context_menu = None;
                self.commit_selection.handle_left_click(
                    idx,
                    self.modifiers.control() || self.modifiers.command(),
                    self.modifiers.shift(),
                );
                self.merge_manual_only = false;
                self.file_selection.clear();
                return Task::batch([
                    self.trigger_fetch_selected_files(),
                    self.trigger_refresh_ancestor_cache(),
                ]);
            }
            Message::CommitRightClicked(idx) => {
                self.commit_selection.handle_right_click(idx);
                self.context_menu = Some(ContextMenuState::Commit {
                    pos: load_last_cursor().unwrap_or(Point::ORIGIN),
                });
                return Task::batch([
                    self.trigger_fetch_selected_files(),
                    self.trigger_refresh_ancestor_cache(),
                ]);
            }
            Message::FileClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.context_menu = None;
                let now = Instant::now();
                let is_double = self
                    .last_file_click
                    .map(|(prev_idx, prev_t)| {
                        prev_idx == idx && now.duration_since(prev_t).as_millis() < 400
                    })
                    .unwrap_or(false);
                if is_double {
                    self.last_file_click = None;
                    self.open_diff_for_file(idx);
                } else {
                    self.last_file_click = Some((idx, now));
                    let ctrl = self.modifiers.control() || self.modifiers.command();
                    let shift = self.modifiers.shift();
                    if shift
                        && let Some(anchor_idx) = self.file_selection.last_clicked
                        && let (Some(pos_a), Some(pos_b)) = (
                            self.cached_filtered_files
                                .iter()
                                .position(|&i| i == anchor_idx),
                            self.cached_filtered_files.iter().position(|&i| i == idx),
                        )
                    {
                        if !ctrl {
                            self.file_selection.selected.clear();
                        }
                        let (start, end) = if pos_a <= pos_b {
                            (pos_a, pos_b)
                        } else {
                            (pos_b, pos_a)
                        };
                        for &orig_idx in &self.cached_filtered_files[start..=end] {
                            self.file_selection.selected.insert(orig_idx);
                        }
                    } else {
                        self.file_selection.handle_left_click(idx, ctrl, shift);
                    }
                }
            }
            Message::FilesSortClicked(col) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.file_sort = match self.file_sort {
                    Some((cur_col, SortDirection::Asc)) if cur_col == col => {
                        Some((col, SortDirection::Desc))
                    }
                    Some((cur_col, SortDirection::Desc)) if cur_col == col => None,
                    _ => Some((col, SortDirection::Asc)),
                };
                self.rebuild_filtered_files_cache();
                return self.reset_files_scroll();
            }
            Message::FileDoubleClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.context_menu = None;
                self.open_diff_for_file(idx);
            }
            Message::MergeManualOnlyToggled(v) => {
                self.merge_manual_only = v;
                return self.trigger_fetch_selected_files();
            }
            Message::MultiIncludeParentToggled(v) => {
                self.multi_include_parent = v;
                return self.trigger_fetch_selected_files();
            }
            Message::CommitFilesLoaded {
                req_id,
                files,
                merged_subs,
            } => {
                if req_id != self.files_req_id {
                    return Task::none();
                }
                self.is_loading_files = false;
                self.commit_files = files;
                self.rebuild_filtered_files_cache();
                self.merged_sub_commits = merged_subs;
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::AncestorCacheLoaded {
                request_id,
                key,
                all_ancestors,
                any_ancestor,
                single_on_first_parent,
            } => {
                if request_id != self.ancestor_request_id {
                    return Task::none();
                }
                let current_key: Vec<String> = self
                    .selected_commits_oldest_to_newest()
                    .iter()
                    .map(|c| c.full_hash.clone())
                    .collect();
                if current_key != key {
                    return Task::none();
                }
                self.action_ctrl.apply_ancestor_cache(
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                );
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
            }
            Message::ShowSurrounding(center_hash) => {
                self.context_menu = None;
                return self.show_surrounding_commits(center_hash);
            }
            Message::MoveToParentCommit(parent_hash) => {
                self.context_menu = None;
                if let Some(idx) = self.commits.iter().position(|c| c.full_hash == parent_hash) {
                    self.commit_selection.clear();
                    self.commit_selection.selected.insert(idx);
                    self.commit_selection.last_clicked = Some(idx);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.scroll_commits_to_index(idx),
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
                return self.show_surrounding_commits(parent_hash);
            }
            Message::ShowMergedCommits(merge_hash) => {
                self.context_menu = None;
                self.enter_special_view_mode(SpecialViewMode::MergedCommits(merge_hash.clone()));
                let scroll_reset_task = self.reset_commits_scroll();
                self.is_loading_logs = true;
                self.logs_req_id += 1;
                let req_id = self.logs_req_id;
                let wd = self.working_dir.clone();
                let target = self.target_ref.clone();
                let fetch_task = Task::perform(
                    async move {
                        let entries = fetch_merged_commit_entries(&wd, &merge_hash).unwrap_or_default();
                        let upstream = resolve_upstream_branch(&wd, &target);
                        let is_remote = is_remote_ref(&wd, &target);
                        let (unpushed, unpulled) = fetch_branch_divergence_sets(
                            &wd,
                            &target,
                            upstream.as_deref(),
                            is_remote,
                        );
                        let mut sync_map = HashMap::new();
                        for h in unpushed {
                            sync_map.insert(h, CommitSyncStatus::Unpushed);
                        }
                        for h in unpulled {
                            sync_map.insert(h, CommitSyncStatus::Unpulled);
                        }
                        let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, None);
                        (req_id, entries, sync_map, first_parent_hashes)
                    },
                    |(req_id, entries, sync_map, first_parent_hashes)| Message::LogsLoaded {
                        req_id,
                        entries,
                        sync_map,
                        first_parent_hashes,
                        restore: LogsLoadRestore::SelectIndex(Some(0)),
                    },
                );
                return Task::batch([scroll_reset_task, fetch_task]);
            }
            Message::BackToNormalLogs => {
                self.special_mode = SpecialViewMode::Normal;
                if let Some(saved) = self.restore_saved_filters() {
                    return self.trigger_fetch_logs_with_restore(
                        false,
                        false,
                        LogsLoadRestore::RestoreSelection {
                            selected_hashes: saved.selected_hashes,
                            last_clicked_hash: saved.last_clicked_hash,
                            scroll_offset_y: saved.scroll_offset_y,
                        },
                    );
                } else {
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::CopyHash(h) => {
                self.context_menu = None;
                return iced::clipboard::write(h);
            }
            Message::CopyDetailsSelected => {
                self.context_menu = None;
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                if selected.is_empty() {
                    return Task::none();
                }
                let wd = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let details: Vec<String> = selected
                            .into_iter()
                            .map(|c| {
                                let message = if c.body.is_empty() {
                                    c.subject
                                } else {
                                    format!("{}\n\n{}", c.subject, c.body)
                                };
                                let files_section = match fetch_commit_file_changes(
                                    &wd,
                                    std::slice::from_ref(&c.full_hash),
                                    true,
                                ) {
                                    Ok(files) if !files.is_empty() => files
                                        .iter()
                                        .map(|f| {
                                            if let (Some(add), Some(del)) = (f.added, f.deleted) {
                                                format!(
                                                    "{} {} (+{}/-{})",
                                                    f.status, f.path, add, del
                                                )
                                            } else if f.is_binary {
                                                format!("{} {} (binary)", f.status, f.path)
                                            } else {
                                                format!("{} {}", f.status, f.path)
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n"),
                                    _ => String::new(),
                                };
                                if files_section.is_empty() {
                                    format!(
                                        "Commit: {}\nAuthor: {} <{}>\nDate: {}\nMessage:\n{}",
                                        c.full_hash, c.author_name, c.author_email, c.date, message
                                    )
                                } else {
                                    format!(
                                        "Commit: {}\nAuthor: {} <{}>\nDate: {}\nMessage:\n{}\nFiles:\n{}",
                                        c.full_hash,
                                        c.author_name,
                                        c.author_email,
                                        c.date,
                                        message,
                                        files_section
                                    )
                                }
                            })
                            .collect();
                        details.join("\n\n---\n\n")
                    },
                    Message::CopyDetails,
                );
            }
            Message::CopyDetails(details) => {
                self.context_menu = None;
                return iced::clipboard::write(details);
            }
            Message::SelectAllCommits => {
                if !self.commits.is_empty()
                    && self.date_dialog.is_none()
                    && self.notice_dialog.is_none()
                    && !self.action_ctrl.has_open_modal()
                {
                    self.commit_selection.selected = (0..self.commits.len()).collect();
                    self.commit_selection.last_clicked = Some(0);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
            }
            Message::MoveCommitSelection(delta) => {
                if !self.commits.is_empty()
                    && self.date_dialog.is_none()
                    && self.notice_dialog.is_none()
                    && !self.action_ctrl.has_open_modal()
                    && self.context_menu.is_none()
                {
                    let len = self.commits.len();
                    let cur = self.commit_selection.last_clicked.unwrap_or(0) as isize;
                    let next = (cur + delta as isize).clamp(0, (len - 1) as isize) as usize;
                    self.commit_selection.handle_left_click(next, false, false);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
            }
            Message::OpenActionRevert => {
                self.context_menu = None;
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                let refs: Vec<&CommitEntry> = selected.iter().collect();
                if !refs.is_empty() {
                    self.action_ctrl
                        .open_revert(&refs, &self.header.current_branch, self.lang);
                }
            }
            Message::OpenActionReset => {
                self.context_menu = None;
                if let Some(entry) = self.selected_commits_oldest_to_newest().first().copied().cloned() {
                    self.action_ctrl.open_reset(
                        &self.working_dir,
                        &entry,
                        &self.header.current_branch,
                        self.lang,
                    );
                }
            }
            Message::OpenActionCherryPick => {
                self.context_menu = None;
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                let refs: Vec<&CommitEntry> = selected.iter().collect();
                if !refs.is_empty() {
                    self.action_ctrl
                        .open_cherry_pick(&refs, &self.header.current_branch, self.lang);
                }
            }
            Message::OpenActionCreateBranch => {
                self.context_menu = None;
                if let Some(entry) = self.selected_commits_oldest_to_newest().first().copied().cloned() {
                    self.action_ctrl.open_create_branch(&entry);
                }
            }
            Message::OpenActionEditMessage => {
                self.context_menu = None;
                if let Some(entry) = self.selected_commits_oldest_to_newest().first().copied().cloned() {
                    self.action_ctrl
                        .open_edit_message(&self.working_dir, &entry, self.lang);
                }
            }
            Message::FileRightClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.file_selection.handle_right_click(idx);
                self.context_menu = Some(ContextMenuState::File {
                    pos: load_last_cursor().unwrap_or(Point::ORIGIN),
                });
            }
            Message::FileFilterChanged(s) => {
                self.file_filter = s;
                self.rebuild_filtered_files_cache();
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::ClearFileFilter => {
                self.file_filter.clear();
                self.rebuild_filtered_files_cache();
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::OpenActionCreateTag => {
                self.context_menu = None;
                if let Some(entry) = self.selected_commits_oldest_to_newest().first().copied().cloned() {
                    self.action_ctrl
                        .open_create_tag(&self.working_dir, &entry, self.lang);
                }
            }
            Message::OpenActionDeleteTag => {
                self.context_menu = None;
                let selected = self.selected_commits_oldest_to_newest();
                if let Some(entry) = selected.first() {
                    let tags: Vec<String> = entry
                        .refs
                        .iter()
                        .filter_map(|r| match r {
                            RefBadge::Tag(t) => Some(t.clone()),
                            _ => None,
                        })
                        .collect();
                    self.action_ctrl.open_delete_tag(tags, self.lang);
                }
            }
            Message::OpenActionRestoreFiles => {
                self.context_menu = None;
                if let Some(newest) = self.selected_commits_oldest_to_newest().last().copied().cloned() {
                    let paths: Vec<String> = self
                        .file_selection
                        .selected
                        .iter()
                        .filter_map(|&idx| self.commit_files.get(idx))
                        .filter(|f| !f.is_deleted() && !f.is_submodule)
                        .map(|f| f.path.clone())
                        .collect();
                    if !paths.is_empty() {
                        self.action_ctrl
                            .open_restore_files(&newest, paths, self.lang);
                    }
                }
            }
            Message::ExportSelectedFiles => {
                self.context_menu = None;
                if let Some(newest) = self.selected_commits_oldest_to_newest().last().copied().cloned() {
                    let mut indices: Vec<usize> = self.file_selection.selected.iter().copied().collect();
                    indices.sort_unstable();
                    let paths: Vec<String> = indices
                        .into_iter()
                        .filter_map(|idx| self.commit_files.get(idx))
                        .filter(|f| !f.is_deleted() && !f.is_submodule)
                        .map(|f| f.path.clone())
                        .collect();
                    if !paths.is_empty() {
                        let initial_dir = crate::git::command::strip_unc_prefix(&self.working_dir);
                        let title = tr(self.lang, TextKey::ExportSelectFolderTitle).to_string();
                        let full_hash = newest.full_hash.clone();
                        return Task::perform(
                            async move { pick_export_folder(&initial_dir, &title) },
                            move |dest_dir| Message::ExportFolderPicked {
                                full_hash: full_hash.clone(),
                                paths: paths.clone(),
                                dest_dir,
                            },
                        );
                    }
                }
            }
            Message::ExportFolderPicked {
                full_hash,
                paths,
                dest_dir,
            } => {
                let Some(dest_dir) = dest_dir else {
                    return Task::none();
                };
                let wd = self.working_dir.clone();
                return Task::perform(
                    async move { export_commit_files_sync(&wd, &full_hash, &dest_dir, &paths) },
                    Message::ExportFinished,
                );
            }
            Message::ExportFinished(result) => match result {
                Ok(summary) => {
                    if summary.failed_count > 0 {
                        let detail = summary
                            .first_error
                            .as_deref()
                            .unwrap_or("Unknown error");
                        let dest_str = summary.dest_dir.display().to_string();
                        let log_msg = format!(
                            "Exported {} file(s) to {dest_str}.\nFailed: {} file(s).\nFirst error: {detail}",
                            summary.exported_count,
                            summary.failed_count,
                        );
                        crate::logger::log_line("ERROR", &log_msg);
                        self.notice_dialog = Some(crate::i18n::tr_export_partial_failure(
                            self.lang,
                            summary.exported_count,
                            &dest_str,
                            summary.failed_count,
                            detail,
                        ));
                    } else {
                        let dest_str = summary.dest_dir.display().to_string();
                        self.notice_dialog = Some(crate::i18n::tr_export_completed(
                            self.lang,
                            summary.exported_count,
                            &dest_str,
                        ));
                    }
                }
                Err(err) => {
                    crate::logger::log_line("ERROR", &err);
                    self.notice_dialog = Some(err);
                }
            },
            Message::OpenContainingFolder => {
                self.context_menu = None;
                if let Some(&idx) = self.file_selection.selected.iter().next()
                    && let Some(f) = self.commit_files.get(idx)
                {
                    let full_path = self.working_dir.join(&f.path);
                    if full_path.exists() {
                        if let Err(e) = open_in_explorer(&full_path, full_path.is_file()) {
                            crate::logger::log_line(
                                "ERROR",
                                &format!(
                                    "Failed to open explorer for {}: {e}",
                                    full_path.display()
                                ),
                            );
                        }
                    } else {
                        self.notice_dialog = Some(crate::i18n::tr_path_not_found(
                            self.lang,
                            &f.path,
                        ));
                    }
                }
            }
            Message::OpenFileHistory(rel_path) => {
                self.context_menu = None;
                let full_path = self.working_dir.join(&rel_path);
                match std::env::current_exe() {
                    Ok(exe) => {
                        if let Err(e) = std::process::Command::new(exe)
                            .arg("logs")
                            .arg(&self.working_dir)
                            .arg(&full_path)
                            .spawn()
                        {
                            let msg = format!(
                                "Failed to open file history for {}: {e}",
                                full_path.display()
                            );
                            crate::logger::log_line("ERROR", &msg);
                            self.notice_dialog = Some(msg);
                        }
                    }
                    Err(e) => {
                        let msg = format!("Failed to resolve current executable path: {e}");
                        crate::logger::log_line("ERROR", &msg);
                        self.notice_dialog = Some(msg);
                    }
                }
            }
            Message::BlameSelectedFile(rel_path) => {
                self.context_menu = None;
                if let Some(newest) = self.selected_commits_oldest_to_newest().last().copied() {
                    let wd = self.working_dir.clone();
                    let full_hash = newest.full_hash.clone();
                    return Task::perform(
                        async move {
                            crate::git::repo::GitRepo::new(&wd).launch_blame(&rel_path, Some(&full_hash))
                        },
                        Message::BlameFinished,
                    );
                }
            }
            Message::BlameFinished(result) => {
                if let Err(err) = result {
                    crate::logger::log_line("ERROR", &err);
                    self.notice_dialog = Some(err);
                }
            }
            Message::ActionMsg(m) => {
                let (task, outcome) =
                    self.action_ctrl.update(m, &self.working_dir, self.lang);
                let mut tasks = vec![task.map(Message::ActionMsg)];
                if let Some(out) = outcome {
                    match out {
                        LogsActionOutcome::RefreshNeeded => {
                            tasks.push(self.trigger_refresh_all());
                        }
                        LogsActionOutcome::SwitchBranchAndRefresh(br) => {
                            self.target_ref = br;
                            tasks.push(self.trigger_refresh_all());
                        }
                        LogsActionOutcome::RefreshWithError(err) => {
                            self.notice_dialog = Some(err);
                            tasks.push(self.trigger_refresh_all());
                        }
                        LogsActionOutcome::Error(err) => {
                            self.notice_dialog = Some(err);
                        }
                    }
                }
                return Task::batch(tasks);
            }
            // --- 通知ダイアログ・修飾キー・スプリッタードラッグ・リサイズ ---
            Message::CopyNotice => {
                if let Some(msg) = &self.notice_dialog {
                    return iced::clipboard::write(msg.clone());
                }
            }
            Message::CloseNotice => {
                self.notice_dialog = None;
            }
            Message::EscapePressed => {
                if self.notice_dialog.is_some() {
                    self.notice_dialog = None;
                } else if self.action_ctrl.has_open_modal() {
                    self.action_ctrl.close_modal();
                } else if let Some(d) = &mut self.date_dialog {
                    if d.picker.is_some() {
                        d.picker = None;
                    } else {
                        self.date_dialog = None;
                    }
                } else if self.context_menu.is_some() {
                    self.context_menu = None;
                }
            }
            Message::ModifiersChanged(m) => {
                self.modifiers = m;
            }
            Message::CursorMoved(p) => {
                if self.dragging.is_none() && self.files_table_cols.dragging.is_none() {
                    return Task::none();
                }
                // スプリッタードラッグ中であれば、カーソル座標から各ペイン高さを計算してクランプ
                if let Some(drag) = self.dragging {
                    match drag {
                        DragTarget::SplitTopMid => {
                            self.top_pane_height = (p.y - 150.0).clamp(100.0, 420.0);
                        }
                        DragTarget::SplitMidBottom => {
                            let mid = p.y - (150.0 + self.top_pane_height + 6.0);
                            self.mid_pane_height = mid.clamp(80.0, 320.0);
                        }
                    }
                }
                self.files_table_cols.on_cursor_moved(p.x);
            }
            Message::SplitterPressed(target) => {
                self.dragging = Some(target);
            }
            Message::MouseReleased => {
                if self.dragging.is_none() && self.files_table_cols.dragging.is_none() {
                    return Task::none();
                }
                self.dragging = None;
                self.files_table_cols.on_mouse_released();
            }
            Message::WindowResized(size) => {
                self.window_width = size.width;
                self.window_height = size.height;
                self.files_table_cols.on_window_resized(size.width);
                self.rebuild_target_options_cache();
            }
            Message::CommitsScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.commits_viewport_height
                };
                if (self.commits_scroll_offset_y - new_offset).abs() < 0.5
                    && (self.commits_viewport_height - effective_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.commits_scroll_offset_y = new_offset;
                self.commits_viewport_height = effective_height;
            }
            Message::FilesScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.files_viewport_height
                };
                let sync_task = self.files_table_cols.on_body_scrolled(&vp);
                if (self.files_scroll_offset_y - new_offset).abs() < 0.5
                    && (self.files_viewport_height - effective_height).abs() < 0.5
                    && sync_task.is_none()
                {
                    return Task::none();
                }
                self.files_scroll_offset_y = new_offset;
                self.files_viewport_height = effective_height;
                if let Some(task) = sync_task {
                    return task;
                }
            }
            Message::FilesColHandlePressed(target) => {
                let cursor_x = load_last_cursor().unwrap_or(Point::ORIGIN).x;
                let window_width = self.window_width;
                let max_w = self.measure_files_col_max_width(target);
                self.files_table_cols.on_handle_pressed(
                    target,
                    cursor_x,
                    window_width,
                    |_| max_w,
                );
            }
        }
        Task::none()
    }

    /// 指定インデックスの変更ファイルについて、組み込みまたは外部 Diff ビューアを起動します。
    fn open_diff_for_file(&mut self, idx: usize) {
        let Some(file) = self.commit_files.get(idx) else {
            return;
        };
        let selected = self.selected_commits_oldest_to_newest();
        let Some(revs) =
            resolve_log_diff_revisions(&selected, self.merge_manual_only, self.multi_include_parent)
        else {
            return;
        };
        // サブモジュールの場合は専用のサブモジュール Diff ビューアを起動
        if file.is_submodule {
            crate::views::submodule_diff::spawn_submodule_diff(
                &crate::views::submodule_diff::SubmoduleDiffRequest {
                    working_dir: self.working_dir.clone(),
                    path: file.path.clone(),
                    left_rev: revs.left_rev,
                    right_rev: revs.right_rev,
                    left_label: revs.left_label,
                    right_label: revs.right_label,
                },
            );
            return;
        }
        if file.is_binary && self.settings.tool_kind == DiffMergeToolKind::BuiltIn {
            self.notice_dialog = Some(tr(self.lang, TextKey::BinaryFileSkipMessage).to_string());
            return;
        }
        let req = DiffRequest {
            working_dir: self.working_dir.clone(),
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            left_rev: revs.left_rev,
            right_rev: revs.right_rev,
            left_label: revs.left_label,
            right_label: revs.right_label,
            remerge_diff: revs.remerge_diff,
        };
        if self.settings.tool_kind == DiffMergeToolKind::BuiltIn {
            spawn_builtin_diff(&req);
        } else if let Some(err) = launch_external_diff(&req, self.lang) {
            self.notice_dialog = Some(err);
        }
    }

    /// Logs 画面全体のルートビューを構築します。
    ///
    /// 上部固定ヘッダー + 3ペイン構成（コミット一覧 / 詳細 / 変更ファイル一覧）と、
    /// その上に重なるオーバーレイ（コンテキストメニュー / 日付ダイアログ / アクションモーダル / 通知ダイアログ）を `stack` で合成します。
    fn view(&self) -> Element<'_, Message> {
        let header = self.view_header();

        // 上段（コミット一覧）と中段（詳細）の境界スプリッター（ドラッグで高さ調整）
        let splitter_top = mouse_area(
            container(Space::new().height(Length::Fixed(5.0)))
                .width(Length::Fill)
                .style(|theme| container::Style {
                    background: Some(Background::Color(crate::theme::ColorKey::SplitterHandle.from_iced(theme))),
                    ..Default::default()
                }),
        )
        .interaction(mouse::Interaction::ResizingVertically)
        .on_press(Message::SplitterPressed(DragTarget::SplitTopMid));

        // 中段（詳細）と下段（変更ファイル一覧）の境界スプリッター（ドラッグで高さ調整）
        let splitter_mid = mouse_area(
            container(Space::new().height(Length::Fixed(5.0)))
                .width(Length::Fill)
                .style(|theme| container::Style {
                    background: Some(Background::Color(crate::theme::ColorKey::SplitterHandle.from_iced(theme))),
                    ..Default::default()
                }),
        )
        .interaction(mouse::Interaction::ResizingVertically)
        .on_press(Message::SplitterPressed(DragTarget::SplitMidBottom));

        // ベースとなる縦積みレイアウト（ヘッダー + 3ペイン）
        let selected_commits = self.selected_commits_oldest_to_newest();
        let main_col = column![
            header,
            container(self.view_commits_pane())
                .height(Length::Fixed(self.top_pane_height))
                .width(Length::Fill),
            splitter_top,
            container(self.view_detail_pane(&selected_commits))
                .height(Length::Fixed(self.mid_pane_height))
                .width(Length::Fill),
            splitter_mid,
            container(self.view_files_pane(&selected_commits))
                .height(Length::Fill)
                .width(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        // 表示中のオーバーレイを上から順に重ねる
        let mut layers: Vec<Element<'_, Message>> = vec![main_col.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu));
        }
        if let Some(d) = &self.date_dialog {
            layers.push(self.view_date_dialog(d));
        }
        if let Some(modal) = self.action_ctrl.view_modal(self.lang) {
            layers.push(modal.map(Message::ActionMsg));
        }
        if let Some(msg) = &self.notice_dialog {
            layers.push(self.view_notice_dialog(msg));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 上部固定ヘッダー（タイトル・パス・現在ブランチ・Target 選択・検索・日付フィルタ）を構築します。
    fn view_header(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();

        let title_row = row![
            text(icons::LOG.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Logs").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(self.anchor_path_display.as_str())
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
            space::horizontal(),
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(14))
                .padding([3, 8])
                .on_press(Message::Refresh),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut branch_row = Row::new().spacing(8).align_y(Alignment::Center);
        branch_row = branch_row.push(text("Branch:").size(13));
        if self.header.is_detached {
            branch_row = branch_row.push(badge_container(
                text("Detached HEAD").size(12).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
        } else {
            let br_name = if self.header.current_branch.is_empty() {
                "(loading...)".to_string()
            } else {
                self.header.current_branch.clone()
            };
            branch_row = branch_row.push(
                text(br_name)
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::BranchCurrent)),
            );
            if let Some(upstream) = &self.header.upstream_branch {
                let icon = text(icons::GLOBE.to_string())
                    .font(ICON_FONT)
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::GitRenamed,
                    ));
                branch_row = branch_row.push(info_tooltip(icon, format!("Upstream: {upstream}")));
                if let Some(badge) =
                    crate::views::ahead_behind_badge(self.header.ahead, self.header.behind)
                {
                    branch_row = branch_row.push(badge);
                }
            }
        }

        if let Some(special) = &self.header.special_status {
            branch_row = branch_row.push(badge_container(
                text(format!("! {:?}", special))
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
            ));
        }

        let in_special_mode = self.special_mode != SpecialViewMode::Normal;
        let is_target_truncated = self.cached_selected_target.label != self.target_ref;

        let mut target_row = Row::new().spacing(8).align_y(Alignment::Center);
        target_row = target_row.push(text("Target:").size(13));
        let target_control: Element<'_, Message> = if in_special_mode {
            button(
                text(format!("{} v", self.cached_selected_target.label))
                    .size(13)
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fixed(self.target_dropdown_width))
            .padding([3, 6])
            .into()
        } else {
            pick_list(
                self.cached_target_options.clone(),
                Some(self.cached_selected_target.clone()),
                |opt: TargetOption| Message::TargetChanged(opt.value),
            )
            .width(Length::Fixed(self.target_dropdown_width))
            .text_size(13)
            .text_line_height(1.1)
            .padding([3, 6])
            .handle(pick_list::Handle::Arrow {
                size: Some(Pixels(10.0)),
            })
            .into()
        };
        let target_control = if is_target_truncated {
            info_tooltip(target_control, self.target_ref.as_str())
        } else {
            target_control
        };
        target_row = target_row.push(target_control);
        if !self.rel_anchor.is_empty() {
            let mut scope_cb = checkbox(self.show_out_of_scope)
                .label(tr(self.lang, TextKey::ShowOutOfScope))
                .size(15)
                .text_size(13);
            if !in_special_mode {
                scope_cb = scope_cb.on_toggle(Message::ShowOutOfScopeToggled);
            }
            target_row = target_row.push(scope_cb);
        }
        if in_special_mode {
            target_row = target_row.push(space::horizontal());
            target_row = target_row.push(
                button(text(tr(self.lang, TextKey::ExitFocusedView)).size(12))
                    .padding([3, 8])
                    .on_press(Message::BackToNormalLogs),
            );
        }

        let search_kind_widget: Element<'_, Message> = if in_special_mode {
            button(text(format!("{} v", self.search_kind)).size(13))
                .padding([3, 6])
                .into()
        } else {
            pick_list(
                vec![SearchKind::Message, SearchKind::Author, SearchKind::Hash],
                Some(self.search_kind),
                Message::SearchKindChanged,
            )
            .text_size(13)
            .text_line_height(1.1)
            .padding([3, 6])
            .handle(pick_list::Handle::Arrow {
                size: Some(Pixels(10.0)),
            })
            .into()
        };
        let mut search_input = text_input("Search commits...", &self.search_query)
            .size(13)
            .padding(crate::views::TEXT_INPUT_PADDING)
            .width(Length::Fixed(260.0));
        if !in_special_mode {
            search_input = search_input
                .on_input(Message::SearchQueryChanged)
                .on_submit(Message::SearchSubmitted);
        }
        let search_row = row![
            text("Search:").size(13),
            search_kind_widget,
            search_input,
            button(text("x").size(12))
                .padding([3, 8])
                .on_press_maybe((!in_special_mode).then_some(Message::ClearSearch)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let date_label = if self.start_date.is_empty() && self.end_date.is_empty() {
            "(All dates)".to_string()
        } else {
            format!("{} ~ {}", self.start_date, self.end_date)
        };
        let date_row = row![
            text("Date:").size(13),
            container(text(date_label).size(12))
                .padding([3, 10])
                .style(|theme| container::Style {
                    background: Some(Background::Color(crate::theme::ColorKey::TooltipBg.from_iced(theme))),
                    border: Border {
                        color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                        width: 1.0,
                        radius: 4.0.into(),
                    },
                    ..Default::default()
                }),
            button(text(icons::CALENDAR_RANGE.to_string()).font(ICON_FONT).size(13))
                .padding([3, 8])
                .on_press_maybe((!in_special_mode).then_some(Message::OpenDateDialog)),
            button(text("x").size(12))
                .padding([3, 8])
                .on_press_maybe((!in_special_mode).then_some(Message::ClearDateFilter)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        container(
            column![
                title_row,
                branch_row,
                target_row,
                row![search_row, Space::new().width(16), date_row].align_y(Alignment::Center),
            ]
            .spacing(8),
        )
        .padding(12)
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::SurfacePanelBg.from_iced(theme))),
            border: Border {
                color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
                width: 1.0,
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }

    /// 上段ペイン（コミット一覧のサマリーバー・列ヘッダー・一覧本体）を構築します。
    fn view_commits_pane(&self) -> Element<'_, Message> {
        let summary_text = if let (Some(newest), Some(oldest)) =
            (self.commits.first(), self.commits.last())
        {
            format!(
                "{} ~ {} ({} commits)",
                oldest.date,
                newest.date,
                self.commits.len()
            )
        } else {
            "0 commits".to_string()
        };

        let mut summary_row = Row::new().spacing(8).align_y(Alignment::Center);
        summary_row = summary_row.push(
            text(summary_text)
                .size(12)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextSecondary)),
        );
        summary_row = summary_row.push(space::horizontal());
        if self.commits.len() >= self.limit && self.special_mode == SpecialViewMode::Normal {
            summary_row = summary_row.push(
                button(text(tr(self.lang, TextKey::LoadMoreCommits)).size(11))
                    .padding([2, 8])
                    .on_press_maybe((!self.is_loading_logs).then_some(Message::LoadMoreCommits)),
            );
        }

        let col_header = container(
            row![
                text("Date").size(13).width(Length::Fixed(155.0)),
                text("Hash").size(13).width(Length::Fixed(138.0)),
                text("Author").size(13).width(Length::Fixed(120.0)),
                text("Message").size(13).width(Length::Fill),
            ]
            .spacing(6)
            .padding([3, 8]),
        )
        .width(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme))),
            ..Default::default()
        });

        let base: Element<'_, Message> = if self.commits.is_empty() {
            if self.is_loading_logs {
                Space::new().width(Length::Fill).height(Length::Fill).into()
            } else {
                container(text(tr(self.lang, TextKey::NoCommitsFound)).size(13))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .into()
            }
        } else {
            self.view_commits_list()
        };

        let body: Element<'_, Message> = if self.is_loading_logs {
            let loading_overlay = crate::views::modal_backdrop(
                container(text("Loading commits...").size(13))
                    .padding([8, 16])
                    .style(crate::views::card_container_style),
                Message::Noop,
            );

            stack![base, loading_overlay]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            base
        };

        column![
            container(summary_row).padding([3, 8]).width(Length::Fill),
            col_header,
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// コミット一覧のスクロール可能なテーブル本体を構築します。
    ///
    /// 各行は Date / Hash（マージ記号・HEAD ピン・リモート・タグアイコン・同期状態背景色）/ Author / Message で構成され、
    /// 左クリックで選択、右クリックでコンテキストメニューを表示します。
    /// 仮想スクロールにより可視範囲（前後オーバースキャン付き）の行のみを生成し、上下を `Space` で埋めます。
    fn view_commits_list(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();
        let pin_color = crate::theme::color(resolved_theme, crate::theme::ColorKey::LogPinIcon);
        let remote_color =
            crate::theme::color(resolved_theme, crate::theme::ColorKey::LogRemoteIcon);
        let tag_color = crate::theme::color(resolved_theme, crate::theme::ColorKey::LogTagIcon);
        let total = self.commits.len();
        let vp_h = self.commits_viewport_height.max(self.top_pane_height).max(100.0);
        let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
            total,
            COMMIT_ROW_HEIGHT,
            self.commits_scroll_offset_y,
            vp_h,
            VIRTUAL_OVERSCAN_ROWS,
        );

        let mut list = Column::new()
            .width(Length::Fill)
            .push(Space::new().height(Length::Fixed(top_spacer)));

        for idx in start..end {
            let c = &self.commits[idx];
            let is_sel = self.commit_selection.selected.contains(&idx);
            let sync = self.sync_map.get(&c.full_hash).copied();

            let is_first_parent = self.first_parent_hashes.contains(&c.full_hash);
            let marker = match (is_first_parent, c.is_merge()) {
                (true, false) => icons::COMMIT_MAINLINE,
                (true, true) => icons::COMMIT_MERGE_MAINLINE,
                (false, false) => icons::COMMIT_MERGED,
                (false, true) => icons::COMMIT_MERGE_MERGED,
            };
            let has_tag = c.refs.iter().any(|r| matches!(r, RefBadge::Tag(_)));
            let has_remote = c.refs.iter().any(|r| matches!(r, RefBadge::Remote(_)));
            let is_head = self.header.head_commit_hash.as_deref() == Some(c.full_hash.as_str());

            let marker_icon = container(text(marker.to_string()).font(ICON_FONT).size(12))
                .width(Length::Fixed(14.0))
                .center_x(Length::Fixed(14.0));

            let mut hash_row = Row::new().spacing(3).align_y(Alignment::Center);
            hash_row = hash_row.push(marker_icon);
            hash_row = hash_row.push(
                text(&c.short_hash)
                    .font(crate::fonts::mono_font())
                    .size(13),
            );
            if is_head {
                hash_row = hash_row.push(
                    text(icons::PIN.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(pin_color),
                );
            }
            if has_remote {
                hash_row = hash_row.push(
                    text(icons::GLOBE.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(remote_color),
                );
            }
            if has_tag {
                hash_row = hash_row.push(
                    text(icons::TAG.to_string())
                        .font(ICON_FONT)
                        .size(12)
                        .color(tag_color),
                );
            }

            let hash_cell = container(hash_row)
                .width(Length::Fixed(138.0))
                .padding([0, 4])
                .style(move |theme: &iced::Theme| {
                    let (bg, text_color) = match sync {
                        Some(CommitSyncStatus::Unpushed) => (
                            Some(crate::theme::ColorKey::LogUnpushedBg.from_iced(theme)),
                            Some(crate::theme::ColorKey::DiffAddText.from_iced(theme)),
                        ),
                        Some(CommitSyncStatus::Unpulled) => (
                            Some(crate::theme::ColorKey::LogUnpulledBg.from_iced(theme)),
                            Some(crate::theme::ColorKey::DiffDelText.from_iced(theme)),
                        ),
                        None => (None, None),
                    };
                    container::Style {
                        background: bg.map(Background::Color),
                        text_color,
                        border: Border {
                            radius: 3.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });

            let row_content = row![
                text(c.date.as_str())
                    .size(13)
                    .width(Length::Fixed(155.0))
                    .wrapping(text::Wrapping::None),
                hash_cell,
                ellipsized_text(&c.author_name)
                    .size(13.0)
                    .width(Length::Fixed(120.0)),
                ellipsized_text(&c.subject)
                    .size(13.0)
                    .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
            .padding([0, 8]);

            let row_box = container(row_content)
                .width(Length::Fill)
                .height(Length::Fixed(COMMIT_ROW_HEIGHT))
                .align_y(Alignment::Center)
                .style(move |theme| container::Style {
                    background: if is_sel {
                        Some(Background::Color(crate::theme::ColorKey::RowSelectedBg.from_iced(theme)))
                    } else {
                        None
                    },
                    ..Default::default()
                });

            list = list.push(
                mouse_area(row_box)
                    .on_press(Message::CommitClicked(idx))
                    .on_right_press(Message::CommitRightClicked(idx)),
            );
        }

        list = list.push(Space::new().height(Length::Fixed(bottom_spacer)));

        scrollable(list)
            .id(self.commits_scroll_id.clone())
            .on_scroll(Message::CommitsScrolled)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 中段ペイン（選択中コミットの詳細情報：ハッシュ・作成者・タグ/リモート・メッセージ・マージ内訳）を構築します。
    fn view_detail_pane<'a>(&'a self, selected: &[&'a CommitEntry]) -> Element<'a, Message> {
        let content: Element<'_, Message> = if selected.is_empty() {
            container(text(tr(self.lang, TextKey::NoCommitSelected)).size(13))
                .padding(8)
                .into()
        } else if selected.len() > 1 {
            container(text(format!("{} commits selected", selected.len())).size(13))
                .padding(8)
                .into()
        } else {
            let resolved_theme = crate::theme::current_resolved_theme();
            let c = selected[0];
            let mut col = Column::new().spacing(4).padding(8).width(Length::Fill);
            col = col.push(
                row![
                    text("Hash: ").size(13),
                    text(&c.full_hash).font(crate::fonts::mono_font()).size(13),
                    text(format!(" ({})", c.date)).size(13),
                ]
                .align_y(Alignment::Center),
            );
            col = col.push(
                text(format!(
                    "Author: {} <{}>",
                    c.author_name, c.author_email
                ))
                .size(13),
            );

            let tags: Vec<&str> = c
                .refs
                .iter()
                .filter_map(|r| match r {
                    RefBadge::Tag(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect();
            if !tags.is_empty() {
                col = col.push(
                    text(format!("Tags: {}", tags.join(", ")))
                        .size(13)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::GitAdded)),
                );
            }

            let remotes: Vec<&str> = c
                .refs
                .iter()
                .filter_map(|r| match r {
                    RefBadge::Remote(rm) => Some(rm.as_str()),
                    _ => None,
                })
                .collect();
            if !remotes.is_empty() {
                col = col.push(
                    text(format!("Remotes: {}", remotes.join(", ")))
                        .size(13)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed)),
                );
            }

            let full_msg_raw = if c.body.trim().is_empty() {
                c.subject.clone()
            } else {
                format!("{}\n\n{}", c.subject, c.body.trim_end())
            };
            let full_msg = crate::git::output::sanitize_display_text(&full_msg_raw);
            col = col.push(text(full_msg).size(13));

            if c.is_merge() && !self.merged_sub_commits.is_empty() {
                let secondary =
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary);
                col = col.push(
                    text(format!("Merged Commits ({}):", self.merged_sub_commits.len()))
                        .size(13)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary)),
                );
                for sub in &self.merged_sub_commits {
                    col = col.push(
                        row![
                            text("  ").size(12),
                            text(&sub.short_hash)
                                .font(crate::fonts::mono_font())
                                .size(12)
                                .color(secondary),
                            text(format!(
                                " ({}) {} - {}",
                                sub.date, sub.author_name, sub.subject
                            ))
                            .size(12)
                            .color(secondary),
                        ]
                        .align_y(Alignment::Center),
                    );
                }
            }

            scrollable(col)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::SurfacePanelBg.from_iced(theme))),
                ..Default::default()
            })
            .into()
    }

    /// 変更ファイル一覧の対象カラムについて、表示中アイテムの最大描画幅（px）を実測して返します。
    fn measure_files_col_max_width(&self, target: FilesColTarget) -> f32 {
        let font = app_default_font();
        let size = Pixels(13.0);
        let header_label = match target {
            FilesColTarget::File => "File",
            FilesColTarget::Directory => "Directory",
            FilesColTarget::Changes => "Changes",
        };
        let mut max_w = measure_text_width(header_label, font, size);
        for &orig_idx in &self.cached_filtered_files {
            if let Some(f) = self.commit_files.get(orig_idx) {
                let (display_file, dir_name, changes_str) = format_file_row_fields(f);
                let s = match target {
                    FilesColTarget::File => display_file.as_ref(),
                    FilesColTarget::Directory => dir_name.as_ref(),
                    FilesColTarget::Changes => changes_str.as_ref(),
                };
                let w = measure_text_width(s, font, size);
                if w > max_w {
                    max_w = w;
                }
            }
        }
        (max_w.ceil() + 12.0).max(60.0)
    }

    /// 下段ペイン（変更ファイル一覧のフィルタバー・列ヘッダー・ファイルリスト）を構築します。
    ///
    /// 行の左クリックで選択（ダブルクリックで Diff 起動）、右クリックでファイル用コンテキストメニューを表示します。
    fn view_files_pane(&self, selected_commits: &[&CommitEntry]) -> Element<'_, Message> {
        let is_single_merge = selected_commits.len() == 1 && selected_commits[0].is_merge();

        let mut filter_row = Row::new().spacing(8).align_y(Alignment::Center);
        filter_row = filter_row.push(text("Filter:").size(13));
        let mut filter_input = text_input("Filter files...", &self.file_filter)
            .size(13)
            .padding([3, 8])
            .width(Length::Fixed(180.0));
        if !self.is_loading_files {
            filter_input = filter_input.on_input(Message::FileFilterChanged);
        }
        filter_row = filter_row.push(filter_input);
        filter_row = filter_row.push(
            button(text("x").size(12))
                .padding([3, 6])
                .on_press_maybe((!self.is_loading_files).then_some(Message::ClearFileFilter)),
        );
        let (range_text, range_color_key) = if let Some(revs) = resolve_log_diff_revisions(
            selected_commits,
            self.merge_manual_only,
            self.multi_include_parent,
        ) {
            (
                format!("{} ~ {}", revs.left_label, revs.right_label),
                crate::theme::ColorKey::TextSecondary,
            )
        } else {
            ("- ~ -".to_string(), crate::theme::ColorKey::TextMuted)
        };
        let resolved_theme = crate::theme::current_resolved_theme();
        let range_color = crate::theme::color(resolved_theme, range_color_key);
        filter_row = filter_row.push(
            container(
                text(range_text)
                    .font(crate::fonts::mono_font())
                    .size(13)
                    .color(range_color)
                    .wrapping(text::Wrapping::None),
            )
            .padding([3, 8])
            .style(crate::views::panel_container_style),
        );
        if is_single_merge {
            let mut cb = checkbox(self.merge_manual_only)
                .label(tr(self.lang, TextKey::MergeResolutionOnly))
                .size(15)
                .text_size(13);
            if !self.is_loading_files {
                cb = cb.on_toggle(Message::MergeManualOnlyToggled);
            }
            filter_row = filter_row.push(cb);
        } else if selected_commits.len() > 1 {
            let mut cb = checkbox(self.multi_include_parent)
                .label(tr(self.lang, TextKey::IncludeDiffFromPrevCommit))
                .size(15)
                .text_size(13);
            if !self.is_loading_files {
                cb = cb.on_toggle(Message::MultiIncludeParentToggled);
            }
            filter_row = filter_row.push(info_tooltip(
                cb,
                tr(self.lang, TextKey::IncludeDiffFromPrevCommitTooltip),
            ));
        }

        let (file_w, dir_w, changes_w) = self.files_table_cols.effective_widths(self.window_width);
        let file_len = Length::Fixed(file_w);
        let dir_len = Length::Fixed(dir_w);
        let changes_len = Length::Fixed(changes_w);
        let row_width = Length::Fixed(self.files_table_cols.row_total_width(self.window_width));

        let sort_header =
            |label: &'static str, col: FileSortColumn, width: Length| -> Element<'_, Message> {
                let icon_el: Option<Element<'_, Message>> = match self.file_sort {
                    Some((c, SortDirection::Asc)) if c == col => Some(
                        text(icons::CHEVRON_UP.to_string())
                            .font(ICON_FONT)
                            .size(12)
                            .into(),
                    ),
                    Some((c, SortDirection::Desc)) if c == col => Some(
                        text(icons::CHEVRON_DOWN.to_string())
                            .font(ICON_FONT)
                            .size(12)
                            .into(),
                    ),
                    _ => None,
                };
                let mut r = row![text(label).size(13).wrapping(text::Wrapping::None)]
                    .spacing(4)
                    .align_y(Alignment::Center);
                if let Some(ic) = icon_el {
                    r = r.push(ic);
                }
                let header_box = container(r).width(width).align_y(Alignment::Center);
                if self.is_loading_files {
                    header_box.into()
                } else {
                    mouse_area(header_box)
                        .interaction(mouse::Interaction::Pointer)
                        .on_press(Message::FilesSortClicked(col))
                        .into()
                }
            };

        let col_header_row = container(
            row![
                text("St")
                    .size(13)
                    .width(Length::Fixed(28.0))
                    .wrapping(text::Wrapping::None),
                Space::new().width(Length::Fixed(6.0)),
                sort_header("File", FileSortColumn::File, file_len),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::File)),
                sort_header("Directory", FileSortColumn::Directory, dir_len),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::Directory)),
                text("Changes")
                    .size(13)
                    .width(changes_len)
                    .wrapping(text::Wrapping::None),
                col_resize_handle(Message::FilesColHandlePressed(FilesColTarget::Changes)),
            ]
            .spacing(0)
            .align_y(Alignment::Center)
            .padding([3, 8]),
        )
        .width(row_width)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme),
            )),
            ..Default::default()
        });

        let col_header = scrollable(col_header_row)
            .id(self.files_table_cols.header_scroll_id.clone())
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .width(Length::Fill);

        let base: Element<'_, Message> = if self.is_loading_files && self.cached_filtered_files.is_empty() {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        } else if is_single_merge
            && self.merge_manual_only
            && self.cached_filtered_files.is_empty()
        {
            container(text(tr(self.lang, TextKey::NoMergeResolutionChanges)).size(13))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else {
            let total = self.cached_filtered_files.len();
            let est_files_pane_h = (self.window_height
                - 150.0
                - self.top_pane_height
                - self.mid_pane_height
                - 10.0)
                .max(100.0);
            let vp_h = self.files_viewport_height.max(est_files_pane_h);
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                total,
                FILE_ROW_HEIGHT,
                self.files_scroll_offset_y,
                vp_h,
                VIRTUAL_OVERSCAN_ROWS,
            );

            let mut list = Column::new()
                .width(row_width)
                .push(Space::new().height(Length::Fixed(top_spacer)));

            let secondary_color =
                crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary);

            for &orig_idx in &self.cached_filtered_files[start..end] {
                let f = &self.commit_files[orig_idx];
                let is_sel = self.file_selection.selected.contains(&orig_idx);
                let (display_file, dir_name, changes_str) = format_file_row_fields(f);

                let row_content = row![
                    text(f.status.as_str())
                        .size(13)
                        .width(Length::Fixed(28.0))
                        .wrapping(text::Wrapping::None),
                    ellipsized_text(display_file)
                        .size(13.0)
                        .width(file_len),
                    ellipsized_text(dir_name)
                        .size(13.0)
                        .width(dir_len)
                        .color(secondary_color),
                    ellipsized_text(changes_str)
                        .size(13.0)
                        .width(changes_len),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .padding([0, 8]);

                let row_box = container(row_content)
                    .width(row_width)
                    .height(Length::Fixed(FILE_ROW_HEIGHT))
                    .align_y(Alignment::Center)
                    .style(move |theme| container::Style {
                        background: if is_sel {
                            Some(Background::Color(
                                crate::theme::ColorKey::RowSelectedBg.from_iced(theme),
                            ))
                        } else {
                            None
                        },
                        ..Default::default()
                    });

                list = list.push(
                    mouse_area(row_box)
                        .on_press(Message::FileClicked(orig_idx))
                        .on_right_press(Message::FileRightClicked(orig_idx)),
                );
            }

            list = list.push(Space::new().height(Length::Fixed(bottom_spacer)));

            scrollable(list)
                .id(self.files_scroll_id.clone())
                .direction(scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::default(),
                    horizontal: scrollable::Scrollbar::default(),
                })
                .on_scroll(Message::FilesScrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let body: Element<'_, Message> = if self.is_loading_files {
            let loading_overlay = crate::views::modal_backdrop(
                container(text("Loading files...").size(13))
                    .padding([8, 16])
                    .style(crate::views::card_container_style),
                Message::Noop,
            );

            stack![base, loading_overlay]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            base
        };

        column![
            container(filter_row).padding([4, 8]).width(Length::Fill),
            col_header,
            body,
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    /// コミット行またはファイル行の右クリック時に表示するコンテキストメニューを構築します。
    ///
    /// 選択数・マージコミット有無・ロック状態（リベース中等）に応じて表示項目を動的に切り替えます。
    /// メニュー外をクリックすると `Message::CloseContextMenu` で閉じます。
    fn view_context_menu(&self, menu: &ContextMenuState) -> Element<'_, Message> {
        let mut items = Column::new().spacing(2).width(270);
        let pos = match menu {
            ContextMenuState::Commit { pos } => {
                let selected = self.selected_commits_oldest_to_newest();
                let is_single = selected.len() == 1;
                let busy = self.action_ctrl.is_busy();
                let locked = self.header.special_status.is_some() || busy;
                let is_head_branch =
                    self.target_ref == "HEAD" || self.target_ref == self.header.current_branch;
                let can_cherry_pick = !locked
                    && !selected.iter().any(|c| c.is_merge())
                    && self.action_ctrl.is_ancestor_cache_ready()
                    && !self.action_ctrl.cached_any_ancestor();

                if is_single {
                    let c = selected[0];
                    let mut has_git_ops = false;
                    if !locked {
                        has_git_ops = true;
                        if can_cherry_pick {
                            items = items.push(icon_menu_button(
                                icons::GIT_COMMIT,
                                "Cherry-pick",
                                Message::OpenActionCherryPick,
                            ));
                        }
                        items = items.push(icon_menu_button(
                            icons::GIT_BRANCH,
                            "Create new branch...",
                            Message::OpenActionCreateBranch,
                        ));
                        if is_head_branch && self.action_ctrl.cached_all_ancestors() {
                            items = items.push(icon_menu_button(
                                icons::REVERT,
                                "Revert",
                                Message::OpenActionRevert,
                            ));
                        }
                        if is_head_branch && self.action_ctrl.cached_single_on_first_parent() {
                            items = items.push(icon_menu_button(
                                icons::BACKUP_RESTORE,
                                "Reset",
                                Message::OpenActionReset,
                            ));
                        }
                        if is_head_branch
                            && self.action_ctrl.cached_all_ancestors()
                            && self.action_ctrl.cached_single_on_first_parent()
                            && !c.is_merge()
                        {
                            items = items.push(icon_menu_button(
                                icons::PENCIL,
                                "Edit Message",
                                Message::OpenActionEditMessage,
                            ));
                        }
                    }
                    if !busy {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::TAG,
                            "Create Tag",
                            Message::OpenActionCreateTag,
                        ));
                        if c.refs.iter().any(|r| matches!(r, RefBadge::Tag(_))) {
                            items = items.push(icon_menu_button(
                                icons::TRASH,
                                "Delete Tag",
                                Message::OpenActionDeleteTag,
                            ));
                        }
                    }

                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }

                    items = items.push(icon_menu_button(
                        icons::LOG,
                        "Show surrounding commits",
                        Message::ShowSurrounding(c.full_hash.clone()),
                    ));
                    if c.is_merge() {
                        items = items.push(icon_menu_button(
                            icons::MERGE,
                            "Show merged commits",
                            Message::ShowMergedCommits(c.full_hash.clone()),
                        ));
                    }
                    if c.parents.len() == 1 {
                        let p = &c.parents[0];
                        let short: String = p.chars().take(7).collect();
                        items = items.push(icon_menu_button(
                            icons::ARROW_LEFT,
                            format!("Move to Parent ({short})"),
                            Message::MoveToParentCommit(p.clone()),
                        ));
                    } else {
                        for (idx, p) in c.parents.iter().enumerate() {
                            let short: String = p.chars().take(7).collect();
                            let label = if idx == 0 {
                                format!("Move to Mainline Parent ({short})")
                            } else if idx == 1 && c.parents.len() == 2 {
                                format!("Move to Merged Parent ({short})")
                            } else {
                                format!("Move to Merged Parent {idx} ({short})")
                            };
                            items = items.push(icon_menu_button(
                                icons::ARROW_LEFT,
                                label,
                                Message::MoveToParentCommit(p.clone()),
                            ));
                        }
                    }

                    items = items.push(rule::horizontal(1));

                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Hash",
                        Message::CopyHash(c.full_hash.clone()),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Details",
                        Message::CopyDetailsSelected,
                    ));
                } else if !selected.is_empty() {
                    let mut has_git_ops = false;
                    if can_cherry_pick {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::GIT_COMMIT,
                            "Cherry-pick",
                            Message::OpenActionCherryPick,
                        ));
                    }
                    if !locked
                        && is_head_branch
                        && self.action_ctrl.cached_all_ancestors()
                        && !selected.iter().any(|c| c.is_merge())
                    {
                        has_git_ops = true;
                        items = items.push(icon_menu_button(
                            icons::REVERT,
                            "Revert",
                            Message::OpenActionRevert,
                        ));
                    }
                    if has_git_ops {
                        items = items.push(rule::horizontal(1));
                    }
                    let hashes: Vec<&str> =
                        selected.iter().map(|c| c.full_hash.as_str()).collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Hash",
                        Message::CopyHash(hashes.join("\n")),
                    ));
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Details",
                        Message::CopyDetailsSelected,
                    ));
                }
                *pos
            }
            ContextMenuState::File { pos } => {
                let locked = self.header.special_status.is_some() || self.action_ctrl.is_busy();
                let selected_files: Vec<(usize, &LogFileChange)> = self
                    .file_selection
                    .selected
                    .iter()
                    .filter_map(|&idx| self.commit_files.get(idx).map(|f| (idx, f)))
                    .collect();

                if !selected_files.is_empty() {
                    let is_single = selected_files.len() == 1;
                    let is_builtin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn;
                    let can_diff = is_single && (!is_builtin || !selected_files[0].1.is_binary);
                    let can_blame = is_single
                        && !selected_files[0].1.is_deleted()
                        && !selected_files[0].1.is_submodule;
                    let has_restorable_file = selected_files
                        .iter()
                        .any(|(_, f)| !f.is_deleted() && !f.is_submodule);

                    let mut has_primary_group = false;
                    if can_diff {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::DIFF,
                            "Diff",
                            Message::FileDoubleClicked(selected_files[0].0),
                        ));
                    }
                    if !locked && has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::BACKUP_RESTORE,
                            "Restore",
                            Message::OpenActionRestoreFiles,
                        ));
                    }
                    if has_restorable_file {
                        has_primary_group = true;
                        items = items.push(icon_menu_button(
                            icons::EXPORT,
                            "Export...",
                            Message::ExportSelectedFiles,
                        ));
                    }

                    let has_secondary_group = is_single;
                    if has_primary_group && has_secondary_group {
                        items = items.push(rule::horizontal(1));
                    }

                    if is_single {
                        items = items.push(icon_menu_button(
                            icons::LOG,
                            "Log",
                            Message::OpenFileHistory(selected_files[0].1.path.clone()),
                        ));
                    }
                    if can_blame {
                        items = items.push(icon_menu_button(
                            icons::BLAME,
                            "Blame",
                            Message::BlameSelectedFile(selected_files[0].1.path.clone()),
                        ));
                    }
                    if is_single {
                        items = items.push(icon_menu_button(
                            icons::FILE_DIRECTORY,
                            "Open in Explorer",
                            Message::OpenContainingFolder,
                        ));
                    }

                    if has_primary_group || has_secondary_group {
                        items = items.push(rule::horizontal(1));
                    }

                    let rel_paths: Vec<&str> =
                        selected_files.iter().map(|(_, f)| f.path.as_str()).collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Relative Path",
                        Message::CopyHash(rel_paths.join("\n")),
                    ));
                    let full_paths: Vec<String> = selected_files
                        .iter()
                        .map(|(_, f)| {
                            self.working_dir
                                .join(&f.path)
                                .to_string_lossy()
                                .into_owned()
                        })
                        .collect();
                    items = items.push(icon_menu_button(
                        icons::CONTENT_COPY,
                        "Copy Full Path",
                        Message::CopyHash(full_paths.join("\n")),
                    ));
                }
                *pos
            }
        };

        let menu_box = container(items)
            .padding(4)
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::MenuBg.from_iced(theme))),
                border: Border {
                    color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            });

        let positioned = column![
            Space::new().height(Length::Fixed(pos.y.min(440.0))),
            row![
                Space::new().width(Length::Fixed(pos.x.min((self.window_width - 236.0).max(0.0)))),
                menu_box
            ],
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        mouse_area(positioned)
            .on_press(Message::CloseContextMenu)
            .on_right_press(Message::CloseContextMenu)
            .into()
    }

    /// 日付範囲指定モーダルダイアログ（From / To 入力欄とカレンダーピッカー起動ボタン）を構築します。
    fn view_date_dialog(&self, d: &DateRangeDialogState) -> Element<'_, Message> {
        let placeholder = tr(self.lang, TextKey::DateRangePlaceholder);
        let card = container(
            column![
                text(tr(self.lang, TextKey::DateRangeDialogTitle)).size(16),
                row![
                    text("From:")
                        .size(13)
                        .width(Length::Fixed(48.0)),
                    text_input(placeholder, &d.start_date)
                        .on_input(Message::DateDialogStartChanged)
                        .size(13)
                        .padding(6),
                    button(text(icons::CALENDAR.to_string()).font(ICON_FONT).size(13))
                        .padding([5, 8])
                        .on_press(Message::DatePickerOpen(DatePickerTarget::Start)),
                    button(text("x").size(12))
                        .padding([5, 8])
                        .on_press(Message::DateDialogStartClear),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    text("To:")
                        .size(13)
                        .width(Length::Fixed(48.0)),
                    text_input(placeholder, &d.end_date)
                        .on_input(Message::DateDialogEndChanged)
                        .size(13)
                        .padding(6),
                    button(text(icons::CALENDAR.to_string()).font(ICON_FONT).size(13))
                        .padding([5, 8])
                        .on_press(Message::DatePickerOpen(DatePickerTarget::End)),
                    button(text("x").size(12))
                        .padding([5, 8])
                        .on_press(Message::DateDialogEndClear),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                row![
                    space::horizontal(),
                    button(text(tr(self.lang, TextKey::DateRangeApply)).size(13))
                        .padding([6, 14])
                        .on_press(Message::DateDialogApply),
                    button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                        .padding([6, 12])
                        .on_press(Message::DateDialogClose),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .width(380),
        )
        .padding(16)
        .style(crate::views::card_container_style);

        // 画面外クリックで意図せず入力内容が破棄されないよう、背景クリックでは閉じない
        let base_modal = crate::views::modal_backdrop(card, Message::Noop);

        if let Some(p) = &d.picker {
            let picker_modal = crate::views::modal_backdrop_on_press(
                self.view_date_picker(p),
                Message::DatePickerClose,
            );
            iced::widget::stack![base_modal, picker_modal].into()
        } else {
            base_modal
        }
    }

    /// カレンダー型日付ピッカー（年月切り替えヘッダー・曜日ヘッダー・日付グリッド）を構築します。
    fn view_date_picker(&self, p: &DatePickerState) -> Element<'_, Message> {
        let header = row![
            button(text("<").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerPrevMonth),
            space::horizontal(),
            text(format!("{:04} / {:02}", p.year, p.month)).size(14),
            space::horizontal(),
            button(text(">").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerNextMonth),
            button(text("x").size(12))
                .padding([2, 8])
                .on_press(Message::DatePickerClose),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let muted_color = crate::theme::color(
            crate::theme::current_resolved_theme(),
            crate::theme::ColorKey::TextMuted,
        );
        let weekdays = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
        let mut weekday_row = row![].spacing(2);
        for w in weekdays {
            weekday_row = weekday_row.push(
                container(text(w).size(11).color(muted_color))
                    .width(Length::Fixed(32.0))
                    .center_x(Length::Fixed(32.0)),
            );
        }

        let first_wd = weekday_sunday_zero(p.year, p.month, 1);
        let max_day = days_in_month(p.year, p.month);
        let mut grid = column![].spacing(2);
        let mut day = 1u32;
        for week in 0..6 {
            if day > max_day {
                break;
            }
            let mut week_row = row![].spacing(2);
            for wd in 0..7 {
                if (week == 0 && wd < first_wd) || day > max_day {
                    week_row = week_row.push(Space::new().width(32).height(26));
                } else {
                    let cur_day = day;
                    let is_sel = p.selected == Some((p.year, p.month, cur_day));
                    let btn = button(
                        container(text(format!("{cur_day}")).size(12))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fixed(32.0))
                    .height(Length::Fixed(26.0))
                    .padding(2)
                    .style(move |theme, status| {
                        let mut st = button::primary(theme, status);
                        if !is_sel {
                            st = button::secondary(theme, status);
                        }
                        st
                    })
                    .on_press(Message::DatePickerSelectDay(p.year, p.month, cur_day));
                    week_row = week_row.push(btn);
                    day += 1;
                }
            }
            grid = grid.push(week_row);
        }

        container(
            column![header, weekday_row, grid]
                .spacing(8)
                .width(Length::Fixed(236.0)),
        )
        .padding(12)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::MenuBg.from_iced(theme))),
            border: Border {
                color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        })
        .into()
    }

    /// 通知・エラーメッセージ表示用のモーダルダイアログ（コピーボタン・閉じるボタン付き）を構築します。
    fn view_notice_dialog<'a>(&self, msg: &'a str) -> Element<'a, Message> {
        crate::views::message_modal(
            crate::views::ModalSeverity::Warning,
            "Notice",
            container(scrollable(text(msg).size(13)).height(Length::Shrink)).max_height(240.0),
            420.0,
            Some(crate::views::ModalCopy {
                tooltip_label: tr(self.lang, TextKey::CopyButton),
                on_press: Message::CopyNotice,
            }),
            vec![
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .padding([6, 16])
                    .on_press(Message::CloseNotice)
                    .into(),
            ],
            Message::Noop,
        )
    }
}

/// Logs 画面の Diff 起動時に使用する比較リビジョン・ラベル情報。
#[derive(Debug, Clone, PartialEq, Eq)]
struct LogDiffRevisions {
    left_rev: String,
    right_rev: String,
    left_label: String,
    right_label: String,
    remerge_diff: bool,
}

/// 古い順→新しい順に並んだ選択コミット一覧から、Diff 比較リビジョンを解決します。
fn resolve_log_diff_revisions(
    selected_oldest_to_newest: &[&CommitEntry],
    merge_manual_only: bool,
    multi_include_parent: bool,
) -> Option<LogDiffRevisions> {
    let oldest = selected_oldest_to_newest.first()?;
    let newest = selected_oldest_to_newest.last()?;
    let use_parent = selected_oldest_to_newest.len() == 1 || multi_include_parent;
    let (left_rev, left_label) = if use_parent {
        (
            oldest
                .parents
                .first()
                .cloned()
                .unwrap_or_else(|| crate::git::constants::EMPTY_TREE_HASH.to_string()),
            oldest
                .parents
                .first()
                .map(|p| p.chars().take(7).collect())
                .unwrap_or_else(|| "(Empty)".to_string()),
        )
    } else {
        (oldest.full_hash.clone(), oldest.short_hash.clone())
    };
    let right_rev = newest.full_hash.clone();
    let right_label = newest.short_hash.clone();
    let remerge_diff =
        selected_oldest_to_newest.len() == 1 && newest.is_merge() && merge_manual_only;
    Some(LogDiffRevisions {
        left_rev,
        right_rev,
        left_label,
        right_label,
        remerge_diff,
    })
}

/// OS ネイティブのフォルダ選択ダイアログを開き、ユーザが選択したフォルダを返します。
fn pick_export_folder(initial_dir: &std::path::Path, title: &str) -> Option<PathBuf> {
    #[cfg(not(target_os = "linux"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if initial_dir.exists() {
            dialog = dialog.set_directory(initial_dir);
        }
        dialog.pick_folder()
    }
    #[cfg(target_os = "linux")]
    {
        let initial_str = initial_dir.to_string_lossy();
        let zenity_arg = format!("{}/", initial_str.trim_end_matches('/'));
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title",
                title,
                "--filename",
                &zenity_arg,
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getexistingdirectory", &initial_str, "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        crate::logger::log_line(
            "ERROR",
            "Failed to open folder picker: neither zenity nor kdialog is available",
        );
        None
    }
}

/// Export 時の保存先ファイルパスを決定します。
///
/// 相対パスに `..` や絶対パス要素が含まれる場合はパストラバーサル防止のためエラーを返します。
/// 単一・複数選択にかかわらず、常に `working_dir` からの相対ディレクトリ構造を保持して保存します。
fn resolve_export_target_path(
    dest_dir: &std::path::Path,
    rel_path: &str,
) -> Result<PathBuf, String> {
    let safe_rel = crate::temp_files::validate_safe_rel_path(rel_path)?;
    Ok(dest_dir.join(safe_rel))
}

/// Windows ファイルシステムにおける予約デバイス名・禁止文字・末尾空白/ドット・セグメント長を検証します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn validate_windows_rel_path(rel_path: &std::path::Path) -> Result<(), String> {
    const RESERVED_NAMES: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for comp in rel_path.components() {
        let std::path::Component::Normal(os_seg) = comp else {
            return Err(format!(
                "Invalid path component for Windows: {}",
                rel_path.display()
            ));
        };
        let seg = os_seg.to_string_lossy();
        if seg.encode_utf16().count() > 255 {
            return Err(format!(
                "Path segment exceeds Windows 255-character limit: {seg}"
            ));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "Path segment ends with trailing space or dot (invalid on Windows): '{seg}'"
            ));
        }
        if seg
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        {
            return Err(format!(
                "Path segment contains characters forbidden on Windows: '{seg}'"
            ));
        }
        let stem = seg.split('.').next().unwrap_or("");
        if RESERVED_NAMES
            .iter()
            .any(|r| stem.eq_ignore_ascii_case(r))
        {
            return Err(format!(
                "Path segment uses a Windows reserved device name: '{seg}'"
            ));
        }
    }
    Ok(())
}

/// 絶対パス文字列（`/` または `\` 区切り）を Windows 拡張長パス（`\\?\...` / `\\?\UNC\...`）形式へ変換します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn format_windows_long_path_str(abs_path: &str) -> String {
    let normalized = abs_path.replace('/', "\\");
    if normalized.starts_with(r"\\?\") {
        return normalized;
    }
    if let Some(unc_tail) = normalized.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc_tail}")
    } else {
        format!(r"\\?\{normalized}")
    }
}

/// Windows 上で `MAX_PATH` (260文字) 制限を回避するため、必要に応じて絶対化・`\\?\` プレフィックス付与を行います。
#[cfg(target_os = "windows")]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let clean = crate::git::command::strip_unc_prefix(&abs);
    PathBuf::from(format_windows_long_path_str(&clean.to_string_lossy()))
}

#[cfg(not(target_os = "windows"))]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    path.to_path_buf()
}

/// Export 時の I/O エラー（`MAX_PATH`・共有違反・アクセス拒否・容量不足など）を判別して詳細メッセージを整形します。
fn format_export_io_error_detail(
    display_path: &std::path::Path,
    action: &str,
    raw_os_error: Option<i32>,
    kind: std::io::ErrorKind,
    err_display: &str,
) -> String {
    let path_str = display_path.display().to_string();
    let path_char_len = path_str.encode_utf16().count();
    match raw_os_error {
        Some(206) => format!(
            "Path exceeds Windows MAX_PATH (260 chars) or filename length limit (255 chars) while attempting to {action} {path_str}: {err_display}"
        ),
        Some(3) | Some(123) if path_char_len >= 248 => format!(
            "Path may exceed Windows MAX_PATH (260 chars) limit (length={path_char_len}) while attempting to {action} {path_str}; try choosing a shallower destination folder: {err_display}"
        ),
        Some(32) | Some(33) => format!(
            "File is in use or locked by another process ({path_str}): {err_display}"
        ),
        Some(112) | Some(39) => format!(
            "Insufficient disk space at {path_str}: {err_display}"
        ),
        Some(19) => format!(
            "Destination drive is write-protected ({path_str}): {err_display}"
        ),
        Some(5) => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ if kind == std::io::ErrorKind::PermissionDenied => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ => format!("Failed to {action} {path_str}: {err_display}"),
    }
}

fn format_export_io_error(
    display_path: &std::path::Path,
    action: &str,
    err: &std::io::Error,
) -> String {
    format_export_io_error_detail(
        display_path,
        action,
        err.raw_os_error(),
        err.kind(),
        &err.to_string(),
    )
}

/// 指定コミットから選択ファイルをエクスポート先ディレクトリへ書き出します（バックグラウンド実行用）。
fn export_commit_files_sync(
    working_dir: &std::path::Path,
    full_hash: &str,
    dest_dir: &std::path::Path,
    paths: &[String],
) -> Result<ExportSummary, String> {
    let mut exported_count = 0usize;
    let mut failed_count = 0usize;
    let mut first_error: Option<String> = None;
    let mut seen_paths_ci: HashSet<String> = HashSet::new();

    let mut record_error = |rel: &str, err: String| {
        failed_count += 1;
        if first_error.is_none() {
            first_error = Some(format!("{rel}: {err}"));
        }
    };

    let clean_dest_dir = crate::git::command::strip_unc_prefix(dest_dir);

    for rel in paths {
        let target_path = match resolve_export_target_path(&clean_dest_dir, rel) {
            Ok(p) => p,
            Err(e) => {
                record_error(rel, e);
                continue;
            }
        };

        #[cfg(target_os = "windows")]
        {
            if let Ok(safe_rel) = crate::temp_files::validate_safe_rel_path(rel) {
                if let Err(e) = validate_windows_rel_path(&safe_rel) {
                    record_error(rel, e);
                    continue;
                }
            }
            let normalized_ci = rel.replace('\\', "/").to_lowercase();
            if !seen_paths_ci.insert(normalized_ci) {
                record_error(
                    rel,
                    format!(
                        "Case-insensitive path collision on Windows (would overwrite earlier exported file): {rel}"
                    ),
                );
                continue;
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = &mut seen_paths_ci;
        }

        let out = match crate::git::repo::GitRepo::new(working_dir)
            .command(false)
            .args(["show", &format!("{full_hash}:{rel}")])
            .output()
        {
            Ok(o) => o,
            Err(e) => {
                record_error(rel, format!("Failed to run git show: {e}"));
                continue;
            }
        };

        if !out.status.success() {
            let err = crate::git::output::format_git_command_error(&out, "git show");
            record_error(rel, err);
            continue;
        }

        let fs_target_path = to_windows_fs_path(&target_path);
        if let Some(parent) = target_path.parent() {
            let fs_parent = fs_target_path.parent().unwrap_or(parent);
            if let Err(e) = std::fs::create_dir_all(fs_parent) {
                record_error(rel, format_export_io_error(parent, "create directory", &e));
                continue;
            }
        }

        if let Err(e) = std::fs::write(&fs_target_path, &out.stdout) {
            record_error(rel, format_export_io_error(&target_path, "write", &e));
            continue;
        }

        exported_count += 1;
    }

    if exported_count == 0 && failed_count > 0 {
        let detail = first_error
            .unwrap_or_else(|| "Unknown error".to_string());
        return Err(format!(
            "Failed to export {failed_count} file(s).\nFirst error: {detail}"
        ));
    }

    Ok(ExportSummary {
        dest_dir: clean_dest_dir,
        exported_count,
        failed_count,
        first_error,
    })
}

/// 指定されたパスをエクスプローラーで開きます（`select_file` が `true` の場合は `/select,` でファイルを選択）。
fn open_in_explorer(path: &std::path::Path, select_file: bool) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let clean = crate::git::command::strip_unc_prefix(path);
        let normalized = clean.to_string_lossy().replace('/', "\\");
        let mut cmd = std::process::Command::new("explorer.exe");
        if select_file {
            cmd.arg(format!("/select,{normalized}"));
        } else {
            cmd.arg(normalized);
        }
        cmd.spawn()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = if select_file {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        std::process::Command::new("xdg-open").arg(target).spawn()?;
    }
    Ok(())
}

/// 非ドラッグ時のグローバルイベントフィルタ。
///
/// `CursorMoved` は `store_last_cursor` への保存のみに留め、`ButtonReleased(Left)` も破棄して
/// 不要な `update()` / `view()` 再構築を抑止します。
fn listen_events_idle(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// スプリッター / カラム境界ドラッグ中のグローバルイベントフィルタ。
fn listen_events_dragging(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// 指定インデックスの行がビューポート中央付近に表示される縦スクロール位置を算出します。
fn compute_commit_scroll_offset(
    index: usize,
    total_items: usize,
    row_height: f32,
    viewport_height: f32,
) -> f32 {
    if total_items == 0 || row_height <= 0.0 {
        return 0.0;
    }
    let vp_h = viewport_height.max(row_height);
    let total_h = total_items as f32 * row_height;
    let max_y = (total_h - vp_h).max(0.0);
    let clamped_idx = index.min(total_items - 1);
    (clamped_idx as f32 * row_height - (vp_h - row_height) * 0.5).clamp(0.0, max_y)
}

/// パス文字列を `(ファイル名, ディレクトリ部分)` に分割します（ディレクトリ区切りなし時は `""`）。
fn split_file_and_dir(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((d, n)) => (n, d),
        None => (path, ""),
    }
}

/// 大文字・小文字を区別しない比較を優先し、同値時は元の文字列順で比較します。
fn compare_ci(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase()
        .cmp(&b.to_ascii_lowercase())
        .then_with(|| a.cmp(b))
}

/// 変更ファイル一覧の1行分の表示文字列（表示ファイル名, ディレクトリ名, 変更数）を生成します。
///
/// 不要な `String` 確保を避けるため、借用または静的文字列で済む項目は `Cow::Borrowed` を返します。
fn format_file_row_fields(f: &LogFileChange) -> (Cow<'_, str>, Cow<'_, str>, Cow<'_, str>) {
    let (file_name, dir_name) = match f.path.rsplit_once('/') {
        Some((d, _)) => {
            let split_at = d.len() + 1;
            (&f.path[split_at..], Cow::Borrowed(&f.path[..split_at]))
        }
        None => (f.path.as_str(), Cow::Borrowed("")),
    };
    let display_file = if let Some(old) = &f.old_path {
        Cow::Owned(format!("{file_name} [<- {old}]"))
    } else {
        Cow::Borrowed(file_name)
    };
    let changes_str = if f.is_submodule {
        Cow::Borrowed("Submodule")
    } else if f.is_binary {
        Cow::Borrowed("Binary")
    } else {
        Cow::Owned(format!("+{} / -{}", f.added.unwrap_or(0), f.deleted.unwrap_or(0)))
    };
    (display_file, dir_name, changes_str)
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

/// `YYYY/MM/DD` または `YYYY-MM-DD` 形式の文字列を `(year, month, day)` にパースします。
fn parse_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let normalized = raw.trim().replace('-', "/");
    let mut parts = normalized.split('/');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&m) {
        return None;
    }
    let max_d = days_in_month(y, m);
    if !(1..=max_d).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// 現在日時（UTC 基準）から `(year, month)` を算出します。
fn today_ym() -> (i32, u32) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i32) + (era as i32) * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m)
}

/// 指定年がうるう年かどうかを判定します。
fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

/// 指定年月の日数（28〜31）を返します。
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// ツェラーの公式を用いて、指定年月日の曜日（0=日曜 .. 6=土曜）を返します。
fn weekday_sunday_zero(year: i32, month: u32, day: u32) -> u32 {
    let mut y = year;
    let mut m = month as i32;
    if m < 3 {
        m += 12;
        y -= 1;
    }
    let k = y % 100;
    let j = y / 100;
    let h = (day as i32 + (13 * (m + 1)) / 5 + k + k / 4 + j / 4 + 5 * j) % 7;
    // Zeller: 0=Saturday, 1=Sunday, ..., 6=Friday -> convert to 0=Sunday..6=Saturday
    ((h + 6) % 7) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_resolve_export_target_path_preserves_structure() {
        let dest = Path::new("/tmp/export/selected");
        assert_eq!(
            resolve_export_target_path(dest, "src/views/logs.rs").unwrap(),
            dest.join("src/views/logs.rs")
        );
        assert_eq!(
            resolve_export_target_path(dest, "README.md").unwrap(),
            dest.join("README.md")
        );
        assert!(resolve_export_target_path(dest, "../secret.txt").is_err());
        assert!(resolve_export_target_path(dest, "src/../../secret.txt").is_err());
        assert!(resolve_export_target_path(dest, "/etc/passwd").is_err());
        assert!(resolve_export_target_path(dest, "C:\\Windows\\win.ini").is_err());
    }

    #[test]
    fn test_validate_windows_rel_path() {
        assert!(validate_windows_rel_path(Path::new("src/views/logs.rs")).is_ok());
        assert!(validate_windows_rel_path(Path::new("CON.txt")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/nul")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/LPT1.log")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/file?.txt")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/file:1.txt")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/trailing.")).is_err());
        assert!(validate_windows_rel_path(Path::new("dir/trailing ")).is_err());
        let long_seg = "a".repeat(256);
        assert!(validate_windows_rel_path(Path::new(&long_seg)).is_err());
    }

    #[test]
    fn test_format_windows_long_path_str() {
        assert_eq!(
            format_windows_long_path_str(r"C:\Users\sho\export\a.txt"),
            r"\\?\C:\Users\sho\export\a.txt"
        );
        assert_eq!(
            format_windows_long_path_str("C:/Users/sho/export/a.txt"),
            r"\\?\C:\Users\sho\export\a.txt"
        );
        assert_eq!(
            format_windows_long_path_str(r"\\server\share\export\a.txt"),
            r"\\?\UNC\server\share\export\a.txt"
        );
        assert_eq!(
            format_windows_long_path_str(r"\\?\C:\already\prefixed.txt"),
            r"\\?\C:\already\prefixed.txt"
        );
    }

    #[test]
    fn test_format_export_io_error_detail() {
        let short_path = Path::new(r"C:\out\a.txt");
        let long_str = format!(r"C:\{}", "a/".repeat(130));
        let long_path = Path::new(&long_str);

        let err_206 = format_export_io_error_detail(
            short_path,
            "write",
            Some(206),
            std::io::ErrorKind::Other,
            "filename too long",
        );
        assert!(err_206.contains("MAX_PATH"));

        let err_3_long = format_export_io_error_detail(
            long_path,
            "create directory",
            Some(3),
            std::io::ErrorKind::NotFound,
            "path not found",
        );
        assert!(err_3_long.contains("MAX_PATH"));

        let err_32 = format_export_io_error_detail(
            short_path,
            "write",
            Some(32),
            std::io::ErrorKind::Other,
            "sharing violation",
        );
        assert!(err_32.contains("locked"));

        let err_112 = format_export_io_error_detail(
            short_path,
            "write",
            Some(112),
            std::io::ErrorKind::Other,
            "disk full",
        );
        assert!(err_112.contains("disk space"));

        let err_perm = format_export_io_error_detail(
            short_path,
            "write",
            Some(5),
            std::io::ErrorKind::PermissionDenied,
            "access denied",
        );
        assert!(err_perm.contains("Access denied"));
    }

    #[test]
    fn test_export_commit_files_sync_single_multi_and_errors() {
        let unique = format!(
            "crustgit_test_export_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let root = std::env::temp_dir().join(unique);
        let repo_dir = root.join("repo");
        std::fs::create_dir_all(repo_dir.join("sub/dir")).unwrap();

        let run_git = |args: &[&str]| -> String {
            let out = crate::git::repo::GitRepo::new(&repo_dir)
                .command(false)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };

        run_git(&["init", "-b", "main"]);
        run_git(&["config", "user.name", "Test User"]);
        run_git(&["config", "user.email", "test@example.com"]);
        std::fs::write(repo_dir.join("sub/dir/hello.txt"), "hello world\n").unwrap();
        std::fs::write(repo_dir.join("root.txt"), "root body\n").unwrap();
        run_git(&["add", "."]);
        run_git(&["commit", "-m", "initial"]);
        let head = run_git(&["rev-parse", "HEAD"]);

        // 1. 単一ファイル選択: working_dir からの相対ディレクトリ階層を保持して保存されること
        let dest_single = root.join("out_single");
        let summary = export_commit_files_sync(
            &repo_dir,
            &head,
            &dest_single,
            &["sub/dir/hello.txt".to_string()],
        )
        .expect("single export should succeed");
        assert_eq!(summary.exported_count, 1);
        assert_eq!(summary.failed_count, 0);
        assert_eq!(summary.first_error, None);
        assert_eq!(
            std::fs::read_to_string(dest_single.join("sub/dir/hello.txt")).unwrap(),
            "hello world\n"
        );
        assert!(!dest_single.join("hello.txt").exists());

        // 2. 複数ファイル選択: 相対ディレクトリ階層を保持して保存されること
        let dest_multi = root.join("out_multi");
        let summary = export_commit_files_sync(
            &repo_dir,
            &head,
            &dest_multi,
            &["sub/dir/hello.txt".to_string(), "root.txt".to_string()],
        )
        .expect("multi export should succeed");
        assert_eq!(summary.exported_count, 2);
        assert_eq!(summary.failed_count, 0);
        assert_eq!(
            std::fs::read_to_string(dest_multi.join("sub/dir/hello.txt")).unwrap(),
            "hello world\n"
        );
        assert_eq!(
            std::fs::read_to_string(dest_multi.join("root.txt")).unwrap(),
            "root body\n"
        );

        // 3. 一部失敗（存在しないパス混在）: 成功数・失敗数・最初のエラー詳細が収集されること
        let dest_partial = root.join("out_partial");
        let summary = export_commit_files_sync(
            &repo_dir,
            &head,
            &dest_partial,
            &["missing.txt".to_string(), "root.txt".to_string()],
        )
        .expect("partial export should return Ok with failure counts");
        assert_eq!(summary.exported_count, 1);
        assert_eq!(summary.failed_count, 1);
        assert!(
            summary
                .first_error
                .as_deref()
                .unwrap_or("")
                .contains("missing.txt"),
            "unexpected first_error: {:?}",
            summary.first_error
        );

        // 4. 全件失敗: Err でエラー詳細が返ること
        let dest_fail = root.join("out_fail");
        let err = export_commit_files_sync(
            &repo_dir,
            &head,
            &dest_fail,
            &["does_not_exist.txt".to_string()],
        )
        .expect_err("all-failed export should return Err");
        assert!(err.contains("Failed to export 1 file(s)"));
        assert!(err.contains("does_not_exist.txt"));

        let _ = std::fs::remove_dir_all(&root);
    }

    fn make_test_commit(hash: &str, parents: Vec<&str>) -> CommitEntry {
        CommitEntry {
            full_hash: hash.to_string(),
            short_hash: hash.chars().take(7).collect(),
            parents: parents.into_iter().map(str::to_string).collect(),
            refs: Vec::new(),
            subject: "msg".to_string(),
            body: String::new(),
            author_name: "Test".to_string(),
            author_email: "test@example.com".to_string(),
            date: "2026-01-01".to_string(),
        }
    }

    #[test]
    fn test_resolve_log_diff_revisions_single_root_merge_and_multi() {
        assert!(resolve_log_diff_revisions(&[], false, false).is_none());

        // 1. 単一選択（multi_include_parent に関わらず ^1 -> self、親なし時は EMPTY_TREE_HASH -> self）
        let root = make_test_commit("1111111aaaaaaaa", vec![]);
        for include_parent in [false, true] {
            let res = resolve_log_diff_revisions(&[&root], false, include_parent).unwrap();
            assert_eq!(res.left_rev, crate::git::constants::EMPTY_TREE_HASH);
            assert_eq!(res.right_rev, "1111111aaaaaaaa");
            assert_eq!(res.left_label, "(Empty)");
            assert_eq!(res.right_label, "1111111");
            assert!(!res.remerge_diff);
        }

        // 単一通常コミット（multi_include_parent = false でも ^1 -> self）
        let c2 = make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]);
        for include_parent in [false, true] {
            let res = resolve_log_diff_revisions(&[&c2], false, include_parent).unwrap();
            assert_eq!(res.left_rev, "1111111aaaaaaaa");
            assert_eq!(res.right_rev, "2222222bbbbbbbb");
            assert_eq!(res.left_label, "1111111");
            assert_eq!(res.right_label, "2222222");
            assert!(!res.remerge_diff);
        }

        // 単一マージコミット（merge_manual_only = true）
        let merge = make_test_commit("3333333cccccccc", vec!["2222222bbbbbbbb", "9999999dddddddd"]);
        let res = resolve_log_diff_revisions(&[&merge], true, false).unwrap();
        assert_eq!(res.left_rev, "2222222bbbbbbbb");
        assert_eq!(res.right_rev, "3333333cccccccc");
        assert_eq!(res.left_label, "2222222");
        assert_eq!(res.right_label, "3333333");
        assert!(res.remerge_diff);

        // 2. 複数選択 + multi_include_parent = false（oldest -> newest）
        let res = resolve_log_diff_revisions(&[&c2, &merge], true, false).unwrap();
        assert_eq!(res.left_rev, "2222222bbbbbbbb");
        assert_eq!(res.right_rev, "3333333cccccccc");
        assert_eq!(res.left_label, "2222222");
        assert_eq!(res.right_label, "3333333");
        assert!(!res.remerge_diff);

        // 複数選択 + multi_include_parent = false で oldest が初回コミットの場合も oldest -> newest
        let res = resolve_log_diff_revisions(&[&root, &c2], false, false).unwrap();
        assert_eq!(res.left_rev, "1111111aaaaaaaa");
        assert_eq!(res.right_rev, "2222222bbbbbbbb");
        assert_eq!(res.left_label, "1111111");
        assert_eq!(res.right_label, "2222222");
        assert!(!res.remerge_diff);

        // 3. 複数選択 + multi_include_parent = true（oldest^1 -> newest、親なし時は EMPTY_TREE_HASH -> newest）
        let res = resolve_log_diff_revisions(&[&c2, &merge], true, true).unwrap();
        assert_eq!(res.left_rev, "1111111aaaaaaaa");
        assert_eq!(res.right_rev, "3333333cccccccc");
        assert_eq!(res.left_label, "1111111");
        assert_eq!(res.right_label, "3333333");
        assert!(!res.remerge_diff);

        let res = resolve_log_diff_revisions(&[&root, &c2], false, true).unwrap();
        assert_eq!(res.left_rev, crate::git::constants::EMPTY_TREE_HASH);
        assert_eq!(res.right_rev, "2222222bbbbbbbb");
        assert_eq!(res.left_label, "(Empty)");
        assert_eq!(res.right_label, "2222222");
        assert!(!res.remerge_diff);
    }

    #[test]
    fn test_compute_virtual_window_boundaries() {
        // 空リスト
        assert_eq!(
            compute_fixed_virtual_window(0, 22.0, 0.0, 220.0, 3),
            (0, 0, 0.0, 0.0)
        );

        // 先頭付近（1000件, viewport=220px -> 10行+1, overscan=3 -> 0..14）
        let (s, e, top, bot) = compute_fixed_virtual_window(1000, 22.0, 0.0, 220.0, 3);
        assert_eq!((s, e), (0, 14));
        assert_eq!(top, 0.0);
        assert_eq!(bot, (1000 - 14) as f32 * 22.0);

        // 中間付近（offset=220.0 -> first_visible=10, start=7, end=10+11+3=24）
        let (s, e, top, bot) = compute_fixed_virtual_window(1000, 22.0, 220.0, 220.0, 3);
        assert_eq!((s, e), (7, 24));
        assert_eq!(top, 7.0 * 22.0);
        assert_eq!(bot, (1000 - 24) as f32 * 22.0);

        // 末尾付近（範囲外オフセットでもクランプされる）
        let (s, e, top, bot) = compute_fixed_virtual_window(100, 22.0, 5000.0, 220.0, 3);
        assert_eq!(e, 100);
        assert!(s <= e);
        assert_eq!(top, s as f32 * 22.0);
        assert_eq!(bot, 0.0);
    }

    #[test]
    fn test_compute_commit_scroll_offset() {
        // 空リスト
        assert_eq!(compute_commit_scroll_offset(0, 0, 22.0, 220.0), 0.0);

        // 先頭付近は 0.0 にクランプ
        assert_eq!(compute_commit_scroll_offset(0, 101, 22.0, 220.0), 0.0);
        assert_eq!(compute_commit_scroll_offset(2, 101, 22.0, 220.0), 0.0);

        // 中央（index = 50, total = 101, row = 22.0, vp = 220.0 -> 50*22 - (220-22)/2 = 1100 - 99 = 1001.0）
        assert_eq!(compute_commit_scroll_offset(50, 101, 22.0, 220.0), 1001.0);

        // 末尾付近は max_y = 101*22 - 220 = 2002.0 にクランプ
        assert_eq!(compute_commit_scroll_offset(100, 101, 22.0, 220.0), 2002.0);

        // 全体高さがビューポート以下の場合は 0.0
        assert_eq!(compute_commit_scroll_offset(3, 5, 22.0, 220.0), 0.0);
    }

    #[test]
    fn test_special_view_mode_saves_and_restores_filters() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.commits = vec![
            make_test_commit("1111111aaaaaaaa", vec![]),
            make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]),
            make_test_commit("3333333cccccccc", vec!["2222222bbbbbbbb"]),
        ];
        app.commit_selection.selected.insert(1);
        app.commit_selection.last_clicked = Some(1);
        app.commits_scroll_offset_y = 22.0;
        app.limit = 2000;
        app.search_kind = SearchKind::Author;
        app.search_query = "Taro".to_string();
        app.start_date = "2026/01/01".to_string();
        app.end_date = "2026/01/31".to_string();

        // 1. Surrounding 突入で現在の検索・日付フィルタ・上限・選択・スクロール位置が退避されること
        app.enter_special_view_mode(SpecialViewMode::Surrounding("2222222bbbbbbbb".to_string()));
        assert_eq!(
            app.special_mode,
            SpecialViewMode::Surrounding("2222222bbbbbbbb".to_string())
        );
        assert_eq!(app.search_query, "");
        assert_eq!(app.start_date, "");
        assert_eq!(app.end_date, "");
        let saved = app.saved_filters.as_ref().expect("saved_filters must exist");
        assert_eq!(saved.limit, 2000);
        assert_eq!(saved.selected_hashes, vec!["2222222bbbbbbbb".to_string()]);
        assert_eq!(saved.last_clicked_hash.as_deref(), Some("2222222bbbbbbbb"));
        assert_eq!(saved.scroll_offset_y, 22.0);

        // 2. 特殊モード中は Target / Search / Date 変更メッセージがガードされて無視されること
        let _ = app.update(Message::TargetChanged("other".to_string()));
        let _ = app.update(Message::ShowOutOfScopeToggled(true));
        let _ = app.update(Message::SearchQueryChanged("Hanako".to_string()));
        let _ = app.update(Message::ClearSearch);
        let _ = app.update(Message::OpenDateDialog);
        let _ = app.update(Message::ClearDateFilter);
        assert!(app.date_dialog.is_none());
        assert_eq!(app.search_query, "");
        assert!(app.saved_filters.is_some());

        // 3. 続けて MergedCommits へチェーンしても最初の退避内容が上書きされないこと
        app.enter_special_view_mode(SpecialViewMode::MergedCommits("3333333cccccccc".to_string()));
        assert_eq!(
            app.special_mode,
            SpecialViewMode::MergedCommits("3333333cccccccc".to_string())
        );
        assert_eq!(
            app.saved_filters.as_ref().unwrap().selected_hashes,
            vec!["2222222bbbbbbbb".to_string()]
        );

        // 4. BackToNormalLogs で退避していたフィルタ・上限が復元され通常モードへ戻ること
        let _ = app.update(Message::BackToNormalLogs);
        assert_eq!(app.special_mode, SpecialViewMode::Normal);
        assert_eq!(app.search_kind, SearchKind::Author);
        assert_eq!(app.search_query, "Taro");
        assert_eq!(app.start_date, "2026/01/01");
        assert_eq!(app.end_date, "2026/01/31");
        assert_eq!(app.limit, 2000);
        assert!(app.saved_filters.is_none());
    }

    #[test]
    fn test_logs_loaded_restore_selection_and_scroll_and_fallback() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.top_pane_height = 220.0;
        app.commits_viewport_height = 220.0;
        let entries: Vec<CommitEntry> = (0..50)
            .map(|i| make_test_commit(&format!("{i:07x}aaaaaaaa"), vec![]))
            .collect();

        // 1. 複数選択とスクロール位置が復元されること
        app.logs_req_id = 10;
        let _ = app.update(Message::LogsLoaded {
            req_id: 10,
            entries: entries.clone(),
            sync_map: HashMap::new(),
            first_parent_hashes: HashSet::new(),
            restore: LogsLoadRestore::RestoreSelection {
                selected_hashes: vec![
                    entries[15].full_hash.clone(),
                    entries[20].full_hash.clone(),
                ],
                last_clicked_hash: Some(entries[20].full_hash.clone()),
                scroll_offset_y: 330.0,
            },
        });
        assert_eq!(app.commit_selection.sorted_indices(), vec![15, 20]);
        assert_eq!(app.commit_selection.last_clicked, Some(20));
        assert_eq!(app.commits_scroll_offset_y, 330.0);

        // 2. 復元対象が存在しない場合は先頭(0)とスクロール0.0へフォールバックすること
        app.logs_req_id = 11;
        let _ = app.update(Message::LogsLoaded {
            req_id: 11,
            entries,
            sync_map: HashMap::new(),
            first_parent_hashes: HashSet::new(),
            restore: LogsLoadRestore::RestoreSelection {
                selected_hashes: vec!["deadbeefdeadbeef".to_string()],
                last_clicked_hash: Some("deadbeefdeadbeef".to_string()),
                scroll_offset_y: 330.0,
            },
        });
        assert_eq!(app.commit_selection.sorted_indices(), vec![0]);
        assert_eq!(app.commit_selection.last_clicked, Some(0));
        assert_eq!(app.commits_scroll_offset_y, 0.0);
    }

    #[test]
    fn move_to_parent_commit_selects_in_list_or_falls_back_to_surrounding() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        let parent_hash = "1111111aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let child_hash = "2222222bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let missing_parent_hash = "3333333ccccccccccccccccccccccccccccccccc";
        app.commits = vec![
            make_test_commit(child_hash, vec![parent_hash]),
            make_test_commit(parent_hash, vec![missing_parent_hash]),
        ];
        app.commit_selection.selected.insert(0);
        app.commit_selection.last_clicked = Some(0);
        app.merge_manual_only = true;
        app.context_menu = Some(ContextMenuState::Commit {
            pos: Point::new(10.0, 10.0),
        });

        // 1. 現在の一覧内に親コミットがある場合はその行が単一選択され、通常モードのまま移動する
        let _ = app.update(Message::MoveToParentCommit(parent_hash.to_string()));
        assert!(app.context_menu.is_none());
        assert_eq!(app.special_mode, SpecialViewMode::Normal);
        assert_eq!(app.commit_selection.sorted_indices(), vec![1]);
        assert_eq!(app.commit_selection.last_clicked, Some(1));
        assert!(!app.merge_manual_only);

        // 2. 現在の一覧内に親コミットがない場合は周辺コミット表示モードへフォールバックする
        let _ = app.update(Message::MoveToParentCommit(missing_parent_hash.to_string()));
        assert_eq!(
            app.special_mode,
            SpecialViewMode::Surrounding(missing_parent_hash.to_string())
        );
    }

    #[test]
    fn test_fit_text_with_ellipsis_respects_measured_width() {
        use crate::views::table_utils::fit_text_with_ellipsis;
        let font = iced::Font::DEFAULT;
        let size = Pixels(13.0);
        let sample = "gh-161311: Fix introductory text in `collections.abc` and related docs";
        let full_w = measure_text_width(sample, font, size);

        // 十分な幅があれば省略されない
        assert_eq!(fit_text_with_ellipsis(sample, full_w + 1.0, font, size), sample);

        // 狭い幅では "..." 付きになり、結果の描画幅が max_width 以下に収まる
        let target_w = full_w * 0.55;
        let fitted = fit_text_with_ellipsis(sample, target_w, font, size);
        assert!(fitted.ends_with("..."));
        assert!(fitted.len() < sample.len());
        assert!(measure_text_width(&fitted, font, size) <= target_w + 0.01);
    }

    #[test]
    fn test_files_col_double_click_expands_and_toggles_back() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.commit_files = vec![LogFileChange {
            status: "A".to_string(),
            path: "Misc/NEWS.d/next/Core_and_Builtins/2026-11-03-20-28-15.gh-issue-161288.LjkC_U.rst".to_string(),
            old_path: None,
            added: Some(3),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        }];
        app.rebuild_filtered_files_cache();

        assert!(app.files_table_cols.file_col_width.is_none());

        // 1回目クリック: ドラッグ開始（まだ自動幅のまま）
        let _ = app.update(Message::FilesColHandlePressed(FilesColTarget::File));
        assert!(app.files_table_cols.file_col_width.is_none());

        // 2回目クリック（400ms以内＝ダブルクリック）: 最大幅へ展開
        let _ = app.update(Message::FilesColHandlePressed(FilesColTarget::File));
        let expanded = app
            .files_table_cols
            .file_col_width
            .expect("expanded width should be set");
        assert!(expanded > 220.0);

        // 再度ダブルクリック: 自動幅（None）へトグルバック
        let _ = app.update(Message::FilesColHandlePressed(FilesColTarget::File));
        let _ = app.update(Message::FilesColHandlePressed(FilesColTarget::File));
        assert!(app.files_table_cols.file_col_width.is_none());
    }

    #[test]
    fn test_files_table_columns_initial_widths_never_collapse() {
        let cols = FilesTableColumns::new(1000.0);
        let (file_w, dir_w, changes_w) = cols.effective_widths(1000.0);
        assert!(file_w > 200.0);
        assert!(dir_w > 300.0);
        assert_eq!(changes_w, 100.0);
        let total = cols.row_total_width(1000.0);
        assert!(total > 800.0 && total <= 1000.0);
    }

    #[test]
    fn test_is_loading_files_lifecycle_and_click_blocking() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        assert!(!app.is_loading_files);

        let sample_commit = CommitEntry {
            full_hash: "1111111111111111111111111111111111111111".to_string(),
            short_hash: "1111111".to_string(),
            date: "2026/12/17 10:00:00".to_string(),
            author_name: "Alice".to_string(),
            author_email: "alice@example.com".to_string(),
            subject: "commit 1".to_string(),
            body: String::new(),
            parents: vec![],
            refs: vec![],
        };

        // 1. LogsLoaded でコミットがある場合はファイル取得が始まり is_loading_files == true
        let logs_req = app.logs_req_id;
        let _ = app.update(Message::LogsLoaded {
            req_id: logs_req,
            entries: vec![sample_commit],
            sync_map: HashMap::new(),
            first_parent_hashes: HashSet::new(),
            restore: LogsLoadRestore::SelectIndex(Some(0)),
        });
        assert!(app.is_loading_files);
        let active_files_req = app.files_req_id;

        // 2. ローディング中はファイル行のクリック・右クリックを無視する
        app.commit_files = vec![LogFileChange {
            status: "M".to_string(),
            path: "a.rs".to_string(),
            old_path: None,
            added: Some(1),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        }];
        app.rebuild_filtered_files_cache();
        let _ = app.update(Message::FileClicked(0));
        assert!(app.file_selection.selected.is_empty());
        let _ = app.update(Message::FileRightClicked(0));
        assert!(app.file_selection.selected.is_empty());
        assert!(app.context_menu.is_none());

        // 3. 古い req_id の CommitFilesLoaded は無視され、is_loading_files は true のまま
        let _ = app.update(Message::CommitFilesLoaded {
            req_id: active_files_req - 1,
            files: vec![],
            merged_subs: vec![],
        });
        assert!(app.is_loading_files);

        // 4. 最新の req_id の CommitFilesLoaded で is_loading_files == false に戻りクリック可能になる
        let _ = app.update(Message::CommitFilesLoaded {
            req_id: active_files_req,
            files: vec![LogFileChange {
                status: "M".to_string(),
                path: "b.rs".to_string(),
                old_path: None,
                added: Some(2),
                deleted: Some(1),
                is_binary: false,
                is_submodule: false,
            }],
            merged_subs: vec![],
        });
        assert!(!app.is_loading_files);
        assert_eq!(app.commit_files.len(), 1);
        let _ = app.update(Message::FileClicked(0));
        assert!(app.file_selection.selected.contains(&0));

        // 5. コミット 0 件の LogsLoaded では is_loading_files == false になる
        app.is_loading_files = true;
        let _ = app.update(Message::LogsLoaded {
            req_id: app.logs_req_id,
            entries: vec![],
            sync_map: HashMap::new(),
            first_parent_hashes: HashSet::new(),
            restore: LogsLoadRestore::SelectIndex(Some(0)),
        });
        assert!(!app.is_loading_files);
    }

    #[test]
    fn test_format_file_row_fields_submodule_takes_priority_over_binary() {
        let f = LogFileChange {
            status: "M".to_string(),
            path: "libs/sub".to_string(),
            old_path: None,
            added: None,
            deleted: None,
            is_binary: true,
            is_submodule: true,
        };
        let (file_name, dir_name, changes_str) = format_file_row_fields(&f);
        assert_eq!(file_name, "sub");
        assert_eq!(dir_name, "libs/");
        assert_eq!(changes_str, "Submodule");
    }

    #[test]
    fn test_files_sort_by_file_and_directory_and_clear() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.is_loading_files = false;
        let make = |path: &str| LogFileChange {
            status: "M".to_string(),
            path: path.to_string(),
            old_path: None,
            added: Some(1),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        };
        app.commit_files = vec![
            make("b/alpha.rs"),
            make("a/zebra.rs"),
            make("root.rs"),
            make("a/beta.rs"),
        ];
        app.rebuild_filtered_files_cache();
        assert_eq!(app.cached_filtered_files, vec![0, 1, 2, 3]);

        // File 昇順: alpha.rs (0), beta.rs (3), root.rs (2), zebra.rs (1)
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
        assert_eq!(app.file_sort, Some((FileSortColumn::File, SortDirection::Asc)));
        assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

        // File 降順
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
        assert_eq!(app.file_sort, Some((FileSortColumn::File, SortDirection::Desc)));
        assert_eq!(app.cached_filtered_files, vec![1, 2, 3, 0]);

        // 3回目クリックで解除 (None)
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
        assert_eq!(app.file_sort, None);
        assert_eq!(app.cached_filtered_files, vec![0, 1, 2, 3]);

        // Directory 昇順: "" (2: root.rs), "a" (3: beta.rs, 1: zebra.rs), "b" (0: alpha.rs)
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::Directory));
        assert_eq!(
            app.file_sort,
            Some((FileSortColumn::Directory, SortDirection::Asc))
        );
        assert_eq!(app.cached_filtered_files, vec![2, 3, 1, 0]);

        // 別カラム (File) クリック時は Asc に切り替わる
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
        assert_eq!(app.file_sort, Some((FileSortColumn::File, SortDirection::Asc)));
        assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

        // フィルタ併用時もソート順を維持する ("a/" または "alpha" にマッチ: 0, 1, 3)
        let _ = app.update(Message::FileFilterChanged("a".to_string()));
        assert_eq!(app.cached_filtered_files, vec![0, 3, 1]);
    }

    #[test]
    fn test_files_shift_selection_follows_sorted_display_order() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.is_loading_files = false;
        let make = |path: &str| LogFileChange {
            status: "M".to_string(),
            path: path.to_string(),
            old_path: None,
            added: Some(1),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        };
        app.commit_files = vec![
            make("b/alpha.rs"), // idx 0
            make("a/zebra.rs"), // idx 1
            make("root.rs"),    // idx 2
            make("a/beta.rs"),  // idx 3
        ];
        app.rebuild_filtered_files_cache();

        // File 昇順 -> 表示順: [0 (alpha.rs), 3 (beta.rs), 2 (root.rs), 1 (zebra.rs)]
        let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
        assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

        // 1行目 (orig_idx 0) をクリック後、3行目 (orig_idx 2) を Shift+クリック
        let _ = app.update(Message::FileClicked(0));
        app.modifiers = Modifiers::SHIFT;
        let _ = app.update(Message::FileClicked(2));

        // 表示順で 0..=2 の範囲にある [0, 3, 2] が選択され、idx 1 は含まれない
        assert_eq!(app.file_selection.sorted_indices(), vec![0, 2, 3]);
    }

    #[test]
    fn test_compute_target_dropdown_width_bounds() {
        let ja_scope = tr(Lang::Ja, TextKey::ShowOutOfScope);
        let ja_exit = tr(Lang::Ja, TextKey::ExitFocusedView);

        // チェックボックスなし・広幅では上限 360px
        let w_root_wide = compute_target_dropdown_width(1400.0, false, ja_scope, false, ja_exit);
        assert_eq!(w_root_wide, 360.0);

        // チェックボックスあり・広幅では上限 320px
        let w_sub_wide = compute_target_dropdown_width(1400.0, true, ja_scope, false, ja_exit);
        assert_eq!(w_sub_wide, 320.0);

        // 最小ウィンドウ幅 + 日本語チェックボックス + 特殊モードでも折り返さず 120..=320 に収まる
        let w_min = compute_target_dropdown_width(
            MIN_WINDOW_WIDTH,
            true,
            ja_scope,
            true,
            ja_exit,
        );
        assert!((120.0..=320.0).contains(&w_min));
    }

    #[test]
    fn test_target_options_cache_ellipsizes_long_branches_and_preserves_value() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        app.rel_anchor = "crates/crustgit".to_string();

        let long_branch = format!("origin/{}", "a".repeat(120));
        let snap = LogsHeaderSnapshot {
            current_branch: "main".to_string(),
            branches: vec!["main".to_string(), long_branch.clone(), "origin/main".to_string()],
            ..Default::default()
        };
        let _ = app.update(Message::HeaderLoaded(snap));

        let main_opt = app
            .cached_target_options
            .iter()
            .find(|o| o.value == "main")
            .expect("main option should exist");
        assert_eq!(main_opt.label, "main");

        let long_opt = app
            .cached_target_options
            .iter()
            .find(|o| o.value == long_branch)
            .expect("long branch option should exist");
        assert_eq!(long_opt.value, long_branch);
        assert!(long_opt.label.ends_with("..."));
        assert!(long_opt.label.len() < long_branch.len());

        let text_max_w = (app.target_dropdown_width - 40.0).max(40.0);
        let measured = measure_text_width(&long_opt.label, app_default_font(), Pixels(13.0));
        assert!(measured <= text_max_w + 0.01);

        // 選択中 Target が長いブランチの場合もキャッシュに省略表示が反映される
        let _ = app.update(Message::TargetChanged(long_branch.clone()));
        assert_eq!(app.cached_selected_target.value, long_branch);
        assert!(app.cached_selected_target.label.ends_with("..."));
    }

    #[test]
    fn test_escape_closes_overlays_in_priority_order_and_blocks_refresh() {
        let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
        let initial_req_id = app.logs_req_id;

        // 全オーバーレイを開いた状態を作る
        app.context_menu = Some(ContextMenuState::Commit {
            pos: Point::new(10.0, 20.0),
        });
        let _ = app.update(Message::OpenDateDialog);
        let _ = app.update(Message::DatePickerOpen(DatePickerTarget::Start));
        app.action_ctrl.open_delete_tag(vec!["v1.0.0".to_string()], app.lang);
        app.notice_dialog = Some("notice".to_string());

        // モーダル表示中は Refresh (F5) が抑止されること
        assert!(app.has_open_modal());
        let _ = app.update(Message::Refresh);
        assert_eq!(app.logs_req_id, initial_req_id);

        // 1. notice_dialog が最初に閉じる
        let _ = app.update(Message::EscapePressed);
        assert!(app.notice_dialog.is_none());
        assert!(app.action_ctrl.has_open_modal());

        // 2. action_ctrl モーダルが閉じる
        let _ = app.update(Message::EscapePressed);
        assert!(!app.action_ctrl.has_open_modal());
        assert!(app.date_dialog.as_ref().and_then(|d| d.picker.as_ref()).is_some());

        // 3. date_dialog のカレンダーピッカーが閉じる（ダイアログ本体はまだ開いたまま）
        let _ = app.update(Message::EscapePressed);
        assert!(app.date_dialog.is_some());
        assert!(app.date_dialog.as_ref().and_then(|d| d.picker.as_ref()).is_none());

        // 4. date_dialog 本体が閉じる
        let _ = app.update(Message::EscapePressed);
        assert!(app.date_dialog.is_none());
        assert!(app.context_menu.is_some());

        // 5. context_menu が閉じる
        let _ = app.update(Message::EscapePressed);
        assert!(app.context_menu.is_none());
        assert!(!app.has_open_modal());
    }
}

