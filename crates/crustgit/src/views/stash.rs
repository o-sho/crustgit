//! Stash 連携機能（Create Stash モーダルおよび Stash Manager 独立ウィンドウ）UI モジュール。
//!
//! - `CreateStashState`: `git stash push` による新規 Stash 作成モーダル（440x210）
//! - `StashManagerApp` / `StashManagerState`: 独立ウィンドウ版 Stash Manager（一覧、変更ファイル一覧、Diff 起動、Apply / Pop / Create branch / Drop / Clear All）

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use iced::widget::{
    button, checkbox, column, container, mouse_area, row, rule, scrollable, space, stack, text,
    text_input, Column, Space,
};
use iced::{Alignment, Background, Border, Element, Length, Point, Size, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git_runner::{
    check_ref_name_conflict, decode_git_output, format_git_command_error, new_git_command,
    strip_unc_prefix, RefTargetKind,
};
use crate::i18n::{tr, tr_ref_conflict, Lang, TextKey};
use crate::logger;
use crate::settings::{detect_external_tools, AppSettings, DetectedTools, DiffMergeToolKind};
use crate::views::changes_data::parse_porcelain_z;
use crate::views::{badge_container, icon_menu_button};

/// Git の空ツリーオブジェクトハッシュ（`-u` 未追跡ファイルの Diff 比較元として使用）。
const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Stash Manager 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 780.0;
/// Stash Manager 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 520.0;
/// Stash Manager 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 520.0;
/// Stash Manager 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 360.0;
/// 上ペイン（Stash 一覧）の固定行高（上下パディング込み）。
const STASH_ROW_HEIGHT: f32 = 26.0;
/// 下ペイン（変更ファイル一覧）の固定行高（上下パディング込み）。
const FILE_ROW_HEIGHT: f32 = 24.0;
/// 仮想スクロールの前後オーバースキャン行数。
const VIRTUAL_OVERSCAN: usize = 3;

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
// Create Stash モーダル
// ============================================================================

/// `Create Stash` モーダル用のメッセージ。
#[derive(Debug, Clone)]
pub enum CreateStashMsg {
    /// Stash メッセージ入力欄の変更。
    MessageChanged(String),
    /// 「未追跡ファイルを含める (`-u`)」チェックボックスの切り替え。
    ToggleIncludeUntracked(bool),
    /// 「インデックスを保持する (`--keep-index`)」チェックボックスの切り替え。
    ToggleKeepIndex(bool),
    /// Stash 作成の実行（Enter キーまたは Stash ボタン押下）。
    Submit,
    /// モーダルのキャンセル（Cancel ボタン押下）。
    Cancel,
    /// バックグラウンドの `git stash push` 実行完了通知（リクエスト ID と結果）。
    PushFinished(u64, Result<bool, String>),
}

/// `Create Stash` モーダルの更新結果。
pub enum CreateStashOutcome {
    /// モーダル継続表示。
    Open,
    /// キャンセルにより閉じた。
    Closed,
    /// Stash 作成成功により閉じた（親画面の Refresh が必要）。
    Created,
    /// 保存する変更がなかった（`"No local changes to save"`）。
    NoChanges,
    /// 作成失敗（エラーメッセージ付き）。
    Failed(String),
}

/// 新規 Stash 作成（`git stash push`）モーダル状態。
#[derive(Debug, Clone)]
pub struct CreateStashState {
    /// 対象 Git リポジトリの作業ディレクトリ。
    working_dir: PathBuf,
    /// ユーザーが入力した Stash メッセージ（任意）。
    message: String,
    /// `-u` (`--include-untracked`) オプションを有効にするか。
    include_untracked: bool,
    /// `--keep-index` オプションを有効にするか。
    keep_index: bool,
    /// `git stash push` 実行中フラグ（二重送信防止および UI 無効化用）。
    loading: bool,
    /// 非同期リクエストの世代管理 ID（古いレスポンスの破棄用）。
    request_id: u64,
}

impl CreateStashState {
    /// 新しい `CreateStashState` インスタンスを生成します。
    pub fn new(working_dir: PathBuf) -> Self {
        Self {
            working_dir,
            message: String::new(),
            include_untracked: false,
            keep_index: false,
            loading: false,
            request_id: 0,
        }
    }

    /// メッセージを処理し、非同期タスクと結果（`CreateStashOutcome`）を返します。
    pub fn update(&mut self, msg: CreateStashMsg) -> (Task<CreateStashMsg>, CreateStashOutcome) {
        match msg {
            CreateStashMsg::MessageChanged(s) => {
                // 入力された Stash メッセージを保持
                self.message = s;
                (Task::none(), CreateStashOutcome::Open)
            }
            CreateStashMsg::ToggleIncludeUntracked(v) => {
                // `-u` オプションの状態を更新
                self.include_untracked = v;
                (Task::none(), CreateStashOutcome::Open)
            }
            CreateStashMsg::ToggleKeepIndex(v) => {
                // `--keep-index` オプションの状態を更新
                self.keep_index = v;
                (Task::none(), CreateStashOutcome::Open)
            }
            // キャンセル時は即座にモーダルを閉じる
            CreateStashMsg::Cancel => (Task::none(), CreateStashOutcome::Closed),
            CreateStashMsg::Submit => {
                // 既に実行中なら二重実行を防ぐ
                if self.loading {
                    return (Task::none(), CreateStashOutcome::Open);
                }
                // リクエスト ID をインクリメントしてローディング状態へ移行
                self.request_id += 1;
                let req_id = self.request_id;
                self.loading = true;

                // チェックボックスとメッセージ入力に応じて `git stash push` の引数を組み立てる
                let mut args = vec!["stash".to_string(), "push".to_string()];
                if self.include_untracked {
                    args.push("-u".to_string());
                }
                if self.keep_index {
                    args.push("--keep-index".to_string());
                }
                let trimmed = self.message.trim();
                if !trimmed.is_empty() {
                    args.push("-m".to_string());
                    args.push(trimmed.to_string());
                }

                // バックグラウンドスレッドで `git stash push` を非同期実行
                let dir = self.working_dir.clone();
                let task = Task::perform(
                    async move { run_git_stash_push(&dir, &args) },
                    move |res| CreateStashMsg::PushFinished(req_id, res),
                );
                (task, CreateStashOutcome::Open)
            }
            CreateStashMsg::PushFinished(req_id, res) => {
                // 古いリクエストの結果であれば無視する
                if req_id != self.request_id {
                    return (Task::none(), CreateStashOutcome::Open);
                }
                self.loading = false;
                // 実行結果に応じて親画面へ通知する Outcome を決定
                match res {
                    Ok(true) => (Task::none(), CreateStashOutcome::Created),
                    Ok(false) => (Task::none(), CreateStashOutcome::NoChanges),
                    Err(e) => (Task::none(), CreateStashOutcome::Failed(e)),
                }
            }
        }
    }

    /// モーダル UI を描画します。
    pub fn view(&self, lang: Lang) -> Element<'_, CreateStashMsg> {
        // 1. Stash メッセージ入力欄（ローディング中は編集・送信を無効化）
        let mut msg_input = text_input("Stash message (optional)...", &self.message);
        if !self.loading {
            msg_input = msg_input
                .on_input(CreateStashMsg::MessageChanged)
                .on_submit(CreateStashMsg::Submit);
        }

        // 2. オプションチェックボックス（未追跡ファイルを含める / インデックスを保持）
        let mut chk_untracked = checkbox(self.include_untracked)
            .label(tr(lang, TextKey::StashIncludeUntracked))
            .size(15)
            .text_size(13);
        let mut chk_keep = checkbox(self.keep_index)
            .label(tr(lang, TextKey::StashKeepIndex))
            .size(15)
            .text_size(13);
        if !self.loading {
            chk_untracked = chk_untracked.on_toggle(CreateStashMsg::ToggleIncludeUntracked);
            chk_keep = chk_keep.on_toggle(CreateStashMsg::ToggleKeepIndex);
        }

        // 3. フッターアクションボタン（Stash 実行 / Cancel）
        let mut cancel_btn = button(text(tr(lang, TextKey::CancelButton)).size(13)).padding([6, 14]);
        let mut stash_btn = button(text(if self.loading { "Stashing..." } else { "Stash" }).size(13))
            .padding([6, 14]);
        if !self.loading {
            cancel_btn = cancel_btn.on_press(CreateStashMsg::Cancel);
            stash_btn = stash_btn.on_press(CreateStashMsg::Submit);
        }

        // 4. モーダルカード全体のレイアウト構築（幅 440px）
        let card = container(
            column![
                text(tr(lang, TextKey::CreateStashTitle)).size(16),
                text(tr(lang, TextKey::StashMessageLabel)).size(13),
                msg_input.size(13).padding(6),
                chk_untracked.size(13),
                chk_keep.size(13),
                row![space::horizontal(), stash_btn, cancel_btn]
                    .spacing(8)
                    .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .width(440)
        .padding(16)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::SurfaceCardBg.from_iced(theme))),
            border: Border {
                color: crate::theme::ColorKey::SurfaceCardBorder.from_iced(theme),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });

        card.into()
    }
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
struct StashBranchDialogState {
    /// ブランチ作成元の Stash セレクタ（例: `stash@{0}`）。
    selector: String,
    /// `From: stash@{n}` 横のインフォアイコンに表示するツールチップ文字列。
    tooltip: Option<String>,
    /// 入力中の新しいブランチ名。
    branch_name: String,
}

/// Stash Manager 内の右クリックコンテキストメニュー対象。
#[derive(Debug, Clone)]
enum StashContextTarget {
    /// 上ペインの Stash 行（インデックス）。
    Stash(usize),
    /// 下ペインの変更ファイル行（インデックス）。
    File(usize),
}

/// Stash Manager 内の右クリックコンテキストメニュー状態。
#[derive(Debug, Clone)]
struct StashContextMenu {
    /// メニューを表示するウィンドウ内の座標。
    position: Point,
    /// 右クリックされた対象（Stash または File）。
    target: StashContextTarget,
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
    /// モーダル背景のイベント吸収用ダミーメッセージ。
    NoOp,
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
    Closed {
        info_notice: Option<String>,
    },
    /// 共通エラーダイアログ表示を依頼する。
    ShowError(String),
}

/// Stash 一覧閲覧・変更ファイル確認・Apply/Pop/Branch/Drop/Clear 操作モーダル状態。
#[derive(Debug, Clone)]
pub struct StashManagerState {
    /// 対象 Git リポジトリの作業ディレクトリ。
    working_dir: PathBuf,
    /// ヘッダー表示用の作業ディレクトリ文字列（UNC プレフィックス除去済みキャッシュ）。
    working_dir_display: String,
    /// 読み込まれた Stash エントリ一覧。
    stashes: Vec<StashDetailEntry>,
    /// 上ペインで選択中の Stash インデックス。
    selected_stash_idx: Option<usize>,
    /// 選択中 Stash に含まれる変更ファイル一覧。
    files: Vec<StashChangedFile>,
    /// 下ペインで選択中の変更ファイルインデックス。
    selected_file_idx: Option<usize>,
    /// Stash 一覧を読み込み中かどうか。
    loading_list: bool,
    /// 変更ファイル一覧を読み込み中かどうか。
    loading_files: bool,
    /// Apply / Pop / Branch / Drop / Clear 等の変更系アクションを実行中かどうか。
    loading_action: bool,
    /// Stash 一覧読み込みリクエストの世代管理 ID。
    list_request_id: u64,
    /// 変更ファイル一覧読み込みリクエストの世代管理 ID。
    files_request_id: u64,
    /// 変更系アクションリクエストの世代管理 ID。
    action_request_id: u64,
    /// 「Create Branch from Stash」サブダイアログの表示状態。
    create_branch_dialog: Option<StashBranchDialogState>,
    /// 「Drop Stash」確認ダイアログの対象セレクタ（`Some` で表示中）。
    drop_confirm: Option<String>,
    /// 「Clear All Stashes」確認ダイアログの表示フラグ。
    clear_confirm: bool,
    /// 現在のウィンドウサイズ（コンテキストメニューが画面外にはみ出さないようクランプする用）。
    window_size: Size,
    /// 上ペインのスクロール Y オフセット（仮想スクロール用）。
    stash_scroll_offset: f32,
    /// 上ペインのビューポート高さ（仮想スクロール用）。
    stash_viewport_height: f32,
    /// 下ペインのスクロール Y オフセット（仮想スクロール用）。
    files_scroll_offset: f32,
    /// 下ペインのビューポート高さ（仮想スクロール用）。
    files_viewport_height: f32,
    /// 表示中の右クリックコンテキストメニュー。
    context_menu: Option<StashContextMenu>,
    /// ファイル行のダブルクリック判定用（最後にクリックしたインデックスと時刻）。
    last_file_click: Option<(usize, Instant)>,
    /// 設定されている Diff/Merge ツール種別（BuiltIn / VSCode / WinMerge）。
    tool_kind: DiffMergeToolKind,
    /// 環境で検出された外部ツールのパス情報。
    detected_tools: DetectedTools,
}

impl StashManagerState {
    /// 新しい `StashManagerState` を生成し、初期 Stash 一覧の非同期読み込みタスクを返します。
    pub fn new(working_dir: PathBuf) -> (Self, Task<StashManagerMsg>) {
        let settings = AppSettings::load();
        let detected_tools = detect_external_tools();
        let working_dir_display = strip_unc_prefix(&working_dir)
            .to_string_lossy()
            .to_string();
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
            files_scroll_offset: 0.0,
            files_viewport_height: 240.0,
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
    fn trigger_load_list(&mut self) -> Task<StashManagerMsg> {
        self.list_request_id += 1;
        let req_id = self.list_request_id;
        self.loading_list = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move { load_stash_detail_list(&dir) },
            move |res| StashManagerMsg::ListLoaded(req_id, res),
        )
    }

    /// 指定された Stash セレクタの変更ファイル一覧を非同期で読み込むタスクを生成します。
    fn trigger_load_files(&mut self, selector: &str) -> Task<StashManagerMsg> {
        self.files_request_id += 1;
        let req_id = self.files_request_id;
        self.loading_files = true;
        self.files.clear();
        self.selected_file_idx = None;
        self.files_scroll_offset = 0.0;
        let dir = self.working_dir.clone();
        let sel = selector.to_string();
        Task::perform(
            async move { load_stash_files(&dir, &sel) },
            move |res| StashManagerMsg::FilesLoaded(req_id, res),
        )
    }

    /// 指定された Stash に対して `git stash apply` または `pop` を非同期実行するタスクを生成します。
    fn trigger_apply_or_pop(&mut self, selector: &str, is_pop: bool) -> Task<StashManagerMsg> {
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
    fn trigger_create_branch(&mut self, branch: &str, selector: &str) -> Task<StashManagerMsg> {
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
        Task::perform(
            async move { run_git_simple(&dir, &args) },
            move |res| StashManagerMsg::CreateBranchFinished(req_id, res),
        )
    }

    /// 指定された Stash を削除する（`git stash drop`）非同期タスクを生成します。
    fn trigger_drop(&mut self, selector: &str) -> Task<StashManagerMsg> {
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
        Task::perform(
            async move { run_git_simple(&dir, &args) },
            move |res| StashManagerMsg::MutateListFinished(req_id, res),
        )
    }

    /// すべての Stash を削除する（`git stash clear`）非同期タスクを生成します。
    fn trigger_clear_all(&mut self) -> Task<StashManagerMsg> {
        self.action_request_id += 1;
        let req_id = self.action_request_id;
        self.loading_action = true;
        let dir = self.working_dir.clone();
        let args = vec!["stash".to_string(), "clear".to_string()];
        Task::perform(
            async move { run_git_simple(&dir, &args) },
            move |res| StashManagerMsg::MutateListFinished(req_id, res),
        )
    }

    /// メッセージを処理し、非同期タスクと結果（`StashManagerOutcome`）を返します。
    pub fn update(
        &mut self,
        msg: StashManagerMsg,
        lang: Lang,
    ) -> (Task<StashManagerMsg>, StashManagerOutcome) {
        match msg {
            StashManagerMsg::Refresh => {
                // 設定と外部ツール検出を再読み込みした上で Stash 一覧を更新
                self.tool_kind = AppSettings::load().tool_kind;
                self.detected_tools = detect_external_tools();
                (self.trigger_load_list(), StashManagerOutcome::Open)
            }
            // 背景オーバーレイ等でイベントを吸収するための NoOp
            StashManagerMsg::NoOp => (Task::none(), StashManagerOutcome::Open),
            StashManagerMsg::ListLoaded(req_id, res) => {
                // 古いリクエストの結果は無視
                if req_id != self.list_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_list = false;
                match res {
                    Ok(list) => {
                        self.stashes = list;
                        if self.stashes.is_empty() {
                            // Stash が空になった場合は選択状態とファイル一覧もクリア
                            self.selected_stash_idx = None;
                            self.files.clear();
                            self.selected_file_idx = None;
                            (Task::none(), StashManagerOutcome::Open)
                        } else {
                            // 以前の選択位置を維持（範囲外なら末尾に丸める）、未選択なら先頭を選択
                            let idx = self
                                .selected_stash_idx
                                .map(|i| i.min(self.stashes.len() - 1))
                                .unwrap_or(0);
                            self.selected_stash_idx = Some(idx);
                            let sel = self.stashes[idx].selector.clone();
                            // 選択中 Stash の変更ファイル一覧を読み込む
                            (self.trigger_load_files(&sel), StashManagerOutcome::Open)
                        }
                    }
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::FilesLoaded(req_id, res) => {
                // 古いリクエストの結果は無視
                if req_id != self.files_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_files = false;
                match res {
                    Ok(files) => {
                        self.files = files;
                        // ファイルが1件以上あれば先頭を自動選択
                        self.selected_file_idx = if self.files.is_empty() { None } else { Some(0) };
                        (Task::none(), StashManagerOutcome::Open)
                    }
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::SelectStash(idx) => {
                self.context_menu = None;
                // 別の Stash が選択された場合のみ選択状態を更新し、変更ファイル一覧を再取得
                if idx < self.stashes.len() && self.selected_stash_idx != Some(idx) {
                    self.selected_stash_idx = Some(idx);
                    self.last_file_click = None;
                    let sel = self.stashes[idx].selector.clone();
                    (self.trigger_load_files(&sel), StashManagerOutcome::Open)
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::SelectFile(idx) => {
                self.context_menu = None;
                if idx < self.files.len() {
                    // 400ms 以内に同じファイル行が再クリックされた場合はダブルクリックと判定
                    let now = Instant::now();
                    let is_double = self.last_file_click.is_some_and(|(prev_idx, t)| {
                        prev_idx == idx && now.duration_since(t) <= Duration::from_millis(400)
                    });
                    self.selected_file_idx = Some(idx);
                    if is_double {
                        // ダブルクリック時は Diff ビューア（または外部 Diff ツール）を起動
                        self.last_file_click = None;
                        if let (Some(stash_entry), Some(file)) = (
                            self.selected_stash_idx.and_then(|i| self.stashes.get(i)),
                            self.files.get(idx),
                        )
                            && let Some(msg) = launch_stash_file_diff(
                                &self.working_dir,
                                &stash_entry.selector,
                                file,
                                self.tool_kind,
                                &self.detected_tools,
                                lang,
                            ) {
                                return (Task::none(), StashManagerOutcome::ShowError(msg));
                            }
                    } else {
                        // シングルクリック時は次回のダブルクリック判定用に時刻を記録
                        self.last_file_click = Some((idx, now));
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RightClickStash(idx) => {
                if idx < self.stashes.len() {
                    // 現在のカーソル位置に Stash 用コンテキストメニューを開く
                    self.context_menu = Some(StashContextMenu {
                        position: crate::views::load_last_cursor().unwrap_or(Point::ORIGIN),
                        target: StashContextTarget::Stash(idx),
                    });
                    // 未選択の Stash を右クリックした場合は選択状態も切り替えてファイルを読み込む
                    if self.selected_stash_idx != Some(idx) {
                        self.selected_stash_idx = Some(idx);
                        self.last_file_click = None;
                        let sel = self.stashes[idx].selector.clone();
                        return (self.trigger_load_files(&sel), StashManagerOutcome::Open);
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RightClickFile(idx) => {
                if idx < self.files.len() {
                    // 対象ファイルを選択状態にし、現在のカーソル位置に File 用コンテキストメニューを開く
                    self.selected_file_idx = Some(idx);
                    self.last_file_click = None;
                    self.context_menu = Some(StashContextMenu {
                        position: crate::views::load_last_cursor().unwrap_or(Point::ORIGIN),
                        target: StashContextTarget::File(idx),
                    });
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CloseContextMenu => {
                // コンテキストメニューを閉じる
                self.context_menu = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ClearStashSelection => {
                // 上ペイン余白クリック：Stash 選択と下ペインのファイル一覧をクリア
                self.context_menu = None;
                self.selected_stash_idx = None;
                self.files.clear();
                self.selected_file_idx = None;
                self.last_file_click = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ClearFileSelection => {
                // 下ペイン余白クリック：ファイル選択のみクリア
                self.context_menu = None;
                self.selected_file_idx = None;
                self.last_file_click = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ContextApply(idx) => {
                // メニューから Apply 選択：メニューを閉じて `git stash apply` を実行
                self.context_menu = None;
                if let Some(sel) = self.stashes.get(idx).map(|s| s.selector.clone()) {
                    (
                        self.trigger_apply_or_pop(&sel, false),
                        StashManagerOutcome::Open,
                    )
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::ContextPop(idx) => {
                // メニューから Pop 選択：メニューを閉じて `git stash pop` を実行
                self.context_menu = None;
                if let Some(sel) = self.stashes.get(idx).map(|s| s.selector.clone()) {
                    (
                        self.trigger_apply_or_pop(&sel, true),
                        StashManagerOutcome::Open,
                    )
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::ApplyOrPopFinished(req_id, _is_pop, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // 成功時はウィンドウを閉じ、コンフリクト時は通知バナー用メッセージを添えて閉じる
                match res {
                    Ok(ApplyOutcome::Success) => (
                        Task::none(),
                        StashManagerOutcome::Closed { info_notice: None },
                    ),
                    Ok(ApplyOutcome::Conflict) => (
                        Task::none(),
                        StashManagerOutcome::Closed {
                            info_notice: Some(tr(lang, TextKey::StashConflictBanner).to_string()),
                        },
                    ),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextCreateBranch(idx) => {
                // メニューから Create branch... 選択：ブランチ作成サブダイアログを開く
                self.context_menu = None;
                if let Some(entry) = self.stashes.get(idx) {
                    self.create_branch_dialog = Some(StashBranchDialogState {
                        selector: entry.selector.clone(),
                        tooltip: build_stash_tooltip(entry),
                        branch_name: String::new(),
                    });
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::BranchNameChanged(s) => {
                // ブランチ名入力時は ASCII ref 文字のみにフィルタリングして反映
                if let Some(dlg) = &mut self.create_branch_dialog {
                    dlg.branch_name = crate::views::filter_ascii_ref(&s);
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelCreateBranch => {
                self.create_branch_dialog = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::SubmitCreateBranch => {
                // ブランチ名が空でなければダイアログを閉じて `git stash branch` を実行
                if let Some(dlg) = &self.create_branch_dialog {
                    let branch = dlg.branch_name.trim().to_string();
                    if !branch.is_empty() {
                        if crate::git_runner::validate_git_ref_name(&branch).is_err() {
                            return (
                                Task::none(),
                                StashManagerOutcome::ShowError(
                                    tr(lang, TextKey::InvalidRefName).to_string(),
                                ),
                            );
                        }
                        if let Err(conflict) = check_ref_name_conflict(
                            &self.working_dir,
                            &branch,
                            RefTargetKind::Branch,
                            None,
                        ) {
                            return (
                                Task::none(),
                                StashManagerOutcome::ShowError(tr_ref_conflict(lang, &conflict)),
                            );
                        }
                        let selector = dlg.selector.clone();
                        self.create_branch_dialog = None;
                        let task = self.trigger_create_branch(&branch, &selector);
                        return (task, StashManagerOutcome::Open);
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CreateBranchFinished(req_id, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // ブランチ作成成功時は Stash Manager ウィンドウを閉じる
                match res {
                    Ok(()) => (
                        Task::none(),
                        StashManagerOutcome::Closed { info_notice: None },
                    ),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextDrop(idx) => {
                // メニューから Drop 選択：誤操作防止のため確認ダイアログを表示
                self.context_menu = None;
                if let Some(entry) = self.stashes.get(idx) {
                    self.drop_confirm = Some(entry.selector.clone());
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelDrop => {
                self.drop_confirm = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ConfirmDrop => {
                // Drop 確定：`git stash drop` を非同期実行
                if let Some(sel) = self.drop_confirm.take() {
                    let task = self.trigger_drop(&sel);
                    return (task, StashManagerOutcome::Open);
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RequestClearAll => {
                // Clear All 押下：Stash が1件以上あれば確認ダイアログを表示
                if !self.stashes.is_empty() {
                    self.clear_confirm = true;
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelClearAll => {
                self.clear_confirm = false;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ConfirmClearAll => {
                // Clear All 確定：`git stash clear` を非同期実行
                self.clear_confirm = false;
                let task = self.trigger_clear_all();
                (task, StashManagerOutcome::Open)
            }
            StashManagerMsg::MutateListFinished(req_id, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // `drop` / `clear` 完了後は Stash 一覧を再読み込みして画面を最新化
                match res {
                    Ok(()) => (self.trigger_load_list(), StashManagerOutcome::Open),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextDiff(idx) => {
                // ファイル用コンテキストメニューから Diff 選択：Diff ビューアまたは外部ツールを起動
                self.context_menu = None;
                if let (Some(stash_entry), Some(file)) = (
                    self.selected_stash_idx.and_then(|i| self.stashes.get(i)),
                    self.files.get(idx),
                )
                    && let Some(msg) = launch_stash_file_diff(
                        &self.working_dir,
                        &stash_entry.selector,
                        file,
                        self.tool_kind,
                        &self.detected_tools,
                        lang,
                    ) {
                        return (Task::none(), StashManagerOutcome::ShowError(msg));
                    }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::StashListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.stash_viewport_height
                };
                if (self.stash_scroll_offset - new_offset).abs() < 0.5
                    && (self.stash_viewport_height - effective_height).abs() < 0.5
                {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.stash_scroll_offset = new_offset;
                self.stash_viewport_height = effective_height;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::FilesListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.files_viewport_height
                };
                if (self.files_scroll_offset - new_offset).abs() < 0.5
                    && (self.files_viewport_height - effective_height).abs() < 0.5
                {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.files_scroll_offset = new_offset;
                self.files_viewport_height = effective_height;
                (Task::none(), StashManagerOutcome::Open)
            }
        }
    }

    /// モーダル UI を描画します。
    pub fn view(&self, lang: Lang) -> Element<'_, StashManagerMsg> {
        let busy = self.loading_list || self.loading_action;
        let has_stash = self
            .selected_stash_idx
            .and_then(|i| self.stashes.get(i))
            .is_some();

        // ====================================================================
        // 1. メインヘッダー（アイコン・タイトル・リポジトリパス・Loading・Clear All・Refresh）
        // ====================================================================
        let mut clear_btn =
            button(text(tr(lang, TextKey::ClearAllButton)).size(13)).padding([4, 10]);
        if !busy && !self.stashes.is_empty() {
            clear_btn = clear_btn.on_press(StashManagerMsg::RequestClearAll);
        }
        let mut refresh_btn =
            button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(14)).padding([4, 8]);
        if !busy {
            refresh_btn = refresh_btn.on_press(StashManagerMsg::Refresh);
        }
        let refresh_btn =
            crate::views::info_tooltip(refresh_btn, tr(lang, TextKey::RefreshButton));

        let resolved_theme = crate::theme::current_resolved_theme();
        let mut header = row![
            text(icons::STASH.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Stash").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            container(
                text(self.working_dir_display.as_str())
                    .size(14)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath))
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .clip(true),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if busy || self.loading_files {
            header = header.push(
                text(tr(lang, TextKey::LoadingLabel))
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            );
        }
        header = header.push(clear_btn).push(refresh_btn);

        // ====================================================================
        // 2. 上ペイン: Stash 一覧（高さ 45%）
        //    各行にセレクタバッジ・メッセージ・日時を表示し、左/右クリックをハンドル
        // ====================================================================
        let top_pane: Element<'_, StashManagerMsg> = if self.loading_list && self.stashes.is_empty()
        {
            container(text(tr(lang, TextKey::LoadingLabel)).size(13))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else if self.stashes.is_empty() {
            container(
                text(tr(lang, TextKey::StashManagerEmpty))
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                self.stashes.len(),
                STASH_ROW_HEIGHT,
                self.stash_scroll_offset,
                self.stash_viewport_height.max(100.0),
                VIRTUAL_OVERSCAN,
            );
            let mut content = Column::new().width(Length::Fill);
            // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界での子インデックスずれを防ぐ
            content = content.push(Space::new().height(top_spacer));

            for (idx, entry) in self.stashes.iter().enumerate().skip(start).take(end - start) {
                let selected = self.selected_stash_idx == Some(idx);
                let row_content = row![
                    badge_container(
                        text(&entry.selector).size(11),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg),
                    ),
                    container(
                        text(&entry.message)
                            .size(13)
                            .wrapping(text::Wrapping::None),
                    )
                    .width(Length::Fill)
                    .clip(true),
                    text(&entry.date_formatted)
                        .size(11)
                        .wrapping(text::Wrapping::None)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                let row_box = container(row_content)
                    .width(Length::Fill)
                    .height(Length::Fixed(STASH_ROW_HEIGHT))
                    .padding([2, 6])
                    .center_y(Length::Fixed(STASH_ROW_HEIGHT))
                    .style(move |_theme| list_row_container_style(selected, resolved_theme));

                // 各 Stash 行：左クリックで選択、右クリックでコンテキストメニュー表示
                content = content.push(
                    mouse_area(row_box)
                        .on_press(StashManagerMsg::SelectStash(idx))
                        .on_right_press(StashManagerMsg::RightClickStash(idx)),
                );
            }
            content = content.push(Space::new().height(bottom_spacer));

            // 余白クリックで Stash 選択を解除するための透明背景レイヤー
            let bg_clear = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press(StashManagerMsg::ClearStashSelection);

            stack![
                bg_clear,
                scrollable(content)
                    .on_scroll(StashManagerMsg::StashListScrolled)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        // ====================================================================
        // 3. 下ペイン: 選択中 Stash の変更ファイル一覧（高さ 55%）
        //    ステータス色分け・パス・リネーム元を表示し、ダブルクリック/右クリックで Diff 起動
        // ====================================================================
        let bottom_pane: Element<'_, StashManagerMsg> = if !has_stash {
            container(
                text(tr(lang, TextKey::StashSelectPrompt))
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else if self.loading_files {
            container(text(tr(lang, TextKey::LoadingLabel)).size(13))
                .padding(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else if self.files.is_empty() {
            container(
                text(tr(lang, TextKey::StashFilesEmpty))
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                self.files.len(),
                FILE_ROW_HEIGHT,
                self.files_scroll_offset,
                self.files_viewport_height.max(100.0),
                VIRTUAL_OVERSCAN,
            );
            let mut content = Column::new().width(Length::Fill);
            // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界での子インデックスずれを防ぐ
            content = content.push(Space::new().height(top_spacer));

            for (idx, file) in self.files.iter().enumerate().skip(start).take(end - start) {
                let selected = self.selected_file_idx == Some(idx);
                let status_color = match file.status_code.chars().next() {
                    Some('A') | Some('?') => {
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::GitAdded)
                    }
                    Some('D') => {
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::GitDeleted)
                    }
                    Some('R') | Some('C') => {
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed)
                    }
                    _ => crate::theme::color(resolved_theme, crate::theme::ColorKey::GitModified),
                };
                let mut row_content = row![
                    text(&file.status_code)
                        .size(12)
                        .color(status_color)
                        .width(34),
                    text(&file.path)
                        .size(13)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center);

                if let Some(orig) = &file.orig_path {
                    row_content = row_content.push(
                        text(format!("[← {orig}]"))
                            .size(12)
                            .wrapping(text::Wrapping::None)
                            .color(crate::theme::color(
                                resolved_theme,
                                crate::theme::ColorKey::TextMuted,
                            )),
                    );
                }

                let row_box = container(row_content)
                    .width(Length::Fill)
                    .height(Length::Fixed(FILE_ROW_HEIGHT))
                    .padding([2, 6])
                    .center_y(Length::Fixed(FILE_ROW_HEIGHT))
                    .clip(true)
                    .style(move |_theme| list_row_container_style(selected, resolved_theme));

                // 各ファイル行：左クリックで選択（ダブルクリックで Diff 起動）、右クリックでメニュー表示
                content = content.push(
                    mouse_area(row_box)
                        .on_press(StashManagerMsg::SelectFile(idx))
                        .on_right_press(StashManagerMsg::RightClickFile(idx)),
                );
            }
            content = content.push(Space::new().height(bottom_spacer));

            // 余白クリックでファイル選択を解除するための透明背景レイヤー
            let bg_clear = mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                .on_press(StashManagerMsg::ClearFileSelection);

            stack![
                bg_clear,
                scrollable(content)
                    .on_scroll(StashManagerMsg::FilesListScrolled)
                    .width(Length::Fill)
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        let body = column![
            container(top_pane)
                .width(Length::Fill)
                .height(Length::FillPortion(45))
                .padding(6)
                .style(crate::views::panel_container_style),
            container(bottom_pane)
                .width(Length::Fill)
                .height(Length::FillPortion(55))
                .padding(6)
                .style(crate::views::panel_container_style),
        ]
        .spacing(8)
        .height(Length::Fill);

        let base: Element<'_, StashManagerMsg> = container(column![header, body].spacing(10))
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();

        // ====================================================================
        // 4. レイヤー構成（ベース画面 + コンテキストメニュー + サブダイアログ）
        // ====================================================================
        let mut layers: Vec<Element<'_, StashManagerMsg>> = vec![base];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu));
        }

        // サブダイアログ表示中（親画面の上に重ねて表示し、イベントをブロックする）
        if let Some(dlg) = &self.create_branch_dialog {
            let valid = !dlg.branch_name.trim().is_empty();
            let mut create_btn =
                button(text(tr(lang, TextKey::CreateButton)).size(13)).padding([6, 14]);
            if valid && !busy {
                create_btn = create_btn.on_press(StashManagerMsg::SubmitCreateBranch);
            }
            let from_row: Element<'_, StashManagerMsg> = if let Some(tip) = &dlg.tooltip {
                let info_icon = container(
                    text(icons::INFO.to_string())
                        .font(ICON_FONT)
                        .size(13)
                        .color(crate::theme::color(
                            resolved_theme,
                            crate::theme::ColorKey::TextMuted,
                        )),
                )
                .center_x(20.0)
                .center_y(20.0);
                row![
                    text(format!("From: {}", dlg.selector)).size(12),
                    crate::views::info_tooltip(info_icon, tip.as_str()),
                ]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
            } else {
                text(format!("From: {}", dlg.selector)).size(12).into()
            };

            let card = container(
                column![
                    text(tr(lang, TextKey::CreateBranchFromStashTitle)).size(16),
                    from_row,
                    text(tr(lang, TextKey::StashBranchNameLabel)).size(13),
                    text_input("branch-name", &dlg.branch_name)
                        .on_input(StashManagerMsg::BranchNameChanged)
                        .on_submit(StashManagerMsg::SubmitCreateBranch)
                        .size(13)
                        .padding(6),
                    row![
                        space::horizontal(),
                        create_btn,
                        button(text(tr(lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(StashManagerMsg::CancelCreateBranch),
                    ]
                    .spacing(8),
                ]
                .spacing(10),
            )
            .width(440)
            .padding(16)
            .style(crate::views::card_container_style);

            layers.push(crate::views::modal_backdrop(card, StashManagerMsg::NoOp));
        } else if let Some(sel) = &self.drop_confirm {
            let body = column![
                text(tr(lang, TextKey::StashDropConfirm)).size(13),
                text(sel)
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
            ]
            .spacing(8);

            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(lang, TextKey::DropStashTitle),
                body,
                440.0,
                None,
                vec![
                    button(text(tr(lang, TextKey::DropButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::ConfirmDrop)
                        .into(),
                    button(text(tr(lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::CancelDrop)
                        .into(),
                ],
                StashManagerMsg::NoOp,
            ));
        } else if self.clear_confirm {
            let warning_badge = badge_container(
                row![
                    text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                    text(tr(lang, TextKey::StashClearAllWarning)).size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
            );
            let body = column![
                warning_badge,
                text(tr(lang, TextKey::StashClearAllConfirm)).size(13),
            ]
            .spacing(10);

            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(lang, TextKey::ClearAllStashesTitle),
                body,
                460.0,
                None,
                vec![
                    button(text(tr(lang, TextKey::ClearAllButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::ConfirmClearAll)
                        .into(),
                    button(text(tr(lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(StashManagerMsg::CancelClearAll)
                        .into(),
                ],
                StashManagerMsg::NoOp,
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 右クリックコンテキストメニュー（Stash 用 / File 用）を描画します。
    /// ウィンドウ端からはみ出さないように座標をクランプし、メニュー外クリックで閉じます。
    fn view_context_menu(&self, menu: &StashContextMenu) -> Element<'_, StashManagerMsg> {
        let busy = self.loading_list || self.loading_action;
        let mut items = column![].spacing(2).width(190.0);

        match menu.target {
            StashContextTarget::Stash(idx) => {
                if !busy {
                    items = items
                        .push(icon_menu_button(
                            icons::STASH_APPLY,
                            "Apply",
                            StashManagerMsg::ContextApply(idx),
                        ))
                        .push(icon_menu_button(
                            icons::STASH_POP,
                            "Pop",
                            StashManagerMsg::ContextPop(idx),
                        ))
                        .push(rule::horizontal(1))
                        .push(icon_menu_button(
                            icons::GIT_BRANCH,
                            "Create branch...",
                            StashManagerMsg::ContextCreateBranch(idx),
                        ))
                        .push(rule::horizontal(1))
                        .push(icon_menu_button(
                            icons::TRASH,
                            "Drop",
                            StashManagerMsg::ContextDrop(idx),
                        ));
                }
            }
            StashContextTarget::File(idx) => {
                if !busy {
                    items = items.push(icon_menu_button(
                        icons::DIFF,
                        "Diff",
                        StashManagerMsg::ContextDiff(idx),
                    ));
                }
            }
        }

        let card = container(items)
            .padding(4)
            .style(crate::views::menu_container_style);

        let menu_w = 198.0_f32;
        let menu_h = match menu.target {
            StashContextTarget::Stash(_) => 145.0_f32,
            StashContextTarget::File(_) => 42.0_f32,
        };
        let max_x = (self.window_size.width - menu_w - 8.0).max(0.0);
        let max_y = (self.window_size.height - menu_h - 8.0).max(0.0);
        let pos_x = menu.position.x.clamp(0.0, max_x);
        let pos_y = menu.position.y.clamp(0.0, max_y);

        let positioned = column![
            Space::new().height(pos_y),
            row![Space::new().width(pos_x), card],
        ];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(StashManagerMsg::CloseContextMenu)
        .on_right_press(StashManagerMsg::CloseContextMenu)
        .into()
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
    /// モーダル背景のイベント吸収用ダミーメッセージ。
    NoOp,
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
}

/// 独立ウィンドウ版 Stash Manager アプリケーション状態。
pub struct StashManagerApp {
    /// Stash Manager 本体の UI・ビジネスロジック状態。
    state: StashManagerState,
    /// UI 表示言語。
    lang: Lang,
    /// 表示中のエラーダイアログメッセージ。
    error_dialog: Option<String>,
    /// 表示中の通知ダイアログメッセージ（コンフリクト発生時など）。
    notice_dialog: Option<String>,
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

    /// ウィンドウイベント（カーソル位置記録・ウィンドウリサイズ）を購読します。
    ///
    /// `CursorMoved` は最新座標を `views::store_last_cursor` へ保存するだけに留めて
    /// 不要な `update()` / `view()` 再構築を抑止します。
    fn subscription(&self) -> iced::Subscription<StashManagerAppMsg> {
        iced::event::listen_with(listen_events)
    }

    /// アプリケーションレベルのメッセージ（ウィンドウ操作・ダイアログ・内部状態委譲）を処理します。
    fn update(&mut self, msg: StashManagerAppMsg) -> Task<StashManagerAppMsg> {
        match msg {
            StashManagerAppMsg::Inner(inner) => {
                let (task, outcome) = self.state.update(inner, self.lang);
                match outcome {
                    StashManagerOutcome::Open => task.map(StashManagerAppMsg::Inner),
                    StashManagerOutcome::Closed { info_notice } => {
                        if let Some(notice) = info_notice {
                            self.notice_dialog = Some(notice);
                            Task::none()
                        } else {
                            iced::window::latest().and_then(iced::window::close)
                        }
                    }
                    StashManagerOutcome::ShowError(err) => {
                        self.error_dialog = Some(err);
                        Task::none()
                    }
                }
            }
            StashManagerAppMsg::NoOp => Task::none(),
            StashManagerAppMsg::WindowResized(size) => {
                self.state.set_window_size(size);
                Task::none()
            }
            StashManagerAppMsg::DismissError => {
                self.error_dialog = None;
                Task::none()
            }
            StashManagerAppMsg::CopyError(err) => iced::clipboard::write(err),
            StashManagerAppMsg::CopyNotice(notice) => iced::clipboard::write(notice),
            StashManagerAppMsg::DismissNotice => {
                self.notice_dialog = None;
                iced::window::latest().and_then(iced::window::close)
            }
        }
    }

    /// ベース画面（`StashManagerState::view`）とエラー/通知ダイアログをレイヤー合成して描画します。
    fn view(&self) -> Element<'_, StashManagerAppMsg> {
        let base = self.state.view(self.lang).map(StashManagerAppMsg::Inner);
        let mut layers: Vec<Element<'_, StashManagerAppMsg>> = vec![base];

        if let Some(err) = &self.error_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Error,
                tr(self.lang, TextKey::OperationFailedTitle),
                scrollable(text(err.replace('\t', "    ")).size(13)).height(Length::Fixed(120.0)),
                460.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: StashManagerAppMsg::CopyError(err.clone()),
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(StashManagerAppMsg::DismissError)
                        .into(),
                ],
                StashManagerAppMsg::NoOp,
            ));
        } else if let Some(notice) = &self.notice_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Warning,
                tr(self.lang, TextKey::NoticeTitle),
                scrollable(text(notice.as_str()).size(13)).height(Length::Shrink),
                420.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: StashManagerAppMsg::CopyNotice(notice.clone()),
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(StashManagerAppMsg::DismissNotice)
                        .into(),
                ],
                StashManagerAppMsg::NoOp,
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// Stash Manager を独立ウィンドウとして起動します（初期 `780 x 520` / 最小 `520 x 360`）。
pub fn run_stash_manager_view(working_dir: PathBuf) {
    let win = iced::window::Settings {
        size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        icon: crate::load_app_icon(),
        ..Default::default()
    };

    let _ = iced::application(
        move || StashManagerApp::new(working_dir.clone()),
        StashManagerApp::update,
        StashManagerApp::view,
    )
    .title("CrustGit - Stash Manager")
    .settings({
        let (app_fonts, default_font) = load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .window(win)
    .subscription(StashManagerApp::subscription)
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &StashManagerApp| t.clone()
    })
    .run();
}


/// ツールチップ表示用に Stash の短縮ハッシュ・日時・1行目メッセージを整形します。
fn build_stash_tooltip(entry: &StashDetailEntry) -> Option<String> {
    let short_hash: String = entry.hash.chars().take(7).collect();
    let first_line = entry.message.lines().next().unwrap_or("").trim();
    let truncated = if first_line.chars().count() > 32 {
        let s: String = first_line.chars().take(32).collect();
        format!("{s}...")
    } else {
        first_line.to_string()
    };
    Some(format!(
        "Commit: {short_hash} ({})\nMessage: {truncated}",
        entry.date_formatted
    ))
}

/// `CursorMoved` を座標保存のみに留めて再描画を抑止するイベントフィルタ。
fn listen_events(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<StashManagerAppMsg> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            crate::views::store_last_cursor(position);
            None
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(StashManagerAppMsg::WindowResized(size))
        }
        _ => None,
    }
}

/// 固定行高リスト向けの仮想スクロール描画範囲 `(start, end, top_spacer, bottom_spacer)` を算出します。
fn compute_fixed_virtual_window(
    total_items: usize,
    row_height: f32,
    scroll_offset: f32,
    viewport_height: f32,
    overscan: usize,
) -> (usize, usize, f32, f32) {
    if total_items == 0 || row_height <= 0.0 {
        return (0, 0, 0.0, 0.0);
    }
    let first_visible = (scroll_offset.max(0.0) / row_height).floor() as usize;
    let visible_count = (viewport_height.max(0.0) / row_height).ceil() as usize + 1;
    let start = first_visible.saturating_sub(overscan).min(total_items);
    let end = (first_visible + visible_count + overscan).min(total_items);
    let top_spacer = start as f32 * row_height;
    let bottom_spacer = (total_items - end) as f32 * row_height;
    (start, end, top_spacer, bottom_spacer)
}

/// 選択状態に応じたリスト行コンテナのスタイルを返します。
fn list_row_container_style(
    selected: bool,
    resolved_theme: crate::theme::ResolvedTheme,
) -> container::Style {
    let bg = if selected {
        Some(Background::Color(crate::theme::color(
            resolved_theme,
            crate::theme::ColorKey::RowSelectedBg,
        )))
    } else {
        None
    };
    container::Style {
        background: bg,
        text_color: Some(crate::theme::color(
            resolved_theme,
            crate::theme::ColorKey::TextPrimary,
        )),
        border: Border {
            radius: 3.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

// ============================================================================
// Git コマンド・パース・Diff 起動ロジック
// ============================================================================

/// `git stash push` を実行し、実際に Stash が作成された場合は `Ok(true)`、
/// `"No local changes to save"` で終了した場合は `Ok(false)` を返します。
fn run_git_stash_push(working_dir: &Path, args: &[String]) -> Result<bool, String> {
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if !out.status.success() {
        let msg = format_git_command_error(&out, &cmd_str);
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    if is_no_local_changes_output(&out.stdout, &out.stderr) {
        logger::log_line("STASH_ACT", "No local changes to save");
        return Ok(false);
    }
    Ok(true)
}

/// `git stash push` の出力が「保存する変更なし（`No local changes to save`）」かどうかを判定します。
pub fn is_no_local_changes_output(stdout: &[u8], stderr: &[u8]) -> bool {
    let out_s = decode_git_output(stdout);
    let err_s = decode_git_output(stderr);
    out_s.contains("No local changes to save") || err_s.contains("No local changes to save")
}

/// 単一の Git コマンドを実行し、失敗時はデコード済みエラーメッセージを返します。
fn run_git_simple(working_dir: &Path, args: &[String]) -> Result<(), String> {
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if !out.status.success() {
        let msg = format_git_command_error(&out, &cmd_str);
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    Ok(())
}

/// `git stash apply` または `pop` を実行し、コンフリクト発生時は `ApplyOutcome::Conflict` として返します。
fn run_stash_apply_or_pop(
    working_dir: &Path,
    subcmd: &str,
    selector: &str,
) -> Result<ApplyOutcome, String> {
    let args = ["stash", subcmd, "--", selector];
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if out.status.success() {
        return Ok(ApplyOutcome::Success);
    }

    if has_unmerged_files(working_dir) {
        logger::log_line(
            "STASH_CONFLICT",
            &format!("`{cmd_str}` produced unmerged files"),
        );
        return Ok(ApplyOutcome::Conflict);
    }

    let msg = format_git_command_error(&out, &cmd_str);
    logger::log_line("ERROR", &msg);
    Err(msg)
}

/// 作業ツリーに未マージ（コンフリクト）ファイルが存在するかを確認します。
fn has_unmerged_files(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["--no-optional-locks", "status", "--porcelain", "-z"])
        .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let (unmerged, _, _, _) = parse_porcelain_z(&out.stdout);
    !unmerged.is_empty()
}


/// `git stash list -z` を実行して詳細 Stash 一覧を取得します。
pub fn load_stash_detail_list(working_dir: &Path) -> Result<Vec<StashDetailEntry>, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["stash", "list", "-z", "--format=%gd%x1f%H%x1f%gs%x1f%ci"])
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git stash list: {e}"))?;
    if !out.status.success() {
        return Err(format_git_command_error(&out, "git stash list"));
    }
    Ok(parse_stash_list_z(&out.stdout))
}

/// 指定 Stash の変更ファイル一覧（`-u` 未追跡ファイルを含む）を取得します。
pub fn load_stash_files(
    working_dir: &Path,
    selector: &str,
) -> Result<Vec<StashChangedFile>, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["stash", "show", "-u", "--name-status", "-z", "--", selector])
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git stash show: {e}"))?;
    if !out.status.success() {
        return Err(format_git_command_error(&out, "git stash show"));
    }
    if out.stdout.is_empty() {
        return Ok(Vec::new());
    }

    // `^3` ツリーが存在する場合のみ未追跡ファイル一覧を取得する
    let mut untracked_set = HashSet::new();
    let third_parent = format!("{selector}^3");
    let mut verify_cmd = new_git_command(working_dir, false);
    verify_cmd
        .args(["rev-parse", "--verify", "-q", &third_parent])
        .stdin(Stdio::null());
    if verify_cmd
        .output()
        .is_ok_and(|v| v.status.success())
    {
        let mut ls_cmd = new_git_command(working_dir, false);
        ls_cmd
            .args(["ls-tree", "-r", "--name-only", "-z", &third_parent])
            .stdin(Stdio::null());
        if let Ok(ls_out) = ls_cmd.output()
            && ls_out.status.success() {
                for token in ls_out.stdout.split(|&b| b == 0).filter(|t| !t.is_empty()) {
                    untracked_set.insert(decode_git_output(token));
                }
            }
    }

    // 全ツリー走査を避け、diff-tree --raw で変更対象のみから gitlink (160000) を判定する
    let parent_rev = format!("{selector}^");
    let submodule_paths = collect_gitlink_paths_from_diff_tree(working_dir, &parent_rev, selector);

    Ok(parse_stash_show_z(
        &out.stdout,
        &untracked_set,
        &submodule_paths,
    ))
}

/// `git diff-tree --no-commit-id -r -M -C --raw -z <left_rev> <right_rev>` からモード `160000`（gitlink）のパス集合を収集します。
fn collect_gitlink_paths_from_diff_tree(
    working_dir: &Path,
    left_rev: &str,
    right_rev: &str,
) -> HashSet<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "-M",
        "-C",
        "--raw",
        "-z",
        left_rev,
        right_rev,
    ])
    .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return HashSet::new();
    };
    if !out.status.success() {
        return HashSet::new();
    }
    parse_gitlink_paths_from_diff_tree_raw_z(&out.stdout)
}

/// `git diff-tree --raw -z` の出力からモード `160000`（gitlink）のパス集合を抽出します。
pub fn parse_gitlink_paths_from_diff_tree_raw_z(raw: &[u8]) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());
    while let Some(meta_tok) = tokens.next() {
        let meta = decode_git_output(meta_tok);
        if !meta.starts_with(':') {
            continue;
        }
        let mut parts = meta[1..].split_whitespace();
        let old_mode = parts.next().unwrap_or("");
        let new_mode = parts.next().unwrap_or("");
        let _old_oid = parts.next();
        let _new_oid = parts.next();
        let status = parts.next().unwrap_or("");
        let is_gitlink = old_mode == "160000" || new_mode == "160000";

        if status.starts_with('R') || status.starts_with('C') {
            let Some(old_tok) = tokens.next() else {
                break;
            };
            let Some(new_tok) = tokens.next() else {
                break;
            };
            if is_gitlink {
                set.insert(decode_git_output(old_tok).trim_end_matches('/').to_string());
                set.insert(decode_git_output(new_tok).trim_end_matches('/').to_string());
            }
        } else {
            let Some(path_tok) = tokens.next() else {
                break;
            };
            if is_gitlink {
                set.insert(decode_git_output(path_tok).trim_end_matches('/').to_string());
            }
        }
    }
    set
}

/// `git stash list -z --format="%gd%x1f%H%x1f%gs%x1f%ci"` のバイト列をパースします。
pub fn parse_stash_list_z(raw: &[u8]) -> Vec<StashDetailEntry> {
    raw.split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .filter_map(|rec| {
            let s = decode_git_output(rec);
            let mut parts = s.splitn(4, '\x1f');
            let selector = parts.next()?.trim().to_string();
            let hash = parts.next()?.trim().to_string();
            let message = parts.next()?.trim().to_string();
            let date_raw = parts.next()?.trim();
            Some(StashDetailEntry {
                selector,
                hash,
                message,
                date_formatted: format_stash_date(date_raw),
            })
        })
        .collect()
}

/// Git の `%ci` 日時文字列（`YYYY-MM-DD HH:MM:SS +ZZZZ`）を `yyyy/MM/dd HH:mm:ss` 形式に整形します。
pub fn format_stash_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(dt) = trimmed.get(..19)
        && dt.as_bytes().get(4) == Some(&b'-') && dt.as_bytes().get(7) == Some(&b'-') {
            return dt.replacen('-', "/", 2);
        }
    trimmed.to_string()
}

/// `git stash show -u --name-status -z` の出力をパースし、リネーム/コピーや未追跡・Submodule フラグを解決します。
pub fn parse_stash_show_z(
    raw: &[u8],
    untracked_paths: &HashSet<String>,
    submodule_paths: &HashSet<String>,
) -> Vec<StashChangedFile> {
    let mut files = Vec::new();
    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());

    while let Some(status_tok) = tokens.next() {
        let status_code = decode_git_output(status_tok);
        if status_code.starts_with('R') || status_code.starts_with('C') {
            let Some(old_tok) = tokens.next() else {
                break;
            };
            let Some(new_tok) = tokens.next() else {
                break;
            };
            let old_path = decode_git_output(old_tok);
            let new_path = decode_git_output(new_tok);
            let is_untracked = untracked_paths.contains(&new_path);
            let is_submodule =
                submodule_paths.contains(&new_path) || submodule_paths.contains(&old_path);
            files.push(StashChangedFile {
                status_code,
                path: new_path,
                orig_path: Some(old_path),
                is_untracked,
                is_submodule,
            });
        } else {
            let Some(path_tok) = tokens.next() else {
                break;
            };
            let path = decode_git_output(path_tok);
            let is_untracked = untracked_paths.contains(&path);
            let is_submodule = submodule_paths.contains(&path);
            files.push(StashChangedFile {
                status_code,
                path,
                orig_path: None,
                is_untracked,
                is_submodule,
            });
        }
    }
    files
}


/// 選択された Stash 変更ファイルの比較リビジョンを解決し、ビューアまたは外部ツールを起動します。
fn launch_stash_file_diff(
    working_dir: &Path,
    stash_selector: &str,
    file: &StashChangedFile,
    tool_kind: DiffMergeToolKind,
    detected: &DetectedTools,
    lang: Lang,
) -> Option<String> {
    let (left_rev, right_rev, old_path, left_label, right_label) = if file.is_untracked {
        (
            EMPTY_TREE_HASH.to_string(),
            format!("{stash_selector}^3"),
            None,
            "(Empty)".to_string(),
            format!("{stash_selector}^3 (Untracked)"),
        )
    } else {
        (
            format!("{stash_selector}^"),
            stash_selector.to_string(),
            file.orig_path.clone(),
            format!("{stash_selector}^"),
            stash_selector.to_string(),
        )
    };

    if file.is_submodule {
        crate::views::submodule_diff::spawn_submodule_diff(
            &crate::views::submodule_diff::SubmoduleDiffRequest {
                working_dir: working_dir.to_path_buf(),
                path: file.path.clone(),
                left_rev,
                right_rev,
                left_label,
                right_label,
            },
        );
        return None;
    }

    let req = crate::views::diff_view::DiffRequest {
        working_dir: working_dir.to_path_buf(),
        path: file.path.clone(),
        old_path,
        left_rev,
        right_rev,
        left_label,
        right_label,
        remerge_diff: false,
    };

    match tool_kind {
        DiffMergeToolKind::BuiltIn => {
            crate::views::diff_view::spawn_builtin_diff(&req);
            None
        }
        DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
            crate::views::diff_view::launch_external_diff_with(&req, tool_kind, detected, lang)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_stash_date() {
        assert_eq!(
            format_stash_date("2026-11-22 15:30:45 +0900"),
            "2026/11/22 15:30:45"
        );
        assert_eq!(format_stash_date("invalid"), "invalid");
    }

    #[test]
    fn test_parse_stash_list_z() {
        let raw = b"stash@{0}\x1f1234567890abcdef\x1fOn main: custom msg\x1f2026-11-22 10:20:30 +0900\x00stash@{1}\x1fdeadbeef\x1fWIP on dev: \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\x1f2026-11-21 09:00:00 +0900\x00";
        let list = parse_stash_list_z(raw);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].selector, "stash@{0}");
        assert_eq!(list[0].hash, "1234567890abcdef");
        assert_eq!(list[0].message, "On main: custom msg");
        assert_eq!(list[0].date_formatted, "2026/11/22 10:20:30");
        assert_eq!(list[1].selector, "stash@{1}");
        assert_eq!(list[1].message, "WIP on dev: 日本語");
        assert_eq!(list[1].date_formatted, "2026/11/21 09:00:00");
    }

    #[test]
    fn test_parse_stash_show_z_rename_and_untracked() {
        let raw = b"R100\x00src/old.rs\x00src/new.rs\x00M\x00README.md\x00A\x00untracked.txt\x00";
        let mut untracked = HashSet::new();
        untracked.insert("untracked.txt".to_string());
        let submodules = HashSet::new();

        let files = parse_stash_show_z(raw, &untracked, &submodules);
        assert_eq!(files.len(), 3);

        assert_eq!(files[0].status_code, "R100");
        assert_eq!(files[0].path, "src/new.rs");
        assert_eq!(files[0].orig_path.as_deref(), Some("src/old.rs"));
        assert!(!files[0].is_untracked);
        assert!(!files[0].is_submodule);

        assert_eq!(files[1].status_code, "M");
        assert_eq!(files[1].path, "README.md");
        assert_eq!(files[1].orig_path, None);
        assert!(!files[1].is_untracked);
        assert!(!files[1].is_submodule);

        assert_eq!(files[2].status_code, "A");
        assert_eq!(files[2].path, "untracked.txt");
        assert!(files[2].is_untracked);
        assert!(!files[2].is_submodule);
    }

    #[test]
    fn test_parse_gitlink_paths_and_stash_submodule_flag() {
        let diff_raw = b":100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb M\x00README.md\x00:160000 160000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 M\x00libs/sub\x00";
        let submodules = parse_gitlink_paths_from_diff_tree_raw_z(diff_raw);
        assert_eq!(submodules.len(), 1);
        assert!(submodules.contains("libs/sub"));

        let show_raw = b"M\x00libs/sub\x00M\x00README.md\x00";
        let files = parse_stash_show_z(show_raw, &HashSet::new(), &submodules);
        assert_eq!(files.len(), 2);
        assert!(files[0].is_submodule);
        assert!(!files[1].is_submodule);
    }

    #[test]
    fn test_parse_gitlink_paths_from_diff_tree_raw_z() {
        let raw = b":100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb M\x00README.md\x00:160000 160000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 M\x00libs/sub\x00:160000 160000 3333333333333333333333333333333333333333 3333333333333333333333333333333333333333 R100\x00libs/old_sub\x00libs/new_sub\x00";
        let submodules = parse_gitlink_paths_from_diff_tree_raw_z(raw);
        assert_eq!(submodules.len(), 3);
        assert!(!submodules.contains("README.md"));
        assert!(submodules.contains("libs/sub"));
        assert!(submodules.contains("libs/old_sub"));
        assert!(submodules.contains("libs/new_sub"));
    }

    #[test]
    fn test_is_no_local_changes_output() {
        assert!(is_no_local_changes_output(
            b"No local changes to save\n",
            b""
        ));
        assert!(is_no_local_changes_output(
            b"",
            b"No local changes to save\n"
        ));
        assert!(!is_no_local_changes_output(
            b"Saved working directory and index state WIP on main: abcdef0 msg\n",
            b""
        ));
    }
}
