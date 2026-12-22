//! Changes（コミット＆変更ファイル管理）画面 UI モジュール（Iced 0.13 Elm アーキテクチャ）。
//!
//! ステージ/アンステージ/競合ファイル一覧、コミットメッセージ入力、
//! コンテキストメニュー（Diff, Log, Stage, Unstage, Revert, Delete等）を統合画面として描画します。

use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use iced::keyboard::Modifiers;
use iced::widget::{
    button, checkbox, column, container, mouse_area, operation, row, rule, scrollable, space,
    stack, text, text_editor, text_input, Column, Id, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Task};

use crate::fonts::{icons, ICON_FONT};
use crate::git_runner::{
    check_ref_name_conflict, format_git_command_error, new_git_command, resolve_git_dir,
    strip_unc_prefix, RefTargetKind,
};
use crate::i18n::{tr, tr_ref_conflict, Lang, TextKey};
use crate::logger;
use crate::settings::{detect_external_tools, AppSettings, DiffMergeToolKind};
use crate::views::changes_data::{
    is_file_binary, is_revision_binary, load_changes_snapshot, load_last_commit_message,
    ChangesSnapshot, FileChange, SpecialStatus,
};
use crate::views::{
    badge_container, filter_ascii_ref, icon_menu_button, load_last_cursor, store_last_cursor,
};

/// Git の空ツリーを表す固定 SHA-1 ハッシュ（初回コミット前の比較基準に使用）。
const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// 仮想スクロール用のデータ行高さ（px）。
const ROW_HEIGHT: f32 = 24.0;
/// 仮想スクロール用のセクション見出し行高さ（本体 `22px` + 下マージン `6px` 込み、px）。
const HEADER_ROW_HEIGHT: f32 = 28.0;
/// ファイルリスト上下の内側余白（px、スクロールクリップ境界を外枠と一致させるため内側に配置）。
const LIST_VERTICAL_PADDING: f32 = 6.0;

/// Changes 画面のデフォルトウィンドウ幅。
pub const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Changes 画面のデフォルトウィンドウ高さ。
pub const DEFAULT_WINDOW_HEIGHT: f32 = 650.0;
/// Changes 画面の最小ウィンドウ幅。
pub const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Changes 画面の最小ウィンドウ高さ。
pub const MIN_WINDOW_HEIGHT: f32 = 450.0;

/// 指定パスをエクスプローラーで開きます（`select_file` が `true` の場合は `/select,` でファイルを選択）。
fn open_in_explorer(path: &Path, select_file: bool) {
    #[cfg(target_os = "windows")]
    {
        let normalized = path.to_string_lossy().replace('/', "\\");
        let mut cmd = Command::new("explorer.exe");
        if select_file {
            cmd.arg(format!("/select,{normalized}"));
        } else {
            cmd.arg(normalized);
        }
        if let Err(e) = cmd.spawn() {
            logger::log_line(
                "ERROR",
                &format!("Failed to launch explorer.exe for {}: {e}", path.display()),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = if select_file {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        if let Err(e) = Command::new("xdg-open").arg(target).spawn() {
            logger::log_line(
                "ERROR",
                &format!("Failed to launch xdg-open for {}: {e}", target.display()),
            );
        }
    }
}

/// 削除確認ダイアログの削除種別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteKind {
    /// 未追跡ファイル/ディレクトリのみ（ディスクから直接削除）。
    Untracked,
    /// 追跡済みファイルのみ（`git rm -f` で強制削除）。
    TrackedForce,
    /// 追跡済みと未追跡が混在（それぞれ適切な方法で削除）。
    Mixed {
        tracked: Vec<String>,
        untracked: Vec<String>,
    },
}

/// 削除確認ダイアログ状態。
#[derive(Debug, Clone)]
pub struct DeleteConfirmState {
    pub paths: Vec<String>,
    pub kind: DeleteKind,
}

/// 画面内モーダル種別。
#[derive(Debug, Clone)]
pub enum ActiveModal {
    /// ファイル削除の確認ダイアログ。
    DeleteConfirm(DeleteConfirmState),
    /// 変更破棄（Revert）の確認ダイアログ。
    RevertConfirm {
        section: ContextSection,
        paths: Vec<String>,
    },
    /// Dirty Submodule を含む変更破棄（Revert）の確認ダイアログ。
    RevertSubmoduleConfirm {
        section: ContextSection,
        paths: Vec<String>,
        dirty_submodules: Vec<String>,
    },
    /// 特殊状態（Merge/Rebase 等）の中止確認ダイアログ。
    AbortConfirm(SpecialStatus),
    /// `index.lock` 削除の確認ダイアログ。
    RemoveIndexLockConfirm(PathBuf),
    /// Amend 時に既存メッセージを上書きするかの確認ダイアログ。
    AmendOverwriteConfirm(String),
    /// 過去のコミットメッセージ履歴選択モーダル。
    CommitHistory,
    /// Stash 作成モーダル。
    CreateStash(crate::views::stash::CreateStashState),
    /// Submodule コンフリクト解消後の同期案内モーダル。
    SubmoduleConflictResolved(Vec<String>),
    /// `Resolve Current` 実行時にコンフリクトマーカーが残存していた場合の確認モーダル。
    ResolveCurrentMarkersConfirm {
        paths: Vec<String>,
        marked_paths: Vec<String>,
    },
    /// エラーメッセージ表示モーダル。
    Error(String),
}

/// 仮想スクロール用のフラット行キャッシュ要素。
#[derive(Debug, Clone)]
enum CachedRow {
    Header {
        section: ContextSection,
        title: &'static str,
        count: usize,
        total_count: usize,
        collapsed: bool,
    },
    File {
        section: ContextSection,
        index: usize,
        is_even: bool,
    },
}

/// 右クリックコンテキストメニューの対象セクション。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextSection {
    Unmerged,
    Staged,
    Unstaged,
    Ignored,
}

/// Changes 画面のアクティブタブ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Unmerged,
    StagedUnstaged,
    Ignored,
}

/// 右クリックコンテキストメニュー状態。
#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub position: Point,
    pub section: ContextSection,
    pub paths: Vec<String>,
    pub can_diff: bool,
    pub can_merge: bool,
}

/// `ChangesApp` の Elm メッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// スナップショット読み込み要求。
    Refresh,
    /// スナップショット読み込み完了。
    SnapshotLoaded {
        request_id: u64,
        result: Result<ChangesSnapshot, String>,
    },
    /// Git コマンド列完了。
    GitOpFinished {
        result: Result<(), String>,
        launch_push_after: bool,
    },
    /// 外部サブプロセス（Diff/Log/Push等）起動完了。
    #[allow(dead_code)]
    ExternalSpawned,
    /// フィルタ文字列変更。
    FilterChanged(String),
    /// 表示タブ切り替え。
    SwitchTab(ActiveTab),
    /// スクロール位置変更。
    ListScrolled(scrollable::Viewport),
    /// セクション折りたたみトグル。
    ToggleSection(ContextSection),
    /// ファイル行クリック（単一 / Ctrl / Shift）。
    RowClicked {
        section: ContextSection,
        index: usize,
    },
    /// ファイル行ダブルクリック（Diff / Merge 起動）。
    RowDoubleClicked {
        section: ContextSection,
        path: String,
    },
    /// ファイル行右クリック（コンテキストメニュー表示）。
    RowRightClicked {
        section: ContextSection,
        index: usize,
    },
    /// 余白クリック（選択解除・メニュー閉じ）。
    ClearSelection,
    /// マウスカーソル移動追跡（コンテキストメニュー座標用）。
    CursorMoved(Point),
    /// キーボード修飾キー状態更新（Ctrl / Shift 判定用）。
    #[allow(dead_code)]
    ModifiersChanged(Modifiers),
    /// コミットタイトル入力変更。
    CommitTitleChanged(String),
    /// コミットメッセージ（ボディ）編集アクション。
    CommitBodyAction(text_editor::Action),
    /// Amend チェックボックス変更。
    ToggleAmend(bool),
    /// Amend 上書き確認モーダルで Yes（上書き）を選択。
    ConfirmAmendOverwrite,
    /// Amend 上書き確認モーダルで No（既存メッセージ維持）を選択。
    CancelAmendOverwrite,
    /// New Branch チェックボックス変更。
    ToggleNewBranch(bool),
    /// New Branch 名入力変更。
    NewBranchNameChanged(String),
    /// Commit 実行。
    Commit { push_after: bool },
    /// `index.lock` 解除確認モーダル表示要求。
    RequestRemoveIndexLock,
    /// `index.lock` 解除。
    RemoveIndexLock,
    /// 特殊状態 Abort 確認モーダル表示要求。
    RequestAbortSpecialState,
    /// 特殊状態 Abort 実行。
    AbortSpecialState,
    /// 特殊状態 Continue。
    ContinueSpecialState,
    /// Stash ボタン押下。
    OpenStashTodo,
    /// Stashes (N) ボタン押下。
    OpenStashManagerTodo,
    /// Log ボタン押下（現在のブランチの Logs 画面を起動）。
    OpenLog,
    /// Create Stash モーダル内メッセージ。
    CreateStash(crate::views::stash::CreateStashMsg),
    /// Message History モーダルを開く。
    OpenCommitHistory,
    /// Message History からメッセージを選択。
    SelectCommitHistory(String),
    /// コンテキストメニューを閉じる。
    CloseContextMenu,
    /// エラーモーダル内容をクリップボードにコピー。
    CopyError(String),
    /// モーダルを閉じる。
    CloseModal,
    /// コンテキストメニュー操作: Diff。
    MenuDiff {
        section: ContextSection,
        path: String,
    },
    /// コンテキストメニュー操作: Log。
    MenuLog(String),
    /// コンテキストメニュー操作: Open in Explorer。
    MenuOpenInExplorer(String),
    /// コンテキストメニュー操作: 相対パスをコピー。
    MenuCopyRelativePath(Vec<String>),
    /// コンテキストメニュー操作: 完全パスをコピー。
    MenuCopyFullPath(Vec<String>),
    /// コンテキストメニュー操作: Stage。
    MenuStage(Vec<String>),
    /// セクション見出し操作: Unstaged をすべて Stage。
    MenuStageAll,
    /// コンテキストメニュー操作: Force Stage (Ignored)。
    MenuForceStage(Vec<String>),
    /// コンテキストメニュー操作: Unstage。
    MenuUnstage(Vec<String>),
    /// セクション見出し操作: Staged をすべて Unstage。
    MenuUnstageAll,
    /// コンテキストメニュー操作: Revert。
    MenuRevert {
        section: ContextSection,
        paths: Vec<String>,
    },
    /// コンテキストメニュー操作: Delete 確認を開く。
    MenuDeleteConfirm {
        section: ContextSection,
        paths: Vec<String>,
    },
    /// Delete 確認モーダルで実行確定。
    ConfirmDelete,
    ConfirmRevert,
    ConfirmRevertSubmodule {
        discard_inside: bool,
    },
    /// コンテキストメニュー操作: Merge。
    MenuMerge(String),
    /// 外部マージツール起動完了（失敗時エラー通知用）。
    ExternalMergeFinished(Result<(), String>),
    /// コンテキストメニュー操作: Resolve Ours / Theirs / Current。
    MenuResolve {
        mode: ResolveMode,
        paths: Vec<String>,
    },
    /// コンフリクトマーカー残存確認モーダルから `Resolve Current` を強制実行。
    ConfirmResolveCurrent,
    /// Submodule コンフリクト解消後の同期案内モーダルから `submodule-update` を起動。
    RunSubmoduleUpdateForResolved(Vec<String>),
    /// ウィンドウリサイズ。
    WindowResized(iced::Size),
    /// ウィンドウがフォーカスを取り戻した時（別ウィンドウでの操作後の自動リフレッシュ）。
    WindowFocused,
    /// コミットメッセージ欄の上端スプリッターのドラッグ開始。
    EditorSplitterPressed,
    /// マウス左ボタン解放（ドラッグ終了）。
    MouseReleased,
    /// モーダル背面イベント吸収用の何もしないメッセージ。
    NoOp,
}

/// 競合解決モード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveMode {
    Ours,
    Theirs,
    Current,
}

/// Changes 画面アプリケーション状態。
pub struct ChangesApp {
    /// リポジトリの作業ディレクトリ。
    working_dir: PathBuf,
    /// ヘッダー表示用の作業ディレクトリ文字列（キャッシュ）。
    working_dir_display: String,
    /// 現在のウィンドウサイズ（スプリッター高さ上限の計算用）。
    window_size: iced::Size,
    /// 最新の Git 変更スナップショット。
    snapshot: ChangesSnapshot,
    /// スナップショット読み込み中フラグ。
    loading: bool,
    /// Git 操作コマンド実行中フラグ。
    busy: bool,
    /// 非同期スナップショット読み込みの世代 ID（古い結果の破棄用）。
    request_id: u64,

    // --- ファイル一覧・フィルタ・仮想スクロール関連 ---
    active_tab: ActiveTab,
    had_unmerged: bool,
    ignored_loaded: bool,
    ignored_fetched: bool,
    filter_text: String,
    filtered_unmerged_count: usize,
    filtered_staged_count: usize,
    filtered_unstaged_count: usize,
    filtered_ignored_count: usize,
    has_stageable_unstaged: bool,
    collapsed_staged: bool,
    collapsed_unstaged: bool,
    scroll_offset_y: f32,
    unmerged_scroll_offset: f32,
    changes_scroll_offset: f32,
    ignored_scroll_offset: f32,
    viewport_height: f32,
    list_scroll_id: Id,
    /// 仮想スクロール用にフラット化した表示行キャッシュ。
    cached_rows: Vec<CachedRow>,
    /// 仮想スクロール用の累積 Y 座標配列（長さ `cached_rows.len() + 1`）。
    row_offsets: Vec<f32>,
    /// 直近の `trigger_refresh()` 実行時刻（`WindowFocused` デバウンス用）。
    last_refresh_at: Option<std::time::Instant>,

    // --- 選択・マウス・キーボード状態 ---
    selected_section: Option<ContextSection>,
    selected_paths: HashSet<String>,
    last_selected_path: Option<(ContextSection, String)>,
    modifiers: Modifiers,
    /// ダブルクリック判定用の直前クリック情報（セクション, パス, 時刻）。
    last_click: Option<(ContextSection, String, std::time::Instant)>,

    // --- コミットメッセージ・スプリッター・オプション ---
    commit_title: String,
    commit_body: text_editor::Content,
    footer_height: f32,
    dragging_editor_splitter: bool,
    drag_start_y: f32,
    drag_start_height: f32,
    /// 特殊状態（Merge/Rebase等）のデフォルトメッセージ適用済みフラグ。
    preset_applied_for_special: bool,
    /// コミット成功後に履歴へ保存するための保留メッセージ。
    pending_commit_message: Option<String>,
    /// コンフリクト解消成功後に同期案内モーダルを表示するサブモジュールパス一覧。
    pending_resolved_submodules: Vec<String>,
    amend: bool,
    new_branch: bool,
    new_branch_name: String,

    // --- オーバーレイ・設定 ---
    context_menu: Option<ContextMenuState>,
    active_modal: Option<ActiveModal>,
    settings: AppSettings,
}

impl ChangesApp {
    /// 新規 `ChangesApp` を生成し、初回スナップショット読み込みタスクを返します。
    pub fn new(working_dir: PathBuf) -> (Self, Task<Message>) {
        let settings = AppSettings::load();
        let working_dir_display = working_dir.to_string_lossy().to_string();
        let mut app = Self {
            working_dir,
            working_dir_display,
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: true,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings,
        };
        let task = app.trigger_refresh();
        (app, task)
    }

    /// 現在の UI 言語設定を返します。
    fn lang(&self) -> Lang {
        self.settings.language
    }

    /// スナップショットの非同期再読み込みを開始します。
    fn trigger_refresh(&mut self) -> Task<Message> {
        self.loading = true;
        self.last_refresh_at = Some(std::time::Instant::now());
        self.request_id = self.request_id.wrapping_add(1);
        let req_id = self.request_id;
        let dir = self.working_dir.clone();
        let include_ignored = self.ignored_loaded;

        Task::perform(
            async move { load_changes_snapshot(&dir, include_ignored) },
            move |result| Message::SnapshotLoaded {
                request_id: req_id,
                result,
            },
        )
    }

    /// 指定された Git コマンド列を非同期で順次実行します。
    fn spawn_git_commands(
        &mut self,
        commands: Vec<Vec<String>>,
        launch_push_after: bool,
    ) -> Task<Message> {
        self.busy = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move { run_git_sequence(&dir, &commands) },
            move |result| Message::GitOpFinished {
                result,
                launch_push_after,
            },
        )
    }

    /// 指定セクション内で現在のフィルタ条件に一致するファイルパス一覧を返します。
    fn visible_paths_for_section(&self, section: ContextSection) -> Vec<String> {
        let list = match section {
            ContextSection::Unmerged => &self.snapshot.unmerged,
            ContextSection::Staged => &self.snapshot.staged,
            ContextSection::Unstaged => &self.snapshot.unstaged,
            ContextSection::Ignored => &self.snapshot.ignored,
        };
        list.iter()
            .filter(|f| matches_filter(f, &self.filter_text))
            .map(|f| f.path.clone())
            .collect()
    }

    /// 指定セクションとパスに一致する `FileChange` を検索します。
    fn find_file(&self, section: ContextSection, path: &str) -> Option<&FileChange> {
        let list = match section {
            ContextSection::Unmerged => &self.snapshot.unmerged,
            ContextSection::Staged => &self.snapshot.staged,
            ContextSection::Unstaged => &self.snapshot.unstaged,
            ContextSection::Ignored => &self.snapshot.ignored,
        };
        list.iter().find(|f| f.path == path)
    }

    /// コミットタイトル・ボディ双方が未入力（空白のみ含む）かどうかを返します。
    fn is_commit_message_empty(&self) -> bool {
        self.commit_title.trim().is_empty() && self.commit_body.text().trim().is_empty()
    }

    /// コミットメッセージ全文をタイトル・ボディに分割して入力欄へ反映します。
    fn set_commit_message_fields(&mut self, msg: &str) {
        self.clear_commit_message_fields();
        let (title, body) = split_commit_message(msg);
        self.commit_title = title;
        self.commit_body = if body.is_empty() {
            text_editor::Content::new()
        } else {
            text_editor::Content::with_text(&body)
        };
    }

    /// コミットタイトル・ボディをクリアします。
    fn clear_commit_message_fields(&mut self) {
        self.commit_title.clear();
        self.commit_body = text_editor::Content::new();
    }

    /// スナップショット更新後、現在のセクションに存在しない選択パスを除去します。
    fn prune_selection_to_snapshot(&mut self) {
        if let Some(sec) = self.selected_section {
            let list = match sec {
                ContextSection::Unmerged => &self.snapshot.unmerged,
                ContextSection::Staged => &self.snapshot.staged,
                ContextSection::Unstaged => &self.snapshot.unstaged,
                ContextSection::Ignored => &self.snapshot.ignored,
            };
            self.selected_paths
                .retain(|p| list.iter().any(|f| f.path == *p));
            if self.selected_paths.is_empty() {
                self.selected_section = None;
            }
        }
        if let Some((sec, path)) = &self.last_selected_path
            && self.find_file(*sec, path).is_none()
        {
            self.last_selected_path = None;
        }
    }

    /// Revert 対象パスを通常ファイルと Submodule に振り分けます。
    fn partition_revert_paths(
        &self,
        section: ContextSection,
        paths: &[String],
    ) -> (Vec<String>, Vec<String>) {
        let mut normal = Vec::new();
        let mut submods = Vec::new();
        for p in paths {
            let Some(fc) = self.find_file(section, p) else {
                continue;
            };
            if !is_unstaged_revertable(fc) {
                continue;
            }
            if fc.is_submodule {
                submods.push(p.clone());
            } else {
                normal.push(p.clone());
            }
        }
        (normal, submods)
    }
}


impl ChangesApp {
    /// Elm `update` 関数。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => {
                self.context_menu = None;
                return self.trigger_refresh();
            }
            Message::SnapshotLoaded { request_id, result } => {
                // 古い世代のリクエスト結果は無視して最新状態のみ反映
                if request_id != self.request_id {
                    return Task::none();
                }
                self.loading = false;
                match result {
                    Ok(snap) => {
                        // 特殊状態（Merge/Rebase 等）の初回読み込み時のみ、デフォルトコミットメッセージを自動入力
                        if snap.special_status.is_some() || snap.default_commit_message.is_some() {
                            if !self.preset_applied_for_special && self.is_commit_message_empty() {
                                if let Some(msg) = &snap.default_commit_message {
                                    self.set_commit_message_fields(msg);
                                }
                                self.preset_applied_for_special = true;
                            }
                        } else {
                            self.preset_applied_for_special = false;
                        }
                        if snap.special_status.is_some() {
                            self.amend = false;
                        }
                        let has_unmerged = !snap.unmerged.is_empty();
                        if has_unmerged && !self.had_unmerged {
                            self.active_tab = ActiveTab::Unmerged;
                        } else if !has_unmerged && self.active_tab == ActiveTab::Unmerged {
                            self.active_tab = ActiveTab::StagedUnstaged;
                        }
                        self.had_unmerged = has_unmerged;
                        if self.ignored_loaded {
                            self.ignored_fetched = true;
                        }
                        self.snapshot = snap;
                        self.prune_selection_to_snapshot();
                        self.rebuild_cached_rows();
                    }
                    Err(e) => self.active_modal = Some(ActiveModal::Error(e)),
                }
            }
            Message::GitOpFinished {
                result,
                launch_push_after,
            } => {
                self.busy = false;
                match result {
                    Ok(()) => {
                        if let Some(msg) = self.pending_commit_message.take() {
                            self.settings.record_commit_message(&msg);
                            let _ = self.settings.save();
                            self.clear_commit_message_fields();
                            self.amend = false;
                            self.new_branch = false;
                            self.new_branch_name.clear();
                            self.preset_applied_for_special = false;
                        }
                        if launch_push_after {
                            let wd = self.working_dir.to_string_lossy().to_string();
                            self.spawn_sub_exe(&["push", &wd, "--exec"]);
                        } else {
                            let resolved_submods =
                                std::mem::take(&mut self.pending_resolved_submodules);
                            if !resolved_submods.is_empty() {
                                self.active_modal = Some(
                                    ActiveModal::SubmoduleConflictResolved(resolved_submods),
                                );
                            }
                        }
                        return self.trigger_refresh();
                    }
                    Err(e) => {
                        self.pending_commit_message = None;
                        self.pending_resolved_submodules.clear();
                        self.active_modal = Some(ActiveModal::Error(e));
                        return self.trigger_refresh();
                    }
                }
            }
            Message::ExternalSpawned => {}
            Message::FilterChanged(v) => {
                self.filter_text = v;
                self.scroll_offset_y = 0.0;
                self.selected_section = None;
                self.selected_paths.clear();
                self.last_selected_path = None;
                self.context_menu = None;
                self.rebuild_cached_rows();
                return operation::scroll_to(
                    self.list_scroll_id.clone(),
                    operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::SwitchTab(tab) => {
                match self.active_tab {
                    ActiveTab::Unmerged => self.unmerged_scroll_offset = self.scroll_offset_y,
                    ActiveTab::StagedUnstaged => self.changes_scroll_offset = self.scroll_offset_y,
                    ActiveTab::Ignored => self.ignored_scroll_offset = self.scroll_offset_y,
                }
                self.active_tab = tab;
                let restored_scroll = match tab {
                    ActiveTab::Unmerged => self.unmerged_scroll_offset,
                    ActiveTab::StagedUnstaged => self.changes_scroll_offset,
                    ActiveTab::Ignored => self.ignored_scroll_offset,
                };
                self.scroll_offset_y = restored_scroll;
                self.selected_section = None;
                self.selected_paths.clear();
                self.last_selected_path = None;
                self.context_menu = None;
                let scroll_task = operation::scroll_to(
                    self.list_scroll_id.clone(),
                    operation::AbsoluteOffset {
                        x: 0.0,
                        y: restored_scroll,
                    },
                );
                if tab == ActiveTab::Ignored && !self.ignored_loaded {
                    self.ignored_loaded = true;
                    self.rebuild_cached_rows();
                    return Task::batch([self.trigger_refresh(), scroll_task]);
                }
                self.rebuild_cached_rows();
                return scroll_task;
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.viewport_height
                };
                if (self.scroll_offset_y - new_offset).abs() < 1.0
                    && (self.viewport_height - effective_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.scroll_offset_y = new_offset;
                self.viewport_height = effective_height;
            }
            Message::ToggleSection(sec) => {
                match sec {
                    ContextSection::Staged => self.collapsed_staged = !self.collapsed_staged,
                    ContextSection::Unstaged => self.collapsed_unstaged = !self.collapsed_unstaged,
                    ContextSection::Unmerged | ContextSection::Ignored => {}
                }
                self.rebuild_cached_rows();
            }
            Message::RowClicked { section, index } => {
                let Some(fc) = (match section {
                    ContextSection::Unmerged => self.snapshot.unmerged.get(index),
                    ContextSection::Staged => self.snapshot.staged.get(index),
                    ContextSection::Unstaged => self.snapshot.unstaged.get(index),
                    ContextSection::Ignored => self.snapshot.ignored.get(index),
                }) else {
                    return Task::none();
                };
                let path = fc.path.clone();
                self.context_menu = None;
                // 350ms 以内の同一行クリックかつ修飾キーなしならダブルクリックとして扱う
                let now = std::time::Instant::now();
                let is_double = self.last_click.as_ref().is_some_and(|(s, p, t)| {
                    *s == section && p == &path && now.duration_since(*t).as_millis() < 350
                });

                if is_double && !self.modifiers.control() && !self.modifiers.shift() {
                    self.last_click = None;
                    return self.update(Message::RowDoubleClicked { section, path });
                }
                self.last_click = Some((section, path.clone(), now));

                let ordered = self.visible_paths_for_section(section);
                if self.selected_section != Some(section) {
                    self.selected_paths.clear();
                    self.selected_section = Some(section);
                }
                if self.modifiers.shift() {
                    if let Some((anchor_sec, anchor_path)) = &self.last_selected_path {
                        if *anchor_sec == section {
                            if let (Some(a), Some(b)) = (
                                ordered.iter().position(|p| p == anchor_path),
                                ordered.iter().position(|p| p == &path),
                            ) {
                                if !self.modifiers.control() {
                                    self.selected_paths.clear();
                                }
                                let (s, e) = if a <= b { (a, b) } else { (b, a) };
                                for p in &ordered[s..=e] {
                                    self.selected_paths.insert(p.clone());
                                }
                            } else {
                                if !self.modifiers.control() {
                                    self.selected_paths.clear();
                                }
                                self.selected_paths.insert(path.clone());
                            }
                        } else {
                            self.selected_paths.clear();
                            self.selected_paths.insert(path.clone());
                        }
                    } else {
                        self.selected_paths.clear();
                        self.selected_paths.insert(path.clone());
                    }
                } else if self.modifiers.control() {
                    if !self.selected_paths.remove(&path) {
                        self.selected_paths.insert(path.clone());
                    }
                    if self.selected_paths.is_empty() {
                        self.selected_section = None;
                    }
                } else {
                    self.selected_paths.clear();
                    self.selected_paths.insert(path.clone());
                }
                self.last_selected_path = Some((section, path));
            }
            Message::RowDoubleClicked { section, path } => {
                match section {
                    ContextSection::Unmerged => {
                        if let Some(fc) = self.find_file(section, &path)
                            && !is_non_text_merge_conflict(fc) {
                                return self.update(Message::MenuMerge(path));
                            }
                    }
                    ContextSection::Staged | ContextSection::Unstaged => {
                        if let Some(fc) = self.find_file(section, &path) {
                            let is_dir = section == ContextSection::Unstaged
                                && !fc.is_submodule
                                && (fc.path.ends_with('/')
                                    || self.working_dir.join(&fc.path).is_dir());
                            if !is_dir {
                                return self.update(Message::MenuDiff { section, path });
                            }
                        }
                    }
                    ContextSection::Ignored => {}
                }
            }
            Message::RowRightClicked { section, index } => {
                let Some(fc) = (match section {
                    ContextSection::Unmerged => self.snapshot.unmerged.get(index),
                    ContextSection::Staged => self.snapshot.staged.get(index),
                    ContextSection::Unstaged => self.snapshot.unstaged.get(index),
                    ContextSection::Ignored => self.snapshot.ignored.get(index),
                }) else {
                    return Task::none();
                };
                let path = fc.path.clone();
                if self.selected_section != Some(section) || !self.selected_paths.contains(&path) {
                    self.selected_section = Some(section);
                    self.selected_paths.clear();
                    self.selected_paths.insert(path.clone());
                    self.last_selected_path = Some((section, path.clone()));
                }
                let visible = self.visible_paths_for_section(section);
                let mut paths: Vec<String> = visible
                    .into_iter()
                    .filter(|p| self.selected_paths.contains(p.as_str()))
                    .collect();
                if paths.is_empty() {
                    paths.push(path);
                }
                let single_path = if paths.len() == 1 {
                    Some(paths[0].as_str())
                } else {
                    None
                };
                let can_diff = single_path
                    .filter(|_| {
                        section != ContextSection::Unmerged && section != ContextSection::Ignored
                    })
                    .and_then(|p| self.find_file(section, p))
                    .is_some_and(|fc| {
                        let is_dir = section == ContextSection::Unstaged
                            && !fc.is_submodule
                            && (fc.path.ends_with('/') || self.working_dir.join(&fc.path).is_dir());
                        let is_bin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn
                            && !fc.is_submodule
                            && is_section_file_binary(
                                &self.working_dir,
                                fc,
                                section == ContextSection::Staged,
                                self.snapshot.branch.is_unborn,
                            );
                        !is_dir && !is_bin
                    });
                let can_merge = single_path
                    .filter(|_| section == ContextSection::Unmerged)
                    .and_then(|p| self.find_file(section, p))
                    .is_some_and(|fc| {
                        let full_path = self.working_dir.join(&fc.path);
                        let exists_file = fs::symlink_metadata(&full_path).is_ok_and(|m| !m.is_dir());
                        let is_bin = self.settings.tool_kind == DiffMergeToolKind::BuiltIn
                            && is_file_binary(&full_path);
                        !is_non_text_merge_conflict(fc) && exists_file && !is_bin
                    });
                self.context_menu = Some(ContextMenuState {
                    position: load_last_cursor().unwrap_or(Point::ORIGIN),
                    section,
                    paths,
                    can_diff,
                    can_merge,
                });
            }
            Message::ClearSelection => {
                self.selected_section = None;
                self.selected_paths.clear();
                self.last_selected_path = None;
                self.context_menu = None;
            }
            Message::CursorMoved(pos) => {
                if !self.dragging_editor_splitter {
                    return Task::none();
                }
                let delta = self.drag_start_y - pos.y;
                let max_h = (self.window_size.height - 180.0).max(200.0);
                self.footer_height = (self.drag_start_height + delta).clamp(128.0, max_h);
            }
            Message::EditorSplitterPressed => {
                self.dragging_editor_splitter = true;
                self.drag_start_y = load_last_cursor().map_or(0.0, |p| p.y);
                self.drag_start_height = self.footer_height;
            }
            Message::MouseReleased => {
                self.dragging_editor_splitter = false;
            }
            Message::ModifiersChanged(m) => self.modifiers = m,
            Message::CommitTitleChanged(title) => {
                self.commit_title = title.replace("\r\n", " ").replace(['\r', '\n'], " ");
            }
            Message::CommitBodyAction(action) => {
                self.commit_body.perform(action);
            }
            Message::ToggleAmend(v) => {
                if self.snapshot.special_status.is_some() {
                    return Task::none();
                }
                self.amend = v;
                if v && let Some(msg) = load_last_commit_message(&self.working_dir) {
                    if self.is_commit_message_empty() {
                        self.set_commit_message_fields(&msg);
                    } else {
                        self.active_modal = Some(ActiveModal::AmendOverwriteConfirm(msg));
                    }
                }
            }
            Message::ConfirmAmendOverwrite => {
                if let Some(ActiveModal::AmendOverwriteConfirm(msg)) = self.active_modal.take() {
                    self.set_commit_message_fields(&msg);
                }
            }
            Message::CancelAmendOverwrite => {
                self.active_modal = None;
            }
            Message::ToggleNewBranch(v) => self.new_branch = v,
            Message::NewBranchNameChanged(v) => self.new_branch_name = filter_ascii_ref(&v),
            Message::Commit { push_after } => {
                if self.snapshot.special_status == Some(SpecialStatus::Rebasing) {
                    return Task::none();
                }
                let amend = self.amend && self.snapshot.special_status.is_none();
                // 入力・競合・ステージ状態の事前バリデーション
                if self.commit_title.trim().is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::CommitMessageEmptyError).to_string(),
                    ));
                    return Task::none();
                }
                let msg = join_commit_message(&self.commit_title, &self.commit_body.text());
                if !self.snapshot.unmerged.is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::UnresolvedConflictsCommitError).to_string(),
                    ));
                    return Task::none();
                }
                let is_merging = self.snapshot.special_status == Some(SpecialStatus::Merging);
                if self.snapshot.staged.is_empty() && !amend && !is_merging {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::NoStagedFilesCommitError).to_string(),
                    ));
                    return Task::none();
                }
                let mut cmds: Vec<Vec<String>> = Vec::new();
                if self.new_branch && !amend && self.snapshot.special_status.is_none() {
                    let b = self.new_branch_name.trim().to_string();
                    if b.is_empty() {
                        self.active_modal = Some(ActiveModal::Error(
                            tr(self.lang(), TextKey::BranchNameEmptyError).to_string(),
                        ));
                        return Task::none();
                    }
                    if crate::git_runner::validate_git_ref_name(&b).is_err() {
                        self.active_modal = Some(ActiveModal::Error(
                            tr(self.lang(), TextKey::InvalidRefName).to_string(),
                        ));
                        return Task::none();
                    }
                    if let Err(conflict) =
                        check_ref_name_conflict(&self.working_dir, &b, RefTargetKind::Branch, None)
                    {
                        self.active_modal = Some(ActiveModal::Error(tr_ref_conflict(
                            self.lang(),
                            &conflict,
                        )));
                        return Task::none();
                    }
                    cmds.push(vec!["switch".into(), "-c".into(), b]);
                }
                let mut commit_cmd = vec!["commit".into(), "-m".into(), msg.clone()];
                if amend {
                    commit_cmd.push("--amend".into());
                }
                cmds.push(commit_cmd);

                self.pending_commit_message = Some(msg);
                return self.spawn_git_commands(cmds, push_after);
            }
            Message::RequestRemoveIndexLock => {
                if self.busy {
                    return Task::none();
                }
                let lock_path = self
                    .snapshot
                    .index_lock_path
                    .clone()
                    .or_else(|| resolve_git_dir(&self.working_dir).map(|d| d.join("index.lock")));
                if let Some(lock_path) = lock_path.filter(|p| p.exists()) {
                    self.active_modal = Some(ActiveModal::RemoveIndexLockConfirm(lock_path));
                }
            }
            Message::RemoveIndexLock => {
                self.active_modal = None;
                if let Some(git_dir) = resolve_git_dir(&self.working_dir) {
                    let lock = git_dir.join("index.lock");
                    if lock.exists()
                        && let Err(e) = fs::remove_file(&lock) {
                            self.active_modal = Some(ActiveModal::Error(
                                crate::i18n::tr_failed_remove_index_lock(
                                    self.lang(),
                                    &e.to_string(),
                                ),
                            ));
                            return Task::none();
                        }
                }
                return self.trigger_refresh();
            }
            Message::RequestAbortSpecialState => {
                if self.busy {
                    return Task::none();
                }
                if let Some(st) = self.snapshot.special_status {
                    self.active_modal = Some(ActiveModal::AbortConfirm(st));
                }
            }
            Message::AbortSpecialState => {
                self.active_modal = None;
                let Some(st) = self.snapshot.special_status else {
                    return Task::none();
                };
                let cmd = st.abort_args().iter().map(|s| s.to_string()).collect();
                return self.spawn_git_commands(vec![cmd], false);
            }
            Message::ContinueSpecialState => {
                let Some(st) = self.snapshot.special_status else {
                    return Task::none();
                };
                if !self.snapshot.unmerged.is_empty() {
                    return Task::none();
                }
                if st != SpecialStatus::Rebasing && self.commit_title.trim().is_empty() {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::CommitMessageEmptyError).to_string(),
                    ));
                    return Task::none();
                }
                let msg = join_commit_message(&self.commit_title, &self.commit_body.text());
                if !msg.is_empty() {
                    self.pending_commit_message = Some(msg.clone());
                }
                match st {
                    SpecialStatus::Rebasing => {
                        self.busy = true;
                        let dir = self.working_dir.clone();
                        return Task::perform(
                            async move { continue_rebase_with_message(&dir, &msg) },
                            |result| Message::GitOpFinished {
                                result,
                                launch_push_after: false,
                            },
                        );
                    }
                    SpecialStatus::Merging
                    | SpecialStatus::CherryPicking
                    | SpecialStatus::Reverting => {
                        let mut args = vec!["commit".to_string()];
                        if !msg.is_empty() {
                            args.push("-m".to_string());
                            args.push(msg);
                        }
                        return self.spawn_git_commands(vec![args], false);
                    }
                }
            }
            Message::OpenStashTodo => {
                self.active_modal = Some(ActiveModal::CreateStash(
                    crate::views::stash::CreateStashState::new(self.working_dir.clone()),
                ));
            }
            Message::OpenStashManagerTodo => {
                if let Ok(exe) = std::env::current_exe() {
                    let dir = self.working_dir.clone();
                    return Task::perform(
                        async move {
                            let mut cmd = Command::new(exe);
                            cmd.current_dir(&dir)
                                .arg("stash-manager")
                                .arg(&dir);
                            #[cfg(target_os = "windows")]
                            {
                                use std::os::windows::process::CommandExt;
                                cmd.creation_flags(0x08000000);
                            }
                            if let Ok(mut child) = cmd.spawn() {
                                let _ = child.wait();
                            }
                        },
                        |_| Message::Refresh,
                    );
                }
            }
            Message::CreateStash(msg) => {
                if let Some(ActiveModal::CreateStash(state)) = &mut self.active_modal {
                    let (task, outcome) = state.update(msg);
                    match outcome {
                        crate::views::stash::CreateStashOutcome::Open => {
                            return task.map(Message::CreateStash);
                        }
                        crate::views::stash::CreateStashOutcome::Closed => {
                            self.active_modal = None;
                        }
                        crate::views::stash::CreateStashOutcome::Created => {
                            self.active_modal = None;
                            return self.update(Message::Refresh);
                        }
                        crate::views::stash::CreateStashOutcome::NoChanges => {
                            self.active_modal = Some(ActiveModal::Error(
                                crate::i18n::tr(
                                    self.lang(),
                                    crate::i18n::TextKey::StashNoChangesToSave,
                                )
                                .to_string(),
                            ));
                        }
                        crate::views::stash::CreateStashOutcome::Failed(e) => {
                            self.active_modal = Some(ActiveModal::Error(e));
                        }
                    }
                }
            }
            Message::OpenCommitHistory => self.active_modal = Some(ActiveModal::CommitHistory),
            Message::SelectCommitHistory(msg) => {
                self.set_commit_message_fields(&msg);
                self.active_modal = None;
            }
            Message::CloseContextMenu => self.context_menu = None,
            Message::CopyError(err) => return iced::clipboard::write(err),
            Message::CloseModal => self.active_modal = None,
            Message::MenuDiff { section, path } => {
                self.context_menu = None;
                if let Some(fc) = self.find_file(section, &path).cloned() {
                    self.launch_diff(&fc, section == ContextSection::Staged);
                }
            }
            Message::MenuLog(path) => {
                self.context_menu = None;
                let wd = self.working_dir.to_string_lossy().to_string();
                let full = self.working_dir.join(&path);
                let full_str = full.to_string_lossy().to_string();
                self.spawn_sub_exe(&["logs", &wd, &full_str]);
            }
            Message::OpenLog => {
                self.context_menu = None;
                let wd = self.working_dir.to_string_lossy().to_string();
                self.spawn_sub_exe(&["logs", &wd]);
            }
            Message::MenuOpenInExplorer(path) => {
                self.context_menu = None;
                let trimmed = path.trim_end_matches(&['/', '\\'][..]);
                let full_path = self.working_dir.join(trimmed);
                if full_path.exists() {
                    open_in_explorer(&full_path, full_path.is_file());
                } else if let Some(parent) = full_path.parent().filter(|p| p.exists()) {
                    open_in_explorer(parent, false);
                } else {
                    self.active_modal = Some(ActiveModal::Error(
                        crate::i18n::tr_path_not_found(self.lang(), trimmed),
                    ));
                }
            }
            Message::MenuCopyRelativePath(paths) => {
                self.context_menu = None;
                let text = format_relative_paths_for_clipboard(&paths);
                return iced::clipboard::write(text);
            }
            Message::MenuCopyFullPath(paths) => {
                self.context_menu = None;
                let text = format_full_paths_for_clipboard(&self.working_dir, &paths);
                return iced::clipboard::write(text);
            }
            Message::MenuStage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let stageable: Vec<String> = paths
                    .into_iter()
                    .filter(|p| {
                        self.find_file(ContextSection::Unstaged, p)
                            .is_none_or(|fc| !is_dirty_only_submodule(fc))
                    })
                    .collect();
                if stageable.is_empty() {
                    return Task::none();
                }
                let cmds = build_chunked_git_commands(&["add", "--"], &stageable);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuStageAll => {
                let paths: Vec<String> = self
                    .snapshot
                    .unstaged
                    .iter()
                    .filter(|f| !is_dirty_only_submodule(f))
                    .map(|f| f.path.clone())
                    .collect();
                if paths.is_empty() {
                    return Task::none();
                }
                return self.update(Message::MenuStage(paths));
            }
            Message::MenuForceStage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let cmds = build_chunked_git_commands(&["add", "-f", "--"], &paths);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuUnstage(paths) => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let expanded = expand_unstage_paths(&paths, |p| {
                    self.find_file(ContextSection::Staged, p)
                });
                let cmds = build_unstage_cmds(self.snapshot.branch.is_unborn, &expanded);
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuUnstageAll => {
                let paths: Vec<String> = self
                    .snapshot
                    .staged
                    .iter()
                    .map(|f| f.path.clone())
                    .collect();
                if paths.is_empty() {
                    return Task::none();
                }
                return self.update(Message::MenuUnstage(paths));
            }
            Message::MenuRevert { section, paths } => {
                self.context_menu = None;
                if self.busy || section != ContextSection::Unstaged {
                    return Task::none();
                }
                let revertable_paths: Vec<String> = paths
                    .into_iter()
                    .filter(|p| {
                        self.find_file(section, p).is_some_and(is_unstaged_revertable)
                    })
                    .collect();
                if revertable_paths.is_empty() {
                    return Task::none();
                }
                let dirty_submodules: Vec<String> = revertable_paths
                    .iter()
                    .filter(|p| {
                        self.find_file(section, p).is_some_and(|f| {
                            f.is_submodule
                                && f.submodule_summary.as_ref().is_some_and(|s| {
                                    s.has_modified_content || s.has_untracked_content
                                })
                        })
                    })
                    .cloned()
                    .collect();
                if !dirty_submodules.is_empty() {
                    self.active_modal = Some(ActiveModal::RevertSubmoduleConfirm {
                        section,
                        paths: revertable_paths,
                        dirty_submodules,
                    });
                } else {
                    self.active_modal = Some(ActiveModal::RevertConfirm {
                        section,
                        paths: revertable_paths,
                    });
                }
            }
            Message::ConfirmRevert => {
                if self.busy {
                    return Task::none();
                }
                let (section, paths) = match self.active_modal.take() {
                    Some(ActiveModal::RevertConfirm { section, paths }) => (section, paths),
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let (normal_paths, submod_paths) =
                    self.partition_revert_paths(section, &paths);
                let mut cmds = Vec::new();
                if !normal_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(&["checkout", "--"], &normal_paths));
                }
                if !submod_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["submodule", "update", "--force", "--"],
                        &submod_paths,
                    ));
                }
                if cmds.is_empty() {
                    return Task::none();
                }
                return self.spawn_git_commands(cmds, false);
            }
            Message::ConfirmRevertSubmodule { discard_inside } => {
                if self.busy {
                    return Task::none();
                }
                let (section, paths, dirty_submodules) = match self.active_modal.take() {
                    Some(ActiveModal::RevertSubmoduleConfirm {
                        section,
                        paths,
                        dirty_submodules,
                    }) => (section, paths, dirty_submodules),
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let (normal_paths, submod_paths) =
                    self.partition_revert_paths(section, &paths);
                let mut cmds = Vec::new();
                if !normal_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(&["checkout", "--"], &normal_paths));
                }
                if discard_inside {
                    for submod in dirty_submodules {
                        cmds.push(vec![
                            "-C".into(),
                            submod.clone(),
                            "reset".into(),
                            "--hard".into(),
                            "HEAD".into(),
                        ]);
                        cmds.push(vec!["-C".into(), submod, "clean".into(), "-fd".into()]);
                    }
                }
                if !submod_paths.is_empty() {
                    cmds.extend(build_chunked_git_commands(
                        &["submodule", "update", "--force", "--"],
                        &submod_paths,
                    ));
                }
                if cmds.is_empty() {
                    return Task::none();
                }
                return self.spawn_git_commands(cmds, false);
            }
            Message::MenuDeleteConfirm { section, paths } => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                let paths: Vec<String> =
                    if matches!(section, ContextSection::Staged | ContextSection::Unstaged) {
                        paths
                            .into_iter()
                            .filter(|p| {
                                !self
                                    .find_file(section, p)
                                    .is_some_and(|f| f.status_code.trim() == "D")
                            })
                            .collect()
                    } else {
                        paths
                    };
                if paths.is_empty() {
                    return Task::none();
                }
                // 選択パスを追跡済み・未追跡に分類して削除確認種別を決定
                let mut tracked = Vec::new();
                let mut untracked = Vec::new();
                for p in &paths {
                    let is_untracked = section == ContextSection::Ignored
                        || self
                            .find_file(section, p)
                            .is_some_and(|f| f.status_code == "??");
                    if is_untracked {
                        untracked.push(p.clone());
                    } else {
                        tracked.push(p.clone());
                    }
                }
                let kind = if tracked.is_empty() {
                    DeleteKind::Untracked
                } else if untracked.is_empty() {
                    DeleteKind::TrackedForce
                } else {
                    DeleteKind::Mixed { tracked, untracked }
                };
                self.active_modal = Some(ActiveModal::DeleteConfirm(DeleteConfirmState {
                    paths,
                    kind,
                }));
            }
            Message::ConfirmDelete => {
                if self.busy {
                    return Task::none();
                }
                let state = match self.active_modal.take() {
                    Some(ActiveModal::DeleteConfirm(s)) => s,
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                let dir = self.working_dir.clone();
                self.busy = true;
                return Task::perform(
                    async move {
                        match state.kind {
                            DeleteKind::Untracked => delete_untracked_files(&dir, &state.paths),
                            DeleteKind::TrackedForce => {
                                let cmds = build_chunked_git_commands(
                                    &["rm", "-f", "--"],
                                    &state.paths,
                                );
                                run_git_sequence(&dir, &cmds)
                            }
                            DeleteKind::Mixed { tracked, untracked } => {
                                let cmds =
                                    build_chunked_git_commands(&["rm", "-f", "--"], &tracked);
                                run_git_sequence(&dir, &cmds)?;
                                delete_untracked_files(&dir, &untracked)
                            }
                        }
                    },
                    |result| Message::GitOpFinished {
                        result,
                        launch_push_after: false,
                    },
                );
            }
            Message::MenuMerge(path) => {
                self.context_menu = None;
                return self.launch_merge(&path);
            }
            Message::ExternalMergeFinished(result) => {
                if let Err(e) = result {
                    self.active_modal = Some(ActiveModal::Error(e));
                }
            }
            Message::MenuResolve { mode, paths } => {
                self.context_menu = None;
                if self.busy {
                    return Task::none();
                }
                if mode == ResolveMode::Current {
                    let marked_paths: Vec<String> = paths
                        .iter()
                        .filter(|p| {
                            let is_sub = self
                                .find_file(ContextSection::Unmerged, p)
                                .is_some_and(|f| f.is_submodule);
                            if is_sub {
                                return false;
                            }
                            let full_path = self.working_dir.join(p);
                            fs::symlink_metadata(&full_path).is_ok_and(|m| m.is_file())
                                && file_has_conflict_markers(&full_path)
                        })
                        .cloned()
                        .collect();
                    if !marked_paths.is_empty() {
                        self.active_modal = Some(ActiveModal::ResolveCurrentMarkersConfirm {
                            paths,
                            marked_paths,
                        });
                        return Task::none();
                    }
                }
                return self.execute_resolve(mode, &paths);
            }
            Message::ConfirmResolveCurrent => {
                if self.busy {
                    return Task::none();
                }
                let paths = match self.active_modal.take() {
                    Some(ActiveModal::ResolveCurrentMarkersConfirm { paths, .. }) => paths,
                    other => {
                        self.active_modal = other;
                        return Task::none();
                    }
                };
                return self.execute_resolve(ResolveMode::Current, &paths);
            }
            Message::RunSubmoduleUpdateForResolved(paths) => {
                self.active_modal = None;
                if paths.is_empty() {
                    return Task::none();
                }
                let wd = self.working_dir.to_string_lossy().into_owned();
                let mut args = vec!["submodule-update".to_string(), wd, "--exec".to_string()];
                for p in paths {
                    args.push("--path".to_string());
                    args.push(p);
                }
                let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
                self.spawn_sub_exe(&arg_refs);
            }
            Message::WindowResized(size) => {
                self.window_size = size;
                let max_h = (size.height - 180.0).max(128.0);
                self.footer_height = self.footer_height.clamp(128.0, max_h);
            }
            Message::WindowFocused => {
                if !self.loading
                    && !self.busy
                    && !self
                        .last_refresh_at
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800))
                {
                    return self.trigger_refresh();
                }
            }
            Message::NoOp => {}
        }
        Task::none()
    }
}


impl ChangesApp {
    /// キーボード修飾キー・マウス座標・ウィンドウイベントのサブスクリプション。
    ///
    /// 通常時の `CursorMoved` は最新座標を `LAST_CURSOR_PACKED` に保存するだけに留めて
    /// `update()` / `view()` 再構築を抑止し、スプリッタードラッグ中のみ `Message` として流します。
    pub fn subscription(&self) -> iced::Subscription<Message> {
        if self.dragging_editor_splitter {
            iced::event::listen_with(listen_events_dragging)
        } else {
            iced::event::listen_with(listen_events_idle)
        }
    }

    /// Elm `view` 関数（3層レイアウト + コンテキストメニュー + モーダル）。
    pub fn view(&self) -> Element<'_, Message> {
        // 画面の3層構造（ヘッダー / ファイル一覧 / フッター）を構築
        let header = self.view_header();
        let list = self.view_file_list();
        let mut main_col = column![header, list]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill);
        if self.active_tab != ActiveTab::Ignored {
            main_col = main_col.push(self.view_footer());
        }

        // ベース画面全体
        let base = container(main_col)
            .padding(12)
            .width(Length::Fill)
            .height(Length::Fill);

        // オーバーレイ層: コンテキストメニューとモーダルを必要に応じて重ねる
        let mut layers: Vec<Element<'_, Message>> = vec![base.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu));
        }
        if let Some(modal) = &self.active_modal {
            layers.push(self.view_modal(modal));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 画面上部のヘッダー領域（タイトル・ブランチ情報・特殊状態・フィルタ行）を描画します。
    fn view_header(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let resolved_theme = crate::theme::current_resolved_theme();

        // 1行目: アイコン・画面タイトル・リポジトリパス・ローディング表示
        let mut row1 = row![
            text(icons::GIT_BRANCH_STAGED_CHANGES.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Changes").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(self.working_dir_display.as_str())
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if self.loading || self.busy {
            row1 = row1.push(space::horizontal()).push(
                text(crate::i18n::tr(lang, crate::i18n::TextKey::LoadingLabel))
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
            );
        }

        // 2行目: 現在のブランチ名・Upstream・Ahead/Behind・Detached HEAD・Stash/Refresh ボタン
        let branch_label = if self.snapshot.branch.label.is_empty() {
            "HEAD"
        } else {
            self.snapshot.branch.label.as_str()
        };

        let mut row2 = row![
            text("Branch:").size(13),
            text(branch_label)
                .size(13)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::BranchCurrent)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if let Some(upstream) = &self.snapshot.branch.upstream_branch {
            let icon = container(
                text(icons::GLOBE.to_string())
                    .font(ICON_FONT)
                    .size(13)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::GitRenamed,
                    )),
            )
            .center_x(22.0)
            .center_y(20.0);
            row2 = row2.push(crate::views::info_tooltip(icon, format!("Upstream: {upstream}")));
        }

        if let Some(badge) = crate::views::ahead_behind_badge(
            self.snapshot.branch.ahead as usize,
            self.snapshot.branch.behind as usize,
        ) {
            row2 = row2.push(badge);
        }

        if self.snapshot.branch.is_detached {
            row2 = row2.push(badge_container(
                row![
                    text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                    text("DETACHED HEAD").size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
        }

        let can_stash = !self.busy
            && self.snapshot.special_status.is_none()
            && self.snapshot.unmerged.is_empty()
            && (!self.snapshot.staged.is_empty() || !self.snapshot.unstaged.is_empty());
        let mut stash_btn = button(text("Stash...").size(12)).padding([3, 8]);
        if can_stash {
            stash_btn = stash_btn.on_press(Message::OpenStashTodo);
        }

        row2 = row2
            .push(space::horizontal())
            .push(stash_btn)
            .push(
                button(
                    text(format!("Stashes ({})", self.snapshot.stashes.len())).size(12),
                )
                .padding([3, 8])
                .on_press(Message::OpenStashManagerTodo),
            )
            .push(
                button(
                    row![
                        text(icons::LOG.to_string()).font(ICON_FONT).size(13),
                        text("Log").size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                )
                .padding([3, 8])
                .on_press(Message::OpenLog),
            )
            .push(
                button(
                    text(icons::REFRESH.to_string()).font(ICON_FONT).size(13),
                )
                .padding([3, 8])
                .on_press(Message::Refresh),
            );

        let mut header_col = column![row1, row2].spacing(8);

        // 3行目（条件付き）: Merge/Rebase 等の特殊状態や index.lock 警告と操作ボタン
        if self.snapshot.special_status.is_some() || self.snapshot.index_lock_path.is_some() {
            let mut status_row = row![text("Status:").size(13)]
                .spacing(6)
                .align_y(Alignment::Center);

            if let Some(st) = self.snapshot.special_status {
                let label = match st {
                    SpecialStatus::Merging => "MERGING",
                    SpecialStatus::CherryPicking => "CHERRY-PICKING",
                    SpecialStatus::Reverting => "REVERTING",
                    SpecialStatus::Rebasing => "REBASING",
                };
                status_row = status_row
                    .push(badge_container(
                        row![
                            text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                            text(label).size(12),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                    ))
                    .push({
                        let mut abort_btn = button(text("Abort").size(12)).padding([2, 8]);
                        if !self.busy {
                            abort_btn = abort_btn.on_press(Message::RequestAbortSpecialState);
                        }
                        abort_btn
                    })
                    .push({
                        let mut continue_btn = button(text("Continue").size(12)).padding([2, 8]);
                        if self.snapshot.unmerged.is_empty() && !self.busy {
                            continue_btn = continue_btn.on_press(Message::ContinueSpecialState);
                        }
                        continue_btn
                    });
            }

            if self.snapshot.index_lock_path.is_some() {
                status_row = status_row
                    .push(badge_container(
                        row![
                            text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                            text("index.lock").size(12),
                        ]
                        .spacing(4)
                        .align_y(Alignment::Center),
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                    ))
                    .push({
                        let mut unlock_btn = button(
                            text(crate::i18n::tr(lang, crate::i18n::TextKey::UnlockButton)).size(12),
                        )
                        .padding([2, 6]);
                        if !self.busy {
                            unlock_btn = unlock_btn.on_press(Message::RequestRemoveIndexLock);
                        }
                        unlock_btn
                    });
            }

            header_col = header_col.push(status_row);
        }

        let row3 = self.view_header_filter_row();
        let tab_bar = self.view_tab_bar();
        header_col = header_col.push(row3).push(tab_bar);

        container(header_col)
            .width(Length::Fill)
            .into()
    }
}


impl ChangesApp {
    /// ヘッダーのファイルフィルタ入力欄を描画します。
    fn view_header_filter_row(&self) -> Element<'_, Message> {
        let lang = self.lang();
        row![
            // ファイルパス絞り込み用のテキスト入力欄
            text_input(tr(lang, TextKey::FilterFilesPlaceholder), &self.filter_text)
                .on_input(Message::FilterChanged)
                .width(Length::Fill)
                .size(13),
            // フィルタ入力のクリアボタン
            button(text("x").size(11))
                .padding([3, 6])
                .on_press(Message::FilterChanged(String::new())),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    }

    /// `Ignored` タブの表示ラベルを返します（未取得: `(-)`、初回取得中: `(...)`、取得後: `(N)`）。
    fn ignored_tab_label(&self) -> String {
        if self.ignored_fetched {
            format!("Ignored ({})", self.filtered_ignored_count)
        } else if self.ignored_loaded {
            "Ignored (...)".to_string()
        } else {
            "Ignored (-)".to_string()
        }
    }

    /// ヘッダー最下段のタブバー（`Unmerged` / `Staged/Unstaged` / `Ignored`）を描画します。
    fn view_tab_bar(&self) -> Element<'_, Message> {
        let mut tabs = row![].spacing(6).align_y(Alignment::Center);
        if !self.snapshot.unmerged.is_empty() {
            tabs = tabs.push(tab_button(
                icons::GIT_BRANCH_CONFLICTS,
                format!("Unmerged ({})", self.filtered_unmerged_count),
                self.active_tab == ActiveTab::Unmerged,
                Message::SwitchTab(ActiveTab::Unmerged),
            ));
        }
        tabs = tabs.push(tab_button(
            icons::GIT_BRANCH_STAGED_CHANGES,
            format!(
                "Staged/Unstaged ({})",
                self.filtered_staged_count + self.filtered_unstaged_count
            ),
            self.active_tab == ActiveTab::StagedUnstaged,
            Message::SwitchTab(ActiveTab::StagedUnstaged),
        ));
        tabs = tabs.push(tab_button(
            icons::DIFF_IGNORED,
            self.ignored_tab_label(),
            self.active_tab == ActiveTab::Ignored,
            Message::SwitchTab(ActiveTab::Ignored),
        ));
        tabs.into()
    }

    /// 仮想スクロール用のフラット行キャッシュ（`cached_rows`）を現在のタブ・スナップショット・フィルタ・折りたたみ状態から再構築します。
    fn rebuild_cached_rows(&mut self) {
        self.cached_rows.clear();
        let filter = self.filter_text.as_str();
        let count_matching = |files: &[FileChange]| -> usize {
            files.iter().filter(|f| matches_filter(f, filter)).count()
        };
        let push_flat = |out: &mut Vec<CachedRow>, section: ContextSection, files: &[FileChange]| {
            let mut count = 0usize;
            for (index, f) in files.iter().enumerate() {
                if matches_filter(f, filter) {
                    out.push(CachedRow::File {
                        section,
                        index,
                        is_even: count.is_multiple_of(2),
                    });
                    count += 1;
                }
            }
            count
        };
        let push_section = |out: &mut Vec<CachedRow>,
                            section: ContextSection,
                            title: &'static str,
                            files: &[FileChange],
                            collapsed: bool| {
            let header_idx = out.len();
            out.push(CachedRow::Header {
                section,
                title,
                count: 0,
                total_count: files.len(),
                collapsed,
            });
            let mut count = 0usize;
            let mut has_stageable = false;
            for (index, f) in files.iter().enumerate() {
                if section == ContextSection::Unstaged
                    && !has_stageable
                    && !is_dirty_only_submodule(f)
                {
                    has_stageable = true;
                }
                if matches_filter(f, filter) {
                    if !collapsed {
                        out.push(CachedRow::File {
                            section,
                            index,
                            is_even: count.is_multiple_of(2),
                        });
                    }
                    count += 1;
                }
            }
            if let CachedRow::Header { count: c, .. } = &mut out[header_idx] {
                *c = count;
            }
            (count, has_stageable)
        };

        match self.active_tab {
            ActiveTab::Unmerged => {
                self.filtered_unmerged_count =
                    push_flat(&mut self.cached_rows, ContextSection::Unmerged, &self.snapshot.unmerged);
                self.filtered_staged_count = count_matching(&self.snapshot.staged);
                self.filtered_unstaged_count = count_matching(&self.snapshot.unstaged);
                self.filtered_ignored_count = count_matching(&self.snapshot.ignored);
                self.has_stageable_unstaged = self
                    .snapshot
                    .unstaged
                    .iter()
                    .any(|f| !is_dirty_only_submodule(f));
            }
            ActiveTab::StagedUnstaged => {
                self.filtered_unmerged_count = count_matching(&self.snapshot.unmerged);
                self.filtered_ignored_count = count_matching(&self.snapshot.ignored);
                let (staged_count, _) = push_section(
                    &mut self.cached_rows,
                    ContextSection::Staged,
                    "Staged Changes",
                    &self.snapshot.staged,
                    self.collapsed_staged,
                );
                let (unstaged_count, has_stageable) = push_section(
                    &mut self.cached_rows,
                    ContextSection::Unstaged,
                    "Unstaged Changes",
                    &self.snapshot.unstaged,
                    self.collapsed_unstaged,
                );
                self.filtered_staged_count = staged_count;
                self.filtered_unstaged_count = unstaged_count;
                self.has_stageable_unstaged = has_stageable;
            }
            ActiveTab::Ignored => {
                self.filtered_unmerged_count = count_matching(&self.snapshot.unmerged);
                self.filtered_staged_count = count_matching(&self.snapshot.staged);
                self.filtered_unstaged_count = count_matching(&self.snapshot.unstaged);
                self.filtered_ignored_count =
                    push_flat(&mut self.cached_rows, ContextSection::Ignored, &self.snapshot.ignored);
                self.has_stageable_unstaged = self
                    .snapshot
                    .unstaged
                    .iter()
                    .any(|f| !is_dirty_only_submodule(f));
            }
        }
        self.row_offsets.clear();
        // Unmerged / Ignored タブはヘッダー行を含まず全行固定高さ（ROW_HEIGHT）なので、
        // 可変高さ用の累積オフセット配列（row_offsets）は StagedUnstaged タブのみ構築する。
        if self.active_tab == ActiveTab::StagedUnstaged {
            self.row_offsets.reserve(self.cached_rows.len() + 1);
            let mut y = 0.0_f32;
            self.row_offsets.push(y);
            for row in &self.cached_rows {
                y += match row {
                    CachedRow::Header { .. } => HEADER_ROW_HEIGHT,
                    CachedRow::File { .. } => ROW_HEIGHT,
                };
                self.row_offsets.push(y);
            }
        }
    }

    /// 仮想スクロール対応の変更ファイル一覧を描画します。
    fn view_file_list(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let is_filtering = !self.filter_text.trim().is_empty();
        let resolved_theme = crate::theme::current_resolved_theme();
        let colors = FileRowColors::from_theme(resolved_theme);

        // 表示行が1件もない場合はプレースホルダーを中央表示
        if self.cached_rows.is_empty() {
            let key = if self.loading {
                TextKey::LoadingLabel
            } else if is_filtering {
                TextKey::NoMatchingItems
            } else {
                TextKey::NoChanges
            };
            return container(
                text(tr(lang, key))
                    .size(13)
                    .color(colors.text_muted),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(crate::views::panel_container_style)
            .into();
        }

        // 仮想スクロール:
        // - Unmerged / Ignored タブは全行固定高さ（ROW_HEIGHT）のため O(1) 算出を使用
        // - StagedUnstaged タブはヘッダー行を含むため累積 Y 座標配列から O(log N) で算出
        let overscan = 2usize;
        let effective_scroll = (self.scroll_offset_y - LIST_VERTICAL_PADDING).max(0.0);
        let (start, end, top_spacer, bottom_spacer) = match self.active_tab {
            ActiveTab::Unmerged | ActiveTab::Ignored => {
                crate::views::compute_fixed_virtual_window(
                    self.cached_rows.len(),
                    ROW_HEIGHT,
                    effective_scroll,
                    self.viewport_height,
                    overscan,
                )
            }
            ActiveTab::StagedUnstaged => crate::views::compute_virtual_window_from_offsets(
                &self.row_offsets,
                effective_scroll,
                self.viewport_height,
                overscan,
            ),
        };
        let max_total_chars = ((self.window_size.width - 100.0).max(200.0) / 7.2) as usize;

        let mut content = Column::new().width(Length::Fill);
        // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾境界で
        // Column の子インデックスがズレてウィジェット状態キャッシュが無効化されるのを防ぐ。
        content = content.push(Space::new().height(top_spacer));

        for row_item in &self.cached_rows[start..end] {
            match row_item {
                // セクションヘッダー行（折りたたみトグル + 一括 Stage/Unstage ボタン + 下線 + 下マージン 6px）
                CachedRow::Header {
                    section,
                    title,
                    count,
                    total_count,
                    collapsed,
                } => {
                    let arrow = if *collapsed { "▶" } else { "▼" };
                    let count_str = if is_filtering {
                        format!("{count} / {total_count}")
                    } else {
                        format!("{count}")
                    };
                    let mut left_row = row![
                        text(arrow).size(11).color(colors.text_primary),
                        text(format!("{title} ({count_str})"))
                            .size(13)
                            .font(crate::fonts::ui_bold_font())
                            .color(colors.text_primary),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center);

                    if *section == ContextSection::Unmerged {
                        left_row = left_row.push(badge_container(
                            row![
                                text(icons::WARNING.to_string()).font(ICON_FONT).size(12),
                                text("Conflict").size(12),
                            ]
                            .spacing(4)
                            .align_y(Alignment::Center),
                            colors.badge_error_bg,
                        ));
                    }

                    let header_text_color = colors.text_primary;
                    let toggle_btn = button(left_row)
                        .width(Length::Fill)
                        .height(22.0)
                        .padding([0, 4])
                        .style(move |_theme, _status| button::Style {
                            background: Some(Background::Color(Color::TRANSPARENT)),
                            text_color: header_text_color,
                            ..Default::default()
                        })
                        .on_press(Message::ToggleSection(*section));

                    let mut header_row = row![toggle_btn]
                        .width(Length::Fill)
                        .align_y(Alignment::Center);

                    if *section == ContextSection::Staged {
                        let mut btn = button(
                            text(icons::MINUS.to_string()).font(ICON_FONT).size(13),
                        )
                        .padding([0, 6])
                        .style(section_action_button_style);
                        if !self.busy && !is_filtering && !self.snapshot.staged.is_empty() {
                            btn = btn.on_press(Message::MenuUnstageAll);
                        }
                        header_row = header_row.push(btn);
                    } else if *section == ContextSection::Unstaged {
                        let mut btn = button(
                            text(icons::PLUS.to_string()).font(ICON_FONT).size(13),
                        )
                        .padding([0, 6])
                        .style(section_action_button_style);
                        if !self.busy && !is_filtering && self.has_stageable_unstaged {
                            btn = btn.on_press(Message::MenuStageAll);
                        }
                        header_row = header_row.push(btn);
                    }

                    let header_block = column![
                        container(header_row)
                            .height(22.0)
                            .width(Length::Fill)
                            .align_y(Alignment::Center),
                        Space::new().height(6.0),
                    ]
                    .width(Length::Fill)
                    .height(HEADER_ROW_HEIGHT);

                    content = content.push(header_block);
                }
                // 個別ファイル行
                CachedRow::File {
                    section,
                    index,
                    is_even,
                } => {
                    let fc = match section {
                        ContextSection::Unmerged => &self.snapshot.unmerged[*index],
                        ContextSection::Staged => &self.snapshot.staged[*index],
                        ContextSection::Unstaged => &self.snapshot.unstaged[*index],
                        ContextSection::Ignored => &self.snapshot.ignored[*index],
                    };
                    content = content.push(self.view_file_row(
                        *section,
                        *index,
                        fc,
                        *is_even,
                        max_total_chars,
                        &colors,
                    ));
                }
            }
        }

        content = content.push(Space::new().height(bottom_spacer));

        let scroll = scrollable(
            mouse_area(
                container(content)
                    .padding(iced::Padding {
                        top: LIST_VERTICAL_PADDING,
                        right: 14.0,
                        bottom: LIST_VERTICAL_PADDING,
                        left: 0.0,
                    })
                    .width(Length::Fill),
            )
            .on_press(Message::ClearSelection),
        )
        .id(self.list_scroll_id.clone())
        .on_scroll(Message::ListScrolled)
        .width(Length::Fill)
        .height(Length::Fill);

        container(scroll)
            .padding([0, 4])
            .width(Length::Fill)
            .height(Length::Fill)
            .style(crate::views::panel_container_style)
            .into()
    }
}


/// タブバー用の切り替えボタンを構築します（アクティブ状態に応じて背景色・枠線を変更）。
fn tab_button<'a>(
    icon: char,
    label: String,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![
            text(icon.to_string()).font(ICON_FONT).size(13),
            text(label).size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding([5, 14])
    .style(move |theme, status| {
        let bg = if active {
            crate::theme::ColorKey::TabActiveBg.from_iced(theme)
        } else {
            match status {
                button::Status::Hovered => crate::theme::ColorKey::TabHoverBg.from_iced(theme),
                _ => crate::theme::ColorKey::TabInactiveBg.from_iced(theme),
            }
        };
        let border_color = if active {
            crate::theme::ColorKey::TabActiveBorder.from_iced(theme)
        } else {
            crate::theme::ColorKey::TabInactiveBorder.from_iced(theme)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                crate::theme::ColorKey::TextPrimary.from_iced(theme)
            } else {
                crate::theme::ColorKey::TextSecondary.from_iced(theme)
            },
            border: Border {
                radius: 4.0.into(),
                width: 1.0,
                color: border_color,
            },
            ..Default::default()
        }
    })
    .on_press(on_press)
    .into()
}

/// 長いファイルパスの中央を `...` で省略します。省略不要な場合は `Cow::Borrowed` を返し、
/// 不要な `String` 確保を避けます。
fn truncate_path_middle(path: &str, max_chars: usize) -> Cow<'_, str> {
    if max_chars < 10 {
        return Cow::Borrowed(path);
    }
    if path.is_ascii() {
        if path.len() <= max_chars {
            return Cow::Borrowed(path);
        }
        let keep_head = (max_chars - 3) / 2;
        let keep_tail = max_chars - 3 - keep_head;
        let head = &path[..keep_head];
        let tail = &path[path.len() - keep_tail..];
        return Cow::Owned(format!("{head}...{tail}"));
    }
    let total_chars = path.chars().count();
    if total_chars <= max_chars {
        return Cow::Borrowed(path);
    }
    let keep_head = (max_chars - 3) / 2;
    let keep_tail = max_chars - 3 - keep_head;
    let tail_start_char = total_chars - keep_tail;
    let mut head_end = 0usize;
    let mut tail_start = path.len();
    for (ci, (bi, _)) in path.char_indices().enumerate() {
        if ci == keep_head {
            head_end = bi;
        }
        if ci == tail_start_char {
            tail_start = bi;
            break;
        }
    }
    Cow::Owned(format!("{}...{}", &path[..head_end], &path[tail_start..]))
}

/// ファイルパスを `(親ディレクトリパス, ファイル名)` に分割します（ゼロアロケーション）。
///
/// ルート直下のファイルや単一ディレクトリ（例: `target/`）の場合は親ディレクトリを `None` とします。
fn split_file_dir_and_name(path: &str) -> (Option<&str>, &str) {
    let trimmed = path.trim_end_matches('/');
    if let Some((dir, _)) = trimmed.rsplit_once('/') {
        let split_at = dir.len() + 1;
        (Some(&path[..split_at]), &path[split_at..])
    } else {
        (None, path)
    }
}

/// 連続相対パス表示用に `(省略後親ディレクトリ, 省略後ファイル名)` を算出します。
///
/// 利用可能文字数 `max_total_chars` を超える場合はファイル名を優先して残し、
/// 親ディレクトリ部分の中央を `...` で省略します。省略不要な場合は `Cow::Borrowed` で
/// 不要な `String` 確保を避けます。
fn format_continuous_path_parts(
    path: &str,
    max_total_chars: usize,
) -> (Option<Cow<'_, str>>, Cow<'_, str>) {
    if path.is_ascii() && path.len() <= max_total_chars {
        let (dir_opt, file_name) = split_file_dir_and_name(path);
        return (dir_opt.map(Cow::Borrowed), Cow::Borrowed(file_name));
    }
    let (dir_opt, file_name) = split_file_dir_and_name(path);
    match dir_opt {
        None => {
            if file_name.chars().count() <= max_total_chars {
                (None, Cow::Borrowed(file_name))
            } else {
                (None, truncate_path_middle(file_name, max_total_chars))
            }
        }
        Some(dir) => {
            let dir_len = dir.chars().count();
            let name_len = file_name.chars().count();
            if dir_len + name_len <= max_total_chars {
                (Some(Cow::Borrowed(dir)), Cow::Borrowed(file_name))
            } else {
                let avail_for_dir = max_total_chars.saturating_sub(name_len);
                if avail_for_dir >= 10 {
                    (
                        Some(truncate_path_middle(dir, avail_for_dir)),
                        Cow::Borrowed(file_name),
                    )
                } else if max_total_chars >= 14 {
                    (
                        Some(Cow::Borrowed(".../")),
                        truncate_path_middle(file_name, max_total_chars - 4),
                    )
                } else {
                    (
                        Some(Cow::Borrowed(".../")),
                        truncate_path_middle(file_name, max_total_chars),
                    )
                }
            }
        }
    }
}

impl ChangesApp {
    /// ファイル一覧の 1 行分（ステータスコード・連続相対パス・リネーム元・Submodule 情報）を描画します。
    fn view_file_row<'a>(
        &'a self,
        section: ContextSection,
        index: usize,
        fc: &'a FileChange,
        is_even: bool,
        max_total_chars: usize,
        colors: &FileRowColors,
    ) -> Element<'a, Message> {
        let lang = self.lang();
        let selected = self.selected_section == Some(section)
            && !self.selected_paths.is_empty()
            && self.selected_paths.contains(fc.path.as_str());
        let code_color = status_code_color_with_colors(&fc.status_code, colors);

        let (dir_opt, display_name) = format_continuous_path_parts(&fc.path, max_total_chars);

        let mut path_row = row![].spacing(0).align_y(Alignment::Center);
        if let Some(dir) = dir_opt {
            path_row = path_row.push(
                crate::views::table_utils::cached_text(dir)
                    .size(13)
                    .color(colors.text_muted),
            );
        }
        path_row = path_row.push(
            crate::views::table_utils::cached_text(display_name)
                .size(13)
                .color(colors.text_primary),
        );

        let mut row_content = row![
            text(&fc.status_code)
                .size(13)
                .wrapping(text::Wrapping::None)
                .color(code_color)
                .width(28.0)
                .align_x(Alignment::Center),
            path_row,
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        if let Some(old) = &fc.orig_path {
            let max_old_chars = (max_total_chars / 2).max(20);
            let display_old = truncate_path_middle(old, max_old_chars);
            row_content = row_content.push(
                crate::views::table_utils::cached_text(format!("[← {display_old}]"))
                    .size(13)
                    .color(colors.text_muted),
            );
        }
        if let Some(sub) = &fc.submodule_summary {
            let sub_color = colors.git_renamed;
            if sub.old_commit != sub.new_commit {
                let old_c = short_submodule_commit(sub.old_commit.as_deref());
                let new_c = short_submodule_commit(sub.new_commit.as_deref());
                row_content = row_content.push(
                    crate::views::table_utils::cached_text(format!(
                        "[Submodule: {old_c} → {new_c}]"
                    ))
                    .size(13)
                    .color(sub_color),
                );
            } else {
                if sub.has_modified_content {
                    row_content = row_content.push(
                        crate::views::table_utils::cached_text(format!(
                            "[{}]",
                            tr(lang, TextKey::SubmoduleModifiedContent)
                        ))
                        .size(13)
                        .color(sub_color),
                    );
                }
                if sub.has_untracked_content {
                    row_content = row_content.push(
                        crate::views::table_utils::cached_text(format!(
                            "[{}]",
                            tr(lang, TextKey::SubmoduleUntrackedContent)
                        ))
                        .size(13)
                        .color(sub_color),
                    );
                }
            }
        }

        let row_selected_bg = colors.row_selected_bg;
        let row_hover_bg = colors.row_hover_bg;
        let row_alt_bg = colors.row_alt_bg;
        let row_text_color = colors.text_primary;
        let row_btn = button(row_content)
            .width(Length::Fill)
            .height(ROW_HEIGHT)
            .padding([2, 6])
            .style(move |_theme, status| {
                let bg = if selected {
                    row_selected_bg
                } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    row_hover_bg
                } else if is_even {
                    row_alt_bg
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: row_text_color,
                    border: Border {
                        radius: 0.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .on_press(Message::RowClicked { section, index });

        mouse_area(row_btn)
            .on_right_press(Message::RowRightClicked { section, index })
            .into()
    }
}


impl ChangesApp {
    /// 画面下部のフッター領域（リサイズ用スプリッター・コミットメッセージ入力・Amend/New Branch/Commit ボタン）を描画します。
    fn view_footer(&self) -> Element<'_, Message> {
        let lang = self.lang();
        let mut col = Column::new().spacing(6).width(Length::Fill);

        // コミットメッセージ履歴モーダルを開くボタン
        let history_btn = button(
            text(icons::HISTORY.to_string()).font(ICON_FONT).size(14),
        )
        .padding([4, 8])
        .on_press(Message::OpenCommitHistory);

        // エディタ高さ調整用の水平スプリッターハンドル
        let splitter = mouse_area(
            container(
                container(Space::new().width(36.0).height(2.0)).style(|theme| {
                    container::Style {
                        background: Some(Background::Color(crate::theme::ColorKey::SplitterHandle.from_iced(theme))),
                        border: Border {
                            radius: 1.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                }),
            )
            .width(Length::Fill)
            .height(8.0)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .on_press(Message::EditorSplitterPressed)
        .interaction(iced::mouse::Interaction::ResizingVertically);

        col = col.push(splitter);

        // 1行目: コミットタイトル（単一行）
        col = col.push(
            text_input(
                tr(lang, TextKey::CommitTitlePlaceholder),
                &self.commit_title,
            )
            .on_input(Message::CommitTitleChanged)
            .width(Length::Fill)
            .size(13),
        );

        // 複数行対応のコミットボディ入力欄（フッター内の残余高さを埋める Fill 要素）
        col = col.push(
            container(
                crate::views::multiline_editor::scrollable_text_editor(&self.commit_body)
                    .placeholder(tr(lang, TextKey::CommitMessagePlaceholder))
                    .on_action(Message::CommitBodyAction)
                    .size(13)
                    .style(|theme: &iced::Theme, status| {
                        let mut s = text_editor::default(theme, status);
                        s.border.width = 0.0;
                        s
                    }),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(1)
            .style(|theme: &iced::Theme| {
                let palette = theme.extended_palette();
                container::Style {
                    background: Some(Background::Color(palette.background.base.color)),
                    border: Border {
                        color: palette.background.strong.color,
                        width: 1.0,
                        radius: 2.0.into(),
                    },
                    ..Default::default()
                }
            }),
        );

        let in_special = self.snapshot.special_status.is_some();
        let is_rebasing = self.snapshot.special_status == Some(SpecialStatus::Rebasing);
        let amend_checked = !in_special && self.amend;
        let mut amend_cb = checkbox(amend_checked)
            .label(tr(lang, TextKey::AmendLabel))
            .size(15)
            .text_size(13);
        if !in_special {
            amend_cb = amend_cb.on_toggle(Message::ToggleAmend);
        }

        let can_new_branch = !amend_checked && !in_special;
        let new_branch_checked = can_new_branch && self.new_branch;
        let mut new_branch_cb = checkbox(new_branch_checked)
            .label("New Branch")
            .size(15)
            .text_size(13);
        if can_new_branch {
            new_branch_cb = new_branch_cb.on_toggle(Message::ToggleNewBranch);
        }

        // フッター最下段: 履歴ボタン / Amend / New Branch / Commit / Commit & Push ボタン行
        let mut action_row = row![
            history_btn,
            amend_cb,
            new_branch_cb,
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if new_branch_checked {
            action_row = action_row.push(
                text_input(
                    "Branch name",
                    &self.new_branch_name,
                )
                .on_input(Message::NewBranchNameChanged)
                .width(160.0)
                .size(13),
            );
        }

        let has_message = !self.commit_title.trim().is_empty();
        let is_merging = self.snapshot.special_status == Some(SpecialStatus::Merging);
        let can_commit = self.snapshot.unmerged.is_empty()
            && (!self.snapshot.staged.is_empty() || amend_checked || is_merging)
            && has_message
            && !is_rebasing
            && !self.busy;

        let mut commit_btn = button(text("Commit").size(13)).padding([5, 12]);
        let mut commit_push_btn = button(text("Commit & Push").size(13)).padding([5, 12]);
        if can_commit {
            commit_btn = commit_btn.on_press(Message::Commit { push_after: false });
            commit_push_btn = commit_push_btn.on_press(Message::Commit { push_after: true });
        }

        action_row = action_row
            .push(space::horizontal())
            .push(commit_btn)
            .push(commit_push_btn);

        col = col.push(action_row);

        container(col)
            .width(Length::Fill)
            .height(self.footer_height)
            .into()
    }
}


impl ChangesApp {
    /// 右クリックコンテキストメニューのオーバーレイを描画します（セクション種別・選択数に応じて項目を出し分け）。
    fn view_context_menu<'a>(&'a self, menu: &'a ContextMenuState) -> Element<'a, Message> {
        let _lang = self.lang();
        let mut items = Column::new().spacing(2).width(210.0);
        let mut item_count = 0usize;
        let mut sep_count = 0usize;

        let is_single = menu.paths.len() == 1;
        let single_path = if is_single { Some(menu.paths[0].clone()) } else { None };

        // 共通メニュー項目（Diff / Log / Open in Explorer / パスコピー）を追加するクロージャ
        let push_common_refs = |mut items: Column<'a, Message>, count: &mut usize| {
            if let Some(p) = single_path.clone() {
                if menu.can_diff {
                    items = items.push(icon_menu_button(
                        icons::DIFF,
                        "Diff",
                        Message::MenuDiff {
                            section: menu.section,
                            path: p.clone(),
                        },
                    ));
                    *count += 1;
                }
                if menu.section != ContextSection::Ignored
                    && !self
                        .find_file(menu.section, &p)
                        .is_some_and(|f| f.status_code.trim() == "??")
                {
                    items = items.push(icon_menu_button(
                        icons::LOG,
                        "Log",
                        Message::MenuLog(p.clone()),
                    ));
                    *count += 1;
                }
                items = items.push(icon_menu_button(
                    icons::FILE_DIRECTORY,
                    "Open in Explorer",
                    Message::MenuOpenInExplorer(p),
                ));
                *count += 1;
            }
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                "Copy Full Path",
                Message::MenuCopyFullPath(menu.paths.clone()),
            ));
            *count += 1;
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                "Copy Relative Path",
                Message::MenuCopyRelativePath(menu.paths.clone()),
            ));
            *count += 1;
            items
        };

        // セクション種別ごとにコンテキストメニュー項目を組み立て
        match menu.section {
            ContextSection::Unmerged => {
                let mut has_top_items = false;
                if let Some(p) = single_path.clone()
                    && menu.can_merge {
                        items = items.push(icon_menu_button(
                            icons::MERGE,
                            "Merge",
                            Message::MenuMerge(p),
                        ));
                        item_count += 1;
                        has_top_items = true;
                    }
                if !self.busy {
                    let is_rebasing =
                        self.snapshot.special_status == Some(SpecialStatus::Rebasing);
                    let ours_label = if is_rebasing {
                        "Resolve Ours (Upstream)"
                    } else {
                        "Resolve Ours"
                    };
                    let theirs_label = if is_rebasing {
                        "Resolve Theirs (Current)"
                    } else {
                        "Resolve Theirs"
                    };
                    items = items.push(icon_menu_button(
                        icons::ARROW_LEFT,
                        ours_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Ours,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::ARROW_RIGHT,
                        theirs_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Theirs,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::CHECK,
                        "Resolve Current",
                        Message::MenuResolve {
                            mode: ResolveMode::Current,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 3;
                    has_top_items = true;
                }
                if has_top_items {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
            }
            ContextSection::Staged => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::MINUS,
                        "Unstage",
                        Message::MenuUnstage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            "Delete",
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Unstaged => {
                if !self.busy {
                    let has_stageable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_none_or(|f| !is_dirty_only_submodule(f))
                    });
                    if has_stageable {
                        items = items.push(icon_menu_button(
                            icons::PLUS,
                            "Stage",
                            Message::MenuStage(menu.paths.clone()),
                        ));
                        item_count += 1;
                    }
                    let has_revertable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(is_unstaged_revertable)
                    });
                    if has_revertable {
                        items = items.push(icon_menu_button(
                            icons::REVERT,
                            "Revert",
                            Message::MenuRevert {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                    if has_stageable || has_revertable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                    }
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            "Delete",
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Ignored => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::PLUS,
                        tr(self.lang(), TextKey::StageForceAddLabel),
                        Message::MenuForceStage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                    items = items.push(icon_menu_button(
                        icons::TRASH,
                        "Delete",
                        Message::MenuDeleteConfirm {
                            section: menu.section,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 1;
                }
            }
        }

        // クリック位置にメニューカードを配置（画面端で見切れないようクランプ）し、背景クリックでメニューを閉じる
        let card = container(items)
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

        let menu_w = 218.0_f32;
        let menu_h = (item_count as f32) * 28.0 + (sep_count as f32) * 9.0 + 12.0;
        let max_x = (self.window_size.width - menu_w - 8.0).max(4.0);
        let max_y = (self.window_size.height - menu_h - 8.0).max(4.0);
        let x = menu.position.x.clamp(4.0, max_x);
        let y = menu.position.y.clamp(4.0, max_y);

        let positioned = column![
            Space::new().height(y),
            row![Space::new().width(x), card],
        ];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu)
        .on_right_press(Message::CloseContextMenu)
        .into()
    }
}


impl ChangesApp {
    /// 画面内モーダル（削除確認・Revert 確認・コミット履歴・エラー表示・Stash 作成）を描画します。
    fn view_modal<'a>(&'a self, modal: &'a ActiveModal) -> Element<'a, Message> {
        let _lang = self.lang();
        // モーダル種別ごとのカード中身を構築
        let card_content: Element<'a, Message> = match modal {
            ActiveModal::DeleteConfirm(state) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    "Confirm Delete",
                    text(format!(
                        "Delete selected {} file(s)?",
                        state.paths.len()
                    ))
                    .size(13),
                    420.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::DeleteButton)))
                            .on_press(Message::ConfirmDelete)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::RevertConfirm { paths, .. } => {
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmRevertMessage)).size(13),
                    text(format!("{} file(s)", paths.len())).size(12),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmRevertTitle),
                    body,
                    420.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::RevertButton)))
                            .on_press(Message::ConfirmRevert)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::RevertSubmoduleConfirm {
                paths,
                dirty_submodules,
                ..
            } => {
                let joined = dirty_submodules.join(", ");
                let msg = tr(self.lang(), TextKey::ConfirmRevertSubmoduleDiscard)
                    .replace("{path}", &joined);
                let body = column![
                    text(msg).size(13),
                    text(format!("{} file(s)", paths.len())).size(12),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmRevertTitle),
                    body,
                    500.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::RevertParentOnlyButton)))
                            .on_press(Message::ConfirmRevertSubmodule {
                                discard_inside: false,
                            })
                            .into(),
                        button(text(tr(self.lang(), TextKey::RevertDiscardBothButton)))
                            .on_press(Message::ConfirmRevertSubmodule {
                                discard_inside: true,
                            })
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::AbortConfirm(status) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmAbortTitle),
                    text(crate::i18n::tr_confirm_abort_special_status(
                        self.lang(),
                        *status,
                    ))
                    .size(13),
                    440.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::AbortButton)))
                            .on_press(Message::AbortSpecialState)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::RemoveIndexLockConfirm(path) => {
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmIndexLockExists)).size(13),
                    text(path.display().to_string())
                        .font(crate::fonts::mono_font())
                        .size(12),
                    text(tr(self.lang(), TextKey::ConfirmIndexLock)).size(13),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmIndexLockTitle),
                    body,
                    460.0,
                    Some(crate::views::ModalCopy {
                        tooltip_label: tr(self.lang(), TextKey::CopyButton),
                        on_press: Message::CopyError(path.display().to_string()),
                    }),
                    vec![
                        button(text(tr(self.lang(), TextKey::UnlockButton)))
                            .on_press(Message::RemoveIndexLock)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::AmendOverwriteConfirm(_) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmAmendOverwriteTitle),
                    text(tr(self.lang(), TextKey::ConfirmAmendOverwriteMessage)).size(13),
                    440.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::YesButton)))
                            .on_press(Message::ConfirmAmendOverwrite)
                            .into(),
                        button(text(tr(self.lang(), TextKey::NoButton)))
                            .on_press(Message::CancelAmendOverwrite)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::CommitHistory => {
                let mut list = Column::new().spacing(4).width(Length::Fill);
                if self.settings.commit_message_history.is_empty() {
                    list = list.push(text(tr(self.lang(), TextKey::CommitHistoryEmpty)).size(13));
                } else {
                    for msg in &self.settings.commit_message_history {
                        let first_line = msg.lines().next().unwrap_or(msg).to_string();
                        let btn = button(text(first_line).size(13))
                            .width(Length::Fill)
                            .on_press(Message::SelectCommitHistory(msg.clone()));
                        list = list.push(crate::views::lazy_info_tooltip(btn, msg.as_str()));
                    }
                }
                column![
                    text(tr(self.lang(), TextKey::MessageHistoryButton)).size(16),
                    scrollable(list).height(240.0),
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang(), TextKey::CloseButton))).on_press(Message::CloseModal),
                    ],
                ]
                .spacing(12)
                .width(480.0)
                .into()
            }
            ActiveModal::Error(err) => {
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Error,
                    tr(self.lang(), TextKey::ErrorLabel),
                    scrollable(text(err.as_str()).size(13)).height(Length::Shrink),
                    440.0,
                    Some(crate::views::ModalCopy {
                        tooltip_label: tr(self.lang(), TextKey::CopyButton),
                        on_press: Message::CopyError(err.clone()),
                    }),
                    vec![
                        button(text(tr(self.lang(), TextKey::CloseButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::CreateStash(state) => {
                return crate::views::modal_backdrop(
                    state.view(self.lang()).map(Message::CreateStash),
                    Message::NoOp,
                );
            }
            ActiveModal::SubmoduleConflictResolved(paths) => {
                let path_list = paths.join("\n");
                let body = column![
                    text(tr(self.lang(), TextKey::SubmoduleConflictResolvedHint)).size(13),
                    text(path_list)
                        .font(crate::fonts::mono_font())
                        .size(12),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Info,
                    tr(self.lang(), TextKey::SubmoduleConflictResolvedTitle),
                    body,
                    460.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::SubmoduleUpdateRunButton)))
                            .on_press(Message::RunSubmoduleUpdateForResolved(paths.clone()))
                            .into(),
                        button(text(tr(self.lang(), TextKey::KeepAsIsButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
            ActiveModal::ResolveCurrentMarkersConfirm { marked_paths, .. } => {
                let path_list = marked_paths.join("\n");
                let body = column![
                    text(tr(self.lang(), TextKey::ConfirmResolveCurrentMarkersMessage)).size(13),
                    scrollable(
                        text(path_list)
                            .font(crate::fonts::mono_font())
                            .size(12),
                    )
                    .height(Length::Shrink),
                ]
                .spacing(8);
                return crate::views::message_modal(
                    crate::views::ModalSeverity::Warning,
                    tr(self.lang(), TextKey::ConfirmResolveCurrentMarkersTitle),
                    body,
                    480.0,
                    None,
                    vec![
                        button(text(tr(self.lang(), TextKey::ResolveAnywayButton)))
                            .on_press(Message::ConfirmResolveCurrent)
                            .into(),
                        button(text(tr(self.lang(), TextKey::CancelButton)))
                            .on_press(Message::CloseModal)
                            .into(),
                    ],
                    Message::NoOp,
                );
            }
        };

        let card = container(card_content)
            .padding(16)
            .style(crate::views::card_container_style);

        crate::views::modal_backdrop(card, Message::NoOp)
    }
}


impl ChangesApp {
    /// 自身の実行ファイルを別サブコマンド（`logs`, `push`, `--internal-merge` 等）として起動します。
    fn spawn_sub_exe(&self, args: &[&str]) {
        match std::env::current_exe() {
            Ok(exe) => {
                let mut cmd = Command::new(exe);
                cmd.current_dir(&self.working_dir)
                    .env_remove("CRUSTGIT_ASKPASS")
                    .args(args);
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                if let Err(e) = cmd.spawn() {
                    logger::log_line(
                        "ERROR",
                        &format!("Failed to spawn sub-process ({}): {e}", args.join(" ")),
                    );
                }
            }
            Err(e) => {
                logger::log_line("ERROR", &format!("Failed to resolve current_exe: {e}"));
            }
        }
    }

    /// 対象ファイル（または Submodule）の Diff ビューを別プロセスで起動します。
    fn launch_diff(&mut self, fc: &FileChange, is_staged: bool) {
        if fc.is_submodule {
            let (left_rev, right_rev, left_label, right_label) = if is_staged {
                let head = if !self.snapshot.branch.is_unborn {
                    "HEAD"
                } else {
                    EMPTY_TREE_HASH
                };
                (head, ":0", head, "Index (:0)")
            } else {
                (
                    ":0",
                    crate::views::WORKING_TREE_REV,
                    "Index (:0)",
                    "Working",
                )
            };
            crate::views::submodule_diff::spawn_submodule_diff(
                &crate::views::submodule_diff::SubmoduleDiffRequest {
                    working_dir: self.working_dir.clone(),
                    path: fc.path.clone(),
                    left_rev: left_rev.to_string(),
                    right_rev: right_rev.to_string(),
                    left_label: left_label.to_string(),
                    right_label: right_label.to_string(),
                },
            );
            return;
        }

        let req = build_diff_request(
            &self.working_dir,
            fc,
            is_staged,
            self.snapshot.branch.is_unborn,
        );

        match self.settings.tool_kind {
            DiffMergeToolKind::BuiltIn => {
                if is_section_file_binary(
                    &self.working_dir,
                    fc,
                    is_staged,
                    self.snapshot.branch.is_unborn,
                ) {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::BinaryFileSkipMessage).to_string(),
                    ));
                    return;
                }
                crate::views::diff_view::spawn_builtin_diff(&req);
            }
            DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
                let detected = detect_external_tools();
                if let Some(err) = crate::views::diff_view::launch_external_diff_with(
                    &req,
                    self.settings.tool_kind,
                    &detected,
                    self.lang(),
                ) {
                    self.active_modal = Some(ActiveModal::Error(err));
                }
            }
        }
    }

    /// コンフリクト解決プランを構築し、Git コマンド列を非同期実行します。
    fn execute_resolve(&mut self, mode: ResolveMode, paths: &[String]) -> Task<Message> {
        let plan = build_resolve_plan(
            mode,
            paths,
            |p| {
                self.find_file(ContextSection::Unmerged, p)
                    .map(|f| (f.status_code.as_str(), f.is_submodule))
            },
            |p| fs::symlink_metadata(self.working_dir.join(p)).is_ok_and(|m| !m.is_dir()),
            |p| fs::symlink_metadata(self.working_dir.join(p)).is_ok(),
            |p| {
                let submod = self.working_dir.join(p);
                submod.is_dir() && submod.join(".git").exists()
            },
            |p, stage| fetch_submodule_stage_entry(&self.working_dir, p, stage),
            |p| fetch_submodule_head_hash(&self.working_dir, p),
        );
        if plan.commands.is_empty() {
            if !plan.uninitialized_submodules.is_empty() {
                self.active_modal = Some(ActiveModal::Error(
                    tr(
                        self.lang(),
                        TextKey::UninitializedSubmoduleResolveCurrentError,
                    )
                    .to_string(),
                ));
            }
            return Task::none();
        }
        self.pending_resolved_submodules = plan.resolved_submodules;
        self.spawn_git_commands(plan.commands, false)
    }

    /// 競合ファイルの Merge ビュー（内蔵または外部ツール）を起動します。
    fn launch_merge(&mut self, rel_path: &str) -> Task<Message> {
        let full_path = self.working_dir.join(rel_path);
        if !fs::symlink_metadata(&full_path).is_ok_and(|m| !m.is_dir()) {
            self.active_modal = Some(ActiveModal::Error(
                tr(self.lang(), TextKey::MergeTargetFileNotFound).to_string(),
            ));
            return Task::none();
        }
        match self.settings.tool_kind {
            DiffMergeToolKind::BuiltIn => {
                if is_file_binary(&full_path) {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::BinaryFileSkipMessage).to_string(),
                    ));
                    return Task::none();
                }
                let wd = self.working_dir.to_string_lossy().to_string();
                self.spawn_sub_exe(&["--internal-merge", &wd, rel_path]);
                Task::none()
            }
            DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
                let detected = detect_external_tools();
                let exe = match self.settings.tool_kind {
                    DiffMergeToolKind::VsCode => match detected.vscode {
                        Some(p) => p,
                        None => {
                            self.active_modal = Some(ActiveModal::Error(
                                tr(self.lang(), TextKey::VsCodeNotDetected).to_string(),
                            ));
                            return Task::none();
                        }
                    },
                    DiffMergeToolKind::WinMerge => match detected.winmerge {
                        Some(p) => p,
                        None => {
                            self.active_modal = Some(ActiveModal::Error(
                                tr(self.lang(), TextKey::WinMergeNotDetected).to_string(),
                            ));
                            return Task::none();
                        }
                    },
                    DiffMergeToolKind::BuiltIn => return Task::none(),
                };
                let wd = self.working_dir.clone();
                let rel = rel_path.to_string();
                let tool_kind = self.settings.tool_kind;
                Task::perform(
                    async move { launch_external_merge(wd, rel, tool_kind, exe) },
                    Message::ExternalMergeFinished,
                )
            }
        }
    }
}

/// Staged / Unstaged ファイルから `DiffRequest` を構築します。
fn build_diff_request(
    working_dir: &Path,
    fc: &FileChange,
    is_staged: bool,
    is_unborn: bool,
) -> crate::views::diff_view::DiffRequest {
    let (left_rev, left_label, right_rev, right_label) = if is_staged {
        if is_unborn {
            (EMPTY_TREE_HASH, "(Empty)", ":0", "Index (:0)")
        } else {
            ("HEAD", "HEAD", ":0", "Index (:0)")
        }
    } else if fc.is_untracked || fc.status_code == "??" {
        (
            EMPTY_TREE_HASH,
            "(Empty)",
            crate::views::diff_view::WORKING_TREE_REV,
            "Working (Untracked)",
        )
    } else {
        (
            ":0",
            "Index (:0)",
            crate::views::diff_view::WORKING_TREE_REV,
            "Working",
        )
    };

    crate::views::diff_view::DiffRequest {
        working_dir: working_dir.to_path_buf(),
        path: fc.path.clone(),
        old_path: fc.orig_path.clone(),
        left_rev: left_rev.to_string(),
        right_rev: right_rev.to_string(),
        left_label: left_label.to_string(),
        right_label: right_label.to_string(),
        remerge_diff: false,
    }
}

/// 外部マージツール（VS Code / WinMerge）向けの CLI 引数リストを構築します（`docs/architecture.md` 3.5節準拠）。
fn build_external_merge_args(
    tool_kind: DiffMergeToolKind,
    local_path: &Path,
    base_path: &Path,
    remote_path: &Path,
    merged_path: &Path,
) -> Vec<std::ffi::OsString> {
    match tool_kind {
        DiffMergeToolKind::VsCode => vec![
            "--wait".into(),
            "--merge".into(),
            remote_path.as_os_str().to_os_string(),
            local_path.as_os_str().to_os_string(),
            base_path.as_os_str().to_os_string(),
            merged_path.as_os_str().to_os_string(),
        ],
        DiffMergeToolKind::WinMerge => vec![
            "/e".into(),
            "/u".into(),
            "/wl".into(),
            "/wm".into(),
            "/dl".into(),
            "Ours".into(),
            "/dm".into(),
            "Base".into(),
            "/dr".into(),
            "Theirs".into(),
            local_path.as_os_str().to_os_string(),
            base_path.as_os_str().to_os_string(),
            remote_path.as_os_str().to_os_string(),
            "/o".into(),
            merged_path.as_os_str().to_os_string(),
        ],
        DiffMergeToolKind::BuiltIn => Vec::new(),
    }
}

/// テキスト 3-way マージの対象外（Submodule 競合・削除競合・片側追加競合）かどうかを判定します。
fn is_non_text_merge_conflict(fc: &FileChange) -> bool {
    fc.is_submodule || matches!(fc.status_code.as_str(), "DU" | "UD" | "DD" | "AU" | "UA")
}

/// 競合解決の実行計画（Git コマンド列・事後案内対象サブモジュール・未初期化サブモジュール）。
#[derive(Debug, Default, PartialEq, Eq)]
struct ResolvePlan {
    commands: Vec<Vec<String>>,
    resolved_submodules: Vec<String>,
    uninitialized_submodules: Vec<String>,
}

/// `git ls-files -u -z -- <path>` のヌル終端出力から対象パス・ステージ（2: Ours, 3: Theirs）の `(mode, hash)` を取得します。
fn parse_unmerged_stage_entry_z(
    raw: &[u8],
    target_path: &str,
    target_stage: u8,
) -> Option<(String, String)> {
    let target_stage_str = target_stage.to_string();
    let target_clean = target_path.trim_end_matches('/');
    for entry in raw.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let line = crate::git_runner::decode_git_output(entry);
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        if path.trim_end_matches('/') != target_clean {
            continue;
        }
        let mut parts = meta.split_whitespace();
        let mode = parts.next()?;
        let hash = parts.next()?;
        let stage = parts.next()?;
        if stage == target_stage_str {
            return Some((mode.to_string(), hash.to_string()));
        }
    }
    None
}

/// Unmerged 状態エントリについて、指定ステージ（2: Ours, 3: Theirs）の `(mode, hash)` を取得します。
fn fetch_submodule_stage_entry(
    working_dir: &Path,
    path: &str,
    target_stage: u8,
) -> Option<(String, String)> {
    let out = new_git_command(working_dir, false)
        .args(["ls-files", "-u", "-z", "--", path])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_unmerged_stage_entry_z(&out.stdout, path, target_stage)
}

/// 初期化済みサブモジュールの現在の `HEAD` コミットハッシュを取得します。
fn fetch_submodule_head_hash(working_dir: &Path, path: &str) -> Option<String> {
    let submod_dir = working_dir.join(path);
    if !submod_dir.is_dir() || !submod_dir.join(".git").exists() {
        return None;
    }
    let out = new_git_command(&submod_dir, false)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let hash = crate::git_runner::decode_git_output(&out.stdout)
        .trim()
        .to_string();
    (!hash.is_empty()).then_some(hash)
}

/// 競合解決モードと対象ファイル情報から実行する Git コマンド列と事後案内対象を構築します。
#[allow(clippy::too_many_arguments)]
fn build_resolve_plan<'a, F, G, K, H, I, J>(
    mode: ResolveMode,
    paths: &[String],
    find_info: F,
    path_exists: G,
    submod_dir_exists: K,
    submod_initialized: H,
    find_stage_entry: I,
    find_submod_head_hash: J,
) -> ResolvePlan
where
    F: Fn(&str) -> Option<(&'a str, bool)>,
    G: Fn(&str) -> bool,
    K: Fn(&str) -> bool,
    H: Fn(&str) -> bool,
    I: Fn(&str, u8) -> Option<(String, String)>,
    J: Fn(&str) -> Option<String>,
{
    let mut plan = ResolvePlan::default();
    match mode {
        ResolveMode::Ours | ResolveMode::Theirs => {
            let target_stage = if mode == ResolveMode::Ours { 2 } else { 3 };
            let mut rm_paths = Vec::new();
            let mut co_paths = Vec::new();
            for p in paths {
                let (status, is_submodule) = find_info(p).unwrap_or(("", false));
                let is_delete_side = match mode {
                    ResolveMode::Ours => matches!(status, "DU" | "DD" | "UA"),
                    ResolveMode::Theirs => matches!(status, "UD" | "DD" | "AU"),
                    ResolveMode::Current => false,
                };
                if is_delete_side {
                    rm_paths.push(p.clone());
                } else if is_submodule {
                    if let Some((stage_mode, hash)) = find_stage_entry(p, target_stage) {
                        if stage_mode == "160000" {
                            let needs_sync =
                                find_submod_head_hash(p).as_deref() != Some(hash.as_str());
                            plan.commands.push(vec![
                                "update-index".into(),
                                format!("--cacheinfo=160000,{hash},{p}"),
                            ]);
                            if needs_sync {
                                plan.resolved_submodules.push(p.clone());
                            }
                        } else {
                            co_paths.push(p.clone());
                        }
                    }
                } else {
                    co_paths.push(p.clone());
                }
            }
            if !rm_paths.is_empty() {
                let mut rm = vec!["rm".into(), "-f".into(), "--".into()];
                rm.extend(rm_paths);
                plan.commands.push(rm);
            }
            if !co_paths.is_empty() {
                let side_flag = match mode {
                    ResolveMode::Ours => "--ours",
                    ResolveMode::Theirs => "--theirs",
                    ResolveMode::Current => unreachable!(),
                };
                let mut co = vec!["checkout".into(), side_flag.into(), "--".into()];
                co.extend(co_paths.clone());
                plan.commands.push(co);
                let mut add = vec!["add".into(), "--".into()];
                add.extend(co_paths);
                plan.commands.push(add);
            }
        }
        ResolveMode::Current => {
            let mut rm_paths = Vec::new();
            let mut add_paths = Vec::new();
            for p in paths {
                let (_, is_submodule) = find_info(p).unwrap_or(("", false));
                if is_submodule {
                    if submod_initialized(p) {
                        add_paths.push(p.clone());
                    } else if !submod_dir_exists(p) {
                        rm_paths.push(p.clone());
                    } else {
                        plan.uninitialized_submodules.push(p.clone());
                    }
                } else if path_exists(p) {
                    add_paths.push(p.clone());
                } else {
                    rm_paths.push(p.clone());
                }
            }
            if !rm_paths.is_empty() {
                let mut rm = vec!["rm".into(), "-f".into(), "--".into()];
                rm.extend(rm_paths);
                plan.commands.push(rm);
            }
            if !add_paths.is_empty() {
                let mut add = vec!["add".into(), "--".into()];
                add.extend(add_paths);
                plan.commands.push(add);
            }
        }
    }
    plan
}

/// コマンドライン長上限（Windows 32KB）を回避するための 1 チャンクあたりの最大パス文字数合計。
const GIT_CMD_MAX_PATH_BYTES: usize = 8192;

/// `prefix`（例: `["add", "--"]`）と `paths` から、安全な引数長ごとに分割した Git コマンド列を構築します。
fn build_chunked_git_commands(prefix: &[&str], paths: &[String]) -> Vec<Vec<String>> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut cmds = Vec::new();
    let mut current: Vec<String> = prefix.iter().map(|s| (*s).to_string()).collect();
    let mut current_bytes = 0usize;
    let prefix_len = prefix.len();

    for p in paths {
        let p_bytes = p.len() + 1;
        if current.len() > prefix_len && current_bytes + p_bytes > GIT_CMD_MAX_PATH_BYTES {
            cmds.push(current);
            current = prefix.iter().map(|s| (*s).to_string()).collect();
            current_bytes = 0;
        }
        current_bytes += p_bytes;
        current.push(p.clone());
    }
    if current.len() > prefix_len {
        cmds.push(current);
    }
    cmds
}

/// セクションに応じたバイナリ判定（Staged は Index/HEAD、Unstaged は作業ツリー実体）を行います。
fn is_section_file_binary(
    working_dir: &Path,
    fc: &FileChange,
    is_staged: bool,
    is_unborn: bool,
) -> bool {
    if is_staged {
        if fc.status_code.trim() == "D" {
            if is_unborn {
                return false;
            }
            let target = fc.orig_path.as_deref().unwrap_or(&fc.path);
            return is_revision_binary(working_dir, "HEAD", target);
        }
        return is_revision_binary(working_dir, ":0", &fc.path);
    }
    is_file_binary(&working_dir.join(&fc.path))
}

/// Submodule が「コミットポインタ変更なしの内部 dirty のみ」であるかを判定します。
fn is_dirty_only_submodule(fc: &FileChange) -> bool {
    if !fc.is_submodule || fc.is_untracked {
        return false;
    }
    fc.submodule_summary
        .as_ref()
        .is_some_and(|s| s.old_commit == s.new_commit)
}

/// Unstaged セクションで Revert 可能かどうかを判定します。
fn is_unstaged_revertable(fc: &FileChange) -> bool {
    !fc.is_untracked && !matches!(fc.status_code.trim(), "??" | "A" | "R" | "C")
}

/// Staged ファイルの Unstage 対象パス列を展開します（リネーム `R` の移動元も含め、重複を排除します）。
fn expand_unstage_paths<'a, F>(paths: &[String], find_staged: F) -> Vec<String>
where
    F: Fn(&str) -> Option<&'a FileChange>,
{
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        if seen.insert(p.clone()) {
            out.push(p.clone());
        }
        if let Some(fc) = find_staged(p)
            && fc.status_code.trim() == "R"
            && let Some(orig) = fc.orig_path.as_ref()
            && seen.insert(orig.clone())
        {
            out.push(orig.clone());
        }
    }
    out
}

/// Unstage コマンド列を構築します（Unborn HEAD 時は `git rm --cached -f -r --` を使用）。
fn build_unstage_cmds(is_unborn: bool, paths: &[String]) -> Vec<Vec<String>> {
    if is_unborn {
        build_chunked_git_commands(&["rm", "--cached", "-f", "-r", "--"], paths)
    } else {
        build_chunked_git_commands(&["reset", "HEAD", "--"], paths)
    }
}

/// Rebase 継続時に編集済みコミットメッセージを書き戻し、`-c commit.cleanup=whitespace` 付きで `rebase --continue` を実行します。
fn continue_rebase_with_message(working_dir: &Path, message: &str) -> Result<(), String> {
    if !message.is_empty()
        && let Some(git_dir) = resolve_git_dir(working_dir) {
            let msg_path = git_dir.join("rebase-merge").join("message");
            let apply_msg_path = git_dir.join("rebase-apply").join("final-commit");
            let target_msg_path = if msg_path.exists() {
                Some(msg_path)
            } else if apply_msg_path.exists() {
                Some(apply_msg_path)
            } else {
                None
            };
            if let Some(p) = target_msg_path {
                fs::write(&p, format!("{message}\n"))
                    .map_err(|e| format!("Failed to update rebase message: {e}"))?;
            }
        }
    run_git_sequence(
        working_dir,
        &[vec![
            "-c".to_string(),
            "commit.cleanup=whitespace".to_string(),
            "rebase".to_string(),
            "--continue".to_string(),
        ]],
    )
}

/// 通常ファイルに標準的な Git コンフリクトマーカー（`<<<<<<<` / `|||||||` / `>>>>>>>`）が残存しているかを判定します。
fn file_has_conflict_markers(path: &Path) -> bool {
    use std::io::Read;
    const MAX_SCAN_BYTES: u64 = 5 * 1024 * 1024;
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut buf = Vec::new();
    if file.take(MAX_SCAN_BYTES).read_to_end(&mut buf).is_err() {
        return false;
    }
    let decoded = crate::encoding::detect_and_decode(&buf);
    if decoded.format.is_binary {
        return false;
    }
    decoded.text.lines().any(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.starts_with("<<<<<<< ")
            || line == "<<<<<<<"
            || line.starts_with("||||||| ")
            || line == "|||||||"
            || line.starts_with(">>>>>>> ")
            || line == ">>>>>>>"
    })
}

/// 3-way マージ用一時ファイル（Base/Ours/Theirs）を展開し外部マージツールを起動します。
fn launch_external_merge(
    working_dir: PathBuf,
    rel_path: String,
    tool_kind: DiffMergeToolKind,
    exe: PathBuf,
) -> Result<(), String> {
    let safe_rel = crate::temp_files::validate_safe_rel_path(&rel_path).map_err(|e| {
        let msg = format!("Rejected unsafe merge path: {e}");
        logger::log_line("ERROR", &msg);
        msg
    })?;

    let tmp_dir = crate::temp_files::merge_tmp_dir();
    let _ = fs::create_dir_all(&tmp_dir);
    crate::temp_files::cleanup_old_files_in_dir(
        &tmp_dir,
        std::time::Duration::from_secs(24 * 60 * 60),
    );

    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let file_name = crate::temp_files::sanitize_temp_file_name(&rel_path, "merge.txt");

    let base_path = tmp_dir.join(format!("base_{pid}_{seq}_{file_name}"));
    let local_path = tmp_dir.join(format!("ours_{pid}_{seq}_{file_name}"));
    let remote_path = tmp_dir.join(format!("theirs_{pid}_{seq}_{file_name}"));
    let merged_path = strip_unc_prefix(&working_dir).join(safe_rel);

    let base_bytes = fetch_stage_bytes(&working_dir, 1, &rel_path);
    let local_bytes = fetch_stage_bytes(&working_dir, 2, &rel_path);
    let remote_bytes = fetch_stage_bytes(&working_dir, 3, &rel_path);

    if let Err(e) = fs::write(&base_path, base_bytes)
        .and_then(|_| fs::write(&local_path, local_bytes))
        .and_then(|_| fs::write(&remote_path, remote_bytes))
    {
        let msg = format!("Failed to write external merge temp files for {rel_path}: {e}");
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }

    let args = build_external_merge_args(
        tool_kind,
        &local_path,
        &base_path,
        &remote_path,
        &merged_path,
    );
    let mut cmd = Command::new(&exe);
    cmd.args(&args);
    if let Err(e) = cmd.spawn() {
        let msg = format!("Failed to launch external merge tool ({}): {e}", exe.display());
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    Ok(())
}

/// 指定ステージ番号（`1`=Base, `2`=Ours, `3`=Theirs）の Blob バイト列を `git cat-file -p` で取得します。
fn fetch_stage_bytes(working_dir: &Path, stage: u8, rel_path: &str) -> Vec<u8> {
    let spec = format!(":{stage}:{rel_path}");
    match new_git_command(working_dir, false)
        .args(["cat-file", "-p", "--", &spec])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => out.stdout,
        _ => Vec::new(),
    }
}

/// Git コマンド列を順次実行します。
fn run_git_sequence(working_dir: &Path, commands: &[Vec<String>]) -> Result<(), String> {
    for args in commands {
        logger::log_line("CHANGES_GIT", &format!("git {}", args.join(" ")));
        let output = new_git_command(working_dir, false)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed to run git: {e}"))?;
        if !output.status.success() {
            return Err(format_git_command_error(
                &output,
                &format!("git {}", args.join(" ")),
            ));
        }
    }
    Ok(())
}

/// 未追跡ファイル・ディレクトリをディスクから削除します。
fn delete_untracked_files(working_dir: &Path, paths: &[String]) -> Result<(), String> {
    for rel in paths {
        let target = working_dir.join(rel);
        let meta = match fs::symlink_metadata(&target) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", target.display())),
        };
        if meta.file_type().is_symlink() {
            // シンボリックリンク／Windows ジャンクションはリンク先を辿らずリンクエントリのみ削除する。
            // Windows のディレクトリリンク／ジャンクションは remove_dir が必要なためフォールバックする。
            if let Err(file_err) = fs::remove_file(&target) {
                fs::remove_dir(&target).map_err(|_| format!("{}: {file_err}", target.display()))?;
            }
        } else if meta.is_dir() {
            fs::remove_dir_all(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        } else {
            fs::remove_file(&target).map_err(|e| format!("{}: {e}", target.display()))?;
        }
    }
    Ok(())
}

/// クリップボードコピー用に相対パス一覧を改行区切りで整形します。
fn format_relative_paths_for_clipboard(paths: &[String]) -> String {
    paths.join("\n")
}

/// クリップボードコピー用に完全パス一覧を改行区切りで整形します（削除済みファイルにも対応するため実在確認・`canonicalize` は行いません）。
fn format_full_paths_for_clipboard(working_dir: &Path, paths: &[String]) -> String {
    paths
        .iter()
        .map(|rel| format_full_path(working_dir, rel))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 作業ディレクトリと相対パスを結合し、OS に合わせた区切り文字の完全パス文字列を返します。
fn format_full_path(working_dir: &Path, rel: &str) -> String {
    let base = working_dir.to_string_lossy();
    let base_clean = base.strip_prefix(r"\\?\").unwrap_or(&base);
    let rel_clean = rel.trim_end_matches(&['/', '\\'][..]);
    let joined = if rel_clean.is_empty() {
        PathBuf::from(base_clean)
    } else {
        Path::new(base_clean).join(rel_clean)
    };
    let s = joined.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        s.replace('/', "\\")
    }
    #[cfg(not(target_os = "windows"))]
    {
        s.replace('\\', "/")
    }
}

/// Submodule のコミットハッシュを 7 桁に短縮します（`None` の場合は `"none"`）。
fn short_submodule_commit(commit: Option<&str>) -> &str {
    match commit {
        Some(s) => s.get(..7).unwrap_or(s),
        None => "none",
    }
}

/// フィルタ文字列がファイルパスまたはリネーム元パスに（ASCII 大文字・小文字非区別で）一致するか判定します。
fn matches_filter(fc: &FileChange, filter: &str) -> bool {
    contains_ascii_case_insensitive(&fc.path, filter)
        || fc
            .orig_path
            .as_deref()
            .is_some_and(|orig| contains_ascii_case_insensitive(orig, filter))
}

/// ASCII 大文字・小文字を区別せずに `haystack` が `needle` を含むか判定します。
fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// ファイル一覧描画で共通利用する解決済みテーマカラー群（`view_file_list()` ごとに1回だけ算出）。
struct FileRowColors {
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    git_modified: Color,
    git_added: Color,
    git_deleted: Color,
    git_renamed: Color,
    git_conflict: Color,
    badge_error_bg: Color,
    row_selected_bg: Color,
    row_hover_bg: Color,
    row_alt_bg: Color,
}

impl FileRowColors {
    fn from_theme(theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            text_primary: crate::theme::color(theme, crate::theme::ColorKey::TextPrimary),
            text_secondary: crate::theme::color(theme, crate::theme::ColorKey::TextSecondary),
            text_muted: crate::theme::color(theme, crate::theme::ColorKey::TextMuted),
            git_modified: crate::theme::color(theme, crate::theme::ColorKey::GitModified),
            git_added: crate::theme::color(theme, crate::theme::ColorKey::GitAdded),
            git_deleted: crate::theme::color(theme, crate::theme::ColorKey::GitDeleted),
            git_renamed: crate::theme::color(theme, crate::theme::ColorKey::GitRenamed),
            git_conflict: crate::theme::color(theme, crate::theme::ColorKey::GitConflict),
            badge_error_bg: crate::theme::color(theme, crate::theme::ColorKey::BadgeErrorBg),
            row_selected_bg: crate::theme::color(theme, crate::theme::ColorKey::RowSelectedBg),
            row_hover_bg: crate::theme::color(theme, crate::theme::ColorKey::TableRowHoverBg),
            row_alt_bg: crate::theme::color(theme, crate::theme::ColorKey::TableRowAltBg),
        }
    }
}

/// 事前解決済みカラー群を使ってステータスコードに応じた表示色を返します。
#[inline]
fn status_code_color_with_colors(code: &str, colors: &FileRowColors) -> Color {
    match code.trim() {
        "M" | "T" => colors.git_modified,
        "A" => colors.git_added,
        "D" => colors.git_deleted,
        "R" | "C" => colors.git_renamed,
        "UU" | "AA" | "DD" | "AU" | "UA" | "DU" | "UD" => colors.git_conflict,
        _ => colors.text_secondary,
    }
}

/// ステータスコードに応じた表示色を返します。
#[allow(dead_code)]
fn status_code_color(code: &str) -> Color {
    let colors = FileRowColors::from_theme(crate::theme::current_resolved_theme());
    status_code_color_with_colors(code, &colors)
}


/// 通常時（スプリッター非ドラッグ中）のイベントフィルタ。
/// `CursorMoved` は座標保存のみに留めて `None` を返し、画面全体の再構築を抑止します。
fn listen_events_idle(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

/// スプリッタードラッグ中のイベントフィルタ。
/// ドラッグ追従のため `CursorMoved` を `Message::CursorMoved` として流します。
fn listen_events_dragging(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

fn section_action_button_style(theme: &iced::Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Active => (
            crate::theme::ColorKey::FlatButtonBg.from_iced(theme),
            crate::theme::ColorKey::TextSecondary.from_iced(theme),
        ),
        button::Status::Hovered => (
            crate::theme::ColorKey::FlatButtonHoverBg.from_iced(theme),
            crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Pressed => (
            crate::theme::ColorKey::FlatButtonPressedBg.from_iced(theme),
            crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ),
        button::Status::Disabled => (
            crate::theme::ColorKey::FlatButtonDisabledBg.from_iced(theme),
            crate::theme::ColorKey::TextDisabled.from_iced(theme),
        ),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: iced::Border {
            radius: 4.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// コミットメッセージ全文を「1行目（タイトル）」と「ボディ」に分割します。
///
/// 2行目が空行（空白のみ含む）の場合はその1行をスキップして3行目以降をボディとし、
/// 2行目が空でない場合は2行目以降をそのままボディとして保持します。
fn split_commit_message(msg: &str) -> (String, String) {
    let normalized = msg.replace("\r\n", "\n").replace('\r', "\n");
    let Some((first, rest)) = normalized.split_once('\n') else {
        return (normalized.trim_end().to_string(), String::new());
    };
    let title = first.trim_end().to_string();
    let body = if let Some((second, after_second)) = rest.split_once('\n') {
        if second.trim().is_empty() {
            after_second.to_string()
        } else {
            rest.to_string()
        }
    } else if rest.trim().is_empty() {
        String::new()
    } else {
        rest.to_string()
    };
    (title, body)
}

/// タイトルとボディを Git 標準形式（空行区切り）のコミットメッセージへ結合します。
fn join_commit_message(title: &str, body: &str) -> String {
    let t = title.trim();
    let b = body.trim_end();
    if b.trim().is_empty() {
        t.to_string()
    } else if t.is_empty() {
        b.to_string()
    } else {
        format!("{t}\n\n{b}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_relative_paths_for_clipboard() {
        let paths = vec![
            "src/main.rs".to_string(),
            "docs/日本語 ファイル.md".to_string(),
        ];
        assert_eq!(
            format_relative_paths_for_clipboard(&paths),
            "src/main.rs\ndocs/日本語 ファイル.md"
        );
    }

    #[test]
    fn test_format_full_paths_for_clipboard() {
        let paths = vec![
            "src/main.rs".to_string(),
            "untracked_dir/".to_string(),
        ];
        #[cfg(not(target_os = "windows"))]
        {
            let working_dir = Path::new("/home/user/repo");
            assert_eq!(
                format_full_paths_for_clipboard(working_dir, &paths),
                "/home/user/repo/src/main.rs\n/home/user/repo/untracked_dir"
            );
        }
        #[cfg(target_os = "windows")]
        assert_eq!(
            format_full_paths_for_clipboard(Path::new(r"\\?\C:\repo"), &paths),
            "C:\\repo\\src\\main.rs\nC:\\repo\\untracked_dir"
        );
    }

    #[test]
    fn test_build_diff_request_revisions_and_labels() {
        let wd = Path::new("/repo");
        let tracked = FileChange {
            path: "src/lib.rs".to_string(),
            orig_path: None,
            status_code: "M".to_string(),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        };
        let untracked = FileChange {
            path: "new.txt".to_string(),
            orig_path: None,
            status_code: "??".to_string(),
            is_untracked: true,
            is_submodule: false,
            submodule_summary: None,
        };

        // Staged (通常 HEAD)
        let req = build_diff_request(wd, &tracked, true, false);
        assert_eq!(req.left_rev, "HEAD");
        assert_eq!(req.left_label, "HEAD");
        assert_eq!(req.right_rev, ":0");
        assert_eq!(req.right_label, "Index (:0)");

        // Staged (Unborn HEAD)
        let req = build_diff_request(wd, &tracked, true, true);
        assert_eq!(req.left_rev, EMPTY_TREE_HASH);
        assert_eq!(req.left_label, "(Empty)");
        assert_eq!(req.right_rev, ":0");
        assert_eq!(req.right_label, "Index (:0)");

        // Unstaged (Untracked)
        let req = build_diff_request(wd, &untracked, false, false);
        assert_eq!(req.left_rev, EMPTY_TREE_HASH);
        assert_eq!(req.left_label, "(Empty)");
        assert_eq!(req.right_rev, crate::views::diff_view::WORKING_TREE_REV);
        assert_eq!(req.right_label, "Working (Untracked)");

        // Unstaged (Tracked)
        let req = build_diff_request(wd, &tracked, false, false);
        assert_eq!(req.left_rev, ":0");
        assert_eq!(req.left_label, "Index (:0)");
        assert_eq!(req.right_rev, crate::views::diff_view::WORKING_TREE_REV);
        assert_eq!(req.right_label, "Working");
    }

    #[test]
    fn test_build_external_merge_args() {
        let local = Path::new("/tmp/ours.txt");
        let base = Path::new("/tmp/base.txt");
        let remote = Path::new("/tmp/theirs.txt");
        let merged = Path::new("/repo/conflict.txt");

        let vscode_args =
            build_external_merge_args(DiffMergeToolKind::VsCode, local, base, remote, merged);
        assert_eq!(
            vscode_args,
            vec![
                std::ffi::OsString::from("--wait"),
                "--merge".into(),
                remote.as_os_str().to_os_string(),
                local.as_os_str().to_os_string(),
                base.as_os_str().to_os_string(),
                merged.as_os_str().to_os_string(),
            ]
        );

        let winmerge_args =
            build_external_merge_args(DiffMergeToolKind::WinMerge, local, base, remote, merged);
        assert_eq!(
            winmerge_args,
            vec![
                std::ffi::OsString::from("/e"),
                "/u".into(),
                "/wl".into(),
                "/wm".into(),
                "/dl".into(),
                "Ours".into(),
                "/dm".into(),
                "Base".into(),
                "/dr".into(),
                "Theirs".into(),
                local.as_os_str().to_os_string(),
                base.as_os_str().to_os_string(),
                remote.as_os_str().to_os_string(),
                "/o".into(),
                merged.as_os_str().to_os_string(),
            ]
        );
    }

    #[test]
    fn test_build_unstage_cmd_unborn_and_normal() {
        assert_eq!(
            build_unstage_cmds(true, &["a.txt".into()]),
            vec![vec!["rm", "--cached", "-f", "-r", "--", "a.txt"]]
        );
        assert_eq!(
            build_unstage_cmds(false, &["a.txt".into()]),
            vec![vec!["reset", "HEAD", "--", "a.txt"]]
        );
    }

    #[test]
    fn test_build_chunked_git_commands_splits_long_lists() {
        let long_path = "a/".repeat(2500) + "file.txt";
        let paths = vec![long_path.clone(), long_path.clone(), long_path.clone()];
        let cmds = build_chunked_git_commands(&["add", "--"], &paths);
        assert_eq!(cmds.len(), 3);
        for cmd in cmds {
            assert_eq!(cmd[0], "add");
            assert_eq!(cmd[1], "--");
            assert_eq!(cmd.len(), 3);
        }
    }

    #[test]
    fn test_matches_filter_checks_path_and_orig_path() {
        let renamed = FileChange {
            status_code: "R ".to_string(),
            path: "src/new_name.rs".to_string(),
            orig_path: Some("src/Old_Legacy.rs".to_string()),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        };
        assert!(matches_filter(&renamed, ""));
        assert!(matches_filter(&renamed, "NEW_NAME"));
        assert!(matches_filter(&renamed, "old_legacy"));
        assert!(!matches_filter(&renamed, "nonexistent"));
    }

    #[test]
    fn test_short_submodule_commit() {
        assert_eq!(
            short_submodule_commit(Some("a1b2c3d4e5f67890")),
            "a1b2c3d"
        );
        assert_eq!(short_submodule_commit(Some("abc")), "abc");
        assert_eq!(short_submodule_commit(None), "none");
    }

    #[test]
    fn test_build_resolve_commands_all_conflict_statuses() {
        let statuses = ["UU", "AA", "DD", "AU", "UA", "DU", "UD"];

        // Ours: DU / DD / UA -> git rm -f --; UU / AA / AU / UD -> git checkout --ours -- + git add --
        for st in statuses {
            let paths = vec!["conflict.txt".to_string()];
            let plan = build_resolve_plan(
                ResolveMode::Ours,
                &paths,
                |_| Some((st, false)),
                |_| true,
                |_| true,
                |_| false,
                |_, _| None,
                |_| None,
            );
            assert!(plan.resolved_submodules.is_empty());
            if matches!(st, "DU" | "DD" | "UA") {
                assert_eq!(
                    plan.commands,
                    vec![vec!["rm", "-f", "--", "conflict.txt"]],
                    "Ours failed for status {st}"
                );
            } else {
                assert_eq!(
                    plan.commands,
                    vec![
                        vec!["checkout", "--ours", "--", "conflict.txt"],
                        vec!["add", "--", "conflict.txt"],
                    ],
                    "Ours failed for status {st}"
                );
            }
        }

        // Theirs: UD / DD / AU -> git rm -f --; UU / AA / UA / DU -> git checkout --theirs -- + git add --
        for st in statuses {
            let paths = vec!["conflict.txt".to_string()];
            let plan = build_resolve_plan(
                ResolveMode::Theirs,
                &paths,
                |_| Some((st, false)),
                |_| true,
                |_| true,
                |_| false,
                |_, _| None,
                |_| None,
            );
            assert!(plan.resolved_submodules.is_empty());
            if matches!(st, "UD" | "DD" | "AU") {
                assert_eq!(
                    plan.commands,
                    vec![vec!["rm", "-f", "--", "conflict.txt"]],
                    "Theirs failed for status {st}"
                );
            } else {
                assert_eq!(
                    plan.commands,
                    vec![
                        vec!["checkout", "--theirs", "--", "conflict.txt"],
                        vec!["add", "--", "conflict.txt"],
                    ],
                    "Theirs failed for status {st}"
                );
            }
        }

        // Current: 存在するファイルは git add --、存在しないファイルは git rm -f --
        let paths = vec!["conflict.txt".to_string()];
        assert_eq!(
            build_resolve_plan(
                ResolveMode::Current,
                &paths,
                |_| Some(("UU", false)),
                |_| true,
                |_| true,
                |_| false,
                |_, _| None,
                |_| None,
            )
            .commands,
            vec![vec!["add", "--", "conflict.txt"]]
        );
        assert_eq!(
            build_resolve_plan(
                ResolveMode::Current,
                &paths,
                |_| Some(("DD", false)),
                |_| false,
                |_| false,
                |_| false,
                |_, _| None,
                |_| None,
            )
            .commands,
            vec![vec!["rm", "-f", "--", "conflict.txt"]]
        );
    }

    #[test]
    fn test_build_resolve_commands_current_mixed_existence() {
        let paths = vec![
            "exists.txt".to_string(),
            "deleted_dd.txt".to_string(),
            "also_exists.txt".to_string(),
            "manual_deleted.txt".to_string(),
        ];
        let plan = build_resolve_plan(
            ResolveMode::Current,
            &paths,
            |_| Some(("UU", false)),
            |p| matches!(p, "exists.txt" | "also_exists.txt"),
            |p| matches!(p, "exists.txt" | "also_exists.txt"),
            |_| false,
            |_, _| None,
            |_| None,
        );
        assert_eq!(
            plan.commands,
            vec![
                vec!["rm", "-f", "--", "deleted_dd.txt", "manual_deleted.txt"],
                vec!["add", "--", "exists.txt", "also_exists.txt"],
            ]
        );
    }

    #[test]
    fn test_build_resolve_plan_submodule_and_parse_stage() {
        let ls_u = b"160000 1111111111111111111111111111111111111111 1\tlibs/sub_extra\0\
                     160000 2222222222222222222222222222222222222222 2\tlibs/sub\0\
                     100644 3333333333333333333333333333333333333333 3\tlibs/sub\0";
        assert_eq!(
            parse_unmerged_stage_entry_z(ls_u, "libs/sub", 2),
            Some((
                "160000".to_string(),
                "2222222222222222222222222222222222222222".to_string()
            ))
        );
        assert_eq!(
            parse_unmerged_stage_entry_z(ls_u, "libs/sub", 3),
            Some((
                "100644".to_string(),
                "3333333333333333333333333333333333333333".to_string()
            ))
        );
        assert_eq!(parse_unmerged_stage_entry_z(ls_u, "libs/sub", 1), None);

        let mixed = vec!["libs/sub".to_string(), "src/main.rs".to_string()];
        let ours_plan = build_resolve_plan(
            ResolveMode::Ours,
            &mixed,
            |p| match p {
                "libs/sub" => Some(("UU", true)),
                _ => Some(("UU", false)),
            },
            |_| true,
            |_| true,
            |_| true,
            |p, stage| {
                (p == "libs/sub" && stage == 2).then(|| {
                    (
                        "160000".to_string(),
                        "2222222222222222222222222222222222222222".to_string(),
                    )
                })
            },
            |_| Some("1111111111111111111111111111111111111111".to_string()),
        );
        assert_eq!(
            ours_plan.commands,
            vec![
                vec![
                    "update-index",
                    "--cacheinfo=160000,2222222222222222222222222222222222222222,libs/sub",
                ],
                vec!["checkout", "--ours", "--", "src/main.rs"],
                vec!["add", "--", "src/main.rs"],
            ]
        );
        assert_eq!(ours_plan.resolved_submodules, vec!["libs/sub"]);

        // 型コンフリクト（採用側が通常ファイル 100644）では checkout + add へフォールバックする
        let type_conflict_plan = build_resolve_plan(
            ResolveMode::Theirs,
            &["libs/sub".to_string()],
            |_| Some(("UU", true)),
            |_| true,
            |_| true,
            |_| false,
            |_, _| {
                Some((
                    "100644".to_string(),
                    "3333333333333333333333333333333333333333".to_string(),
                ))
            },
            |_| None,
        );
        assert_eq!(
            type_conflict_plan.commands,
            vec![
                vec!["checkout", "--theirs", "--", "libs/sub"],
                vec!["add", "--", "libs/sub"],
            ]
        );
        assert!(type_conflict_plan.resolved_submodules.is_empty());

        // すでにサブモジュール実体の HEAD が選択コミットと一致している場合はモーダル案内を抑止
        let already_synced_plan = build_resolve_plan(
            ResolveMode::Ours,
            &["libs/sub".to_string()],
            |_| Some(("UU", true)),
            |_| true,
            |_| true,
            |_| true,
            |_, _| {
                Some((
                    "160000".to_string(),
                    "2222222222222222222222222222222222222222".to_string(),
                ))
            },
            |_| Some("2222222222222222222222222222222222222222".to_string()),
        );
        assert_eq!(already_synced_plan.commands.len(), 1);
        assert!(already_synced_plan.resolved_submodules.is_empty());

        let del_plan = build_resolve_plan(
            ResolveMode::Ours,
            &["libs/sub".to_string()],
            |_| Some(("DU", true)),
            |_| false,
            |_| false,
            |_| false,
            |_, _| None,
            |_| None,
        );
        assert_eq!(del_plan.commands, vec![vec!["rm", "-f", "--", "libs/sub"]]);
        assert!(del_plan.resolved_submodules.is_empty());

        // Resolve Current: path_exists がディレクトリに対して false でも submod_dir_exists が true なら rm -f せず未初期化として扱う
        let cur_paths = vec![
            "sub_init".to_string(),
            "sub_uninit_dir".to_string(),
            "sub_deleted".to_string(),
        ];
        let cur_plan = build_resolve_plan(
            ResolveMode::Current,
            &cur_paths,
            |_| Some(("UU", true)),
            |_| false,
            |p| p != "sub_deleted",
            |p| p == "sub_init",
            |_, _| None,
            |_| None,
        );
        assert_eq!(
            cur_plan.commands,
            vec![
                vec!["rm", "-f", "--", "sub_deleted"],
                vec!["add", "--", "sub_init"],
            ]
        );
        assert_eq!(cur_plan.uninitialized_submodules, vec!["sub_uninit_dir"]);
        assert!(cur_plan.resolved_submodules.is_empty());
    }

    #[test]
    fn test_expand_unstage_paths_includes_orig_path_and_dedups() {
        let staged = [
            FileChange {
                path: "src/new_name.rs".to_string(),
                orig_path: Some("src/old_name.rs".to_string()),
                status_code: "R ".to_string(),
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            },
            FileChange {
                path: "src/copied.rs".to_string(),
                orig_path: Some("src/copy_src.rs".to_string()),
                status_code: "C ".to_string(),
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            },
            FileChange {
                path: "src/modified.rs".to_string(),
                orig_path: None,
                status_code: "M ".to_string(),
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            },
        ];
        let selected = vec![
            "src/new_name.rs".to_string(),
            "src/copied.rs".to_string(),
            "src/modified.rs".to_string(),
            "src/old_name.rs".to_string(),
            "src/modified.rs".to_string(),
        ];
        let expanded = expand_unstage_paths(&selected, |p| staged.iter().find(|f| f.path == p));
        assert_eq!(
            expanded,
            vec![
                "src/new_name.rs",
                "src/old_name.rs",
                "src/copied.rs",
                "src/modified.rs"
            ]
        );
    }

    #[test]
    fn test_is_non_text_merge_conflict() {
        let make_fc = |status_code: &str, is_submodule: bool| FileChange {
            path: "p".to_string(),
            orig_path: None,
            status_code: status_code.to_string(),
            is_untracked: false,
            is_submodule,
            submodule_summary: None,
        };

        assert!(!is_non_text_merge_conflict(&make_fc("UU", false)));
        assert!(!is_non_text_merge_conflict(&make_fc("AA", false)));
        assert!(is_non_text_merge_conflict(&make_fc("UU", true)));
        for st in ["DU", "UD", "DD", "AU", "UA"] {
            assert!(is_non_text_merge_conflict(&make_fc(st, false)));
        }
    }

    #[test]
    fn test_split_file_dir_and_name() {
        assert_eq!(split_file_dir_and_name("Cargo.toml"), (None, "Cargo.toml"));
        assert_eq!(split_file_dir_and_name("target/"), (None, "target/"));
        assert_eq!(
            split_file_dir_and_name("crates/crustgit/src/views/changes.rs"),
            (Some("crates/crustgit/src/views/"), "changes.rs")
        );
        assert_eq!(
            split_file_dir_and_name("crates/sub/"),
            (Some("crates/"), "sub/")
        );
    }

    #[test]
    fn test_format_continuous_path_parts_prioritizes_filename() {
        // ルート直下ファイル
        assert_eq!(
            format_continuous_path_parts("Cargo.toml", 40),
            (None, Cow::Borrowed("Cargo.toml"))
        );
        // 収まるパスは省略なし（ゼロアロケーション）
        assert_eq!(
            format_continuous_path_parts("src/views/changes.rs", 40),
            (Some(Cow::Borrowed("src/views/")), Cow::Borrowed("changes.rs"))
        );
        // 収まらない場合はファイル名を残して親ディレクトリのみ中央省略
        let (dir_opt, name) = format_continuous_path_parts(
            "target/release/build/very-long-crate-name-0123456789/out/lib-adler2.json",
            40,
        );
        assert_eq!(name.as_ref(), "lib-adler2.json");
        let dir = dir_opt.unwrap();
        assert!(dir.contains("..."));
        assert_eq!(dir.chars().count() + name.chars().count(), 40);
    }

    #[test]
    fn test_cross_section_selection_prohibited() {
        let make_fc = |p: &str| FileChange {
            path: p.to_string(),
            orig_path: None,
            status_code: "M".to_string(),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        };
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot {
                staged: vec![make_fc("a.rs"), make_fc("b.rs")],
                unstaged: vec![make_fc("c.rs"), make_fc("d.rs")],
                ..Default::default()
            },
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        // 1. Staged で a.rs を選択
        let _ = app.update(Message::RowClicked {
            section: ContextSection::Staged,
            index: 0,
        });
        assert_eq!(app.selected_section, Some(ContextSection::Staged));
        assert_eq!(app.selected_paths.len(), 1);
        assert!(app.selected_paths.contains("a.rs"));

        // 2. Ctrl+クリックで他セクション (Unstaged: c.rs) をクリックしても Staged の選択は破棄される
        app.modifiers = Modifiers::CTRL;
        let _ = app.update(Message::RowClicked {
            section: ContextSection::Unstaged,
            index: 0,
        });
        assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
        assert_eq!(app.selected_paths.len(), 1);
        assert!(app.selected_paths.contains("c.rs"));
        assert_eq!(
            app.last_selected_path,
            Some((ContextSection::Unstaged, "c.rs".to_string()))
        );

        // 3. Ctrl+Shift+クリックで他セクション (Staged: b.rs) をクリックしても Unstaged の選択は破棄され、b.rs のみ選択される
        app.modifiers = Modifiers::CTRL | Modifiers::SHIFT;
        let _ = app.update(Message::RowClicked {
            section: ContextSection::Staged,
            index: 1,
        });
        assert_eq!(app.selected_section, Some(ContextSection::Staged));
        assert_eq!(app.selected_paths.len(), 1);
        assert!(app.selected_paths.contains("b.rs"));
        assert_eq!(
            app.last_selected_path,
            Some((ContextSection::Staged, "b.rs".to_string()))
        );

        // 4. 同一セクション内での Shift+クリックは範囲選択になる
        app.modifiers = Modifiers::SHIFT;
        let _ = app.update(Message::RowClicked {
            section: ContextSection::Staged,
            index: 0,
        });
        assert_eq!(app.selected_section, Some(ContextSection::Staged));
        assert_eq!(app.selected_paths.len(), 2);
        assert!(app.selected_paths.contains("a.rs"));
        assert!(app.selected_paths.contains("b.rs"));

        // 5. 他セクションを右クリックしたら Staged の選択は破棄される
        app.modifiers = Modifiers::empty();
        let _ = app.update(Message::RowRightClicked {
            section: ContextSection::Unstaged,
            index: 1,
        });
        assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
        assert_eq!(app.selected_paths.len(), 1);
        assert!(app.selected_paths.contains("d.rs"));
    }

    #[test]
    fn test_special_status_guards_amend_and_rebasing_commit() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: "msg".to_string(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: true,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        // 1. SnapshotLoaded で特殊状態になった場合、amend が false にリセットされること
        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot {
                special_status: Some(SpecialStatus::Merging),
                ..Default::default()
            }),
        });
        assert!(!app.amend);

        // 2. 特殊状態中は ToggleAmend(true) が無視されること
        let _ = app.update(Message::ToggleAmend(true));
        assert!(!app.amend);

        // 3. Rebasing 中は Message::Commit が早期 return し busy にもエラーにもならないこと
        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot {
                special_status: Some(SpecialStatus::Rebasing),
                ..Default::default()
            }),
        });
        let _ = app.update(Message::Commit { push_after: false });
        assert!(!app.busy);
        assert!(app.active_modal.is_none());
    }

    #[test]
    fn test_split_and_join_commit_message() {
        // 1. 単一行のみ
        assert_eq!(
            split_commit_message("fix: bug"),
            ("fix: bug".to_string(), String::new())
        );

        // 2. 標準形式（2行目が空行、3行目以降がボディ）
        let merge_msg = "Merge branch 'feature/login' into main\n\n# Conflicts:\n#\tsrc/config.rs";
        assert_eq!(
            split_commit_message(merge_msg),
            (
                "Merge branch 'feature/login' into main".to_string(),
                "# Conflicts:\n#\tsrc/config.rs".to_string()
            )
        );

        // 3. 2行目が空でない場合でも2行目を落とさずボディへ格納
        let no_blank = "feat: title\nline 2\nline 3";
        assert_eq!(
            split_commit_message(no_blank),
            ("feat: title".to_string(), "line 2\nline 3".to_string())
        );

        // 4. CRLF 正規化と末尾空行のみの場合
        assert_eq!(
            split_commit_message("title\r\n   \r\n"),
            ("title".to_string(), String::new())
        );

        // 5. join_commit_message
        assert_eq!(join_commit_message("  feat: a  ", "   \n"), "feat: a");
        assert_eq!(
            join_commit_message("feat: a", "body line 1\nbody line 2\n"),
            "feat: a\n\nbody line 1\nbody line 2"
        );
    }

    #[test]
    fn test_amend_overwrite_confirm_modal_flow() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: "existing title".to_string(),
            commit_body: text_editor::Content::with_text("existing body"),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        // No 選択時は既存メッセージを保持したままモーダルを閉じる
        app.active_modal = Some(ActiveModal::AmendOverwriteConfirm(
            "prev title\n\nprev body".to_string(),
        ));
        let _ = app.update(Message::CancelAmendOverwrite);
        assert!(app.active_modal.is_none());
        assert_eq!(app.commit_title, "existing title");
        assert_eq!(app.commit_body.text().trim_end(), "existing body");

        // Yes 選択時は既存メッセージをクリアして直前コミットメッセージで上書きする
        app.active_modal = Some(ActiveModal::AmendOverwriteConfirm(
            "prev title\n\nprev body".to_string(),
        ));
        let _ = app.update(Message::ConfirmAmendOverwrite);
        assert!(app.active_modal.is_none());
        assert_eq!(app.commit_title, "prev title");
        assert_eq!(app.commit_body.text().trim_end(), "prev body");
    }

    #[test]
    fn test_commit_title_sanitizes_newlines_and_window_resize_clamps_footer_height() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 400.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 400.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        // タイトル欄への改行混入は単一の半角スペースへ正規化される
        let _ = app.update(Message::CommitTitleChanged(
            "feat: line1\r\nline2\nline3\rline4".to_string(),
        ));
        assert_eq!(app.commit_title, "feat: line1 line2 line3 line4");

        // ウィンドウ縮小時に footer_height が (size.height - 180.0).max(128.0) に再クランプされる
        let _ = app.update(Message::WindowResized(iced::Size::new(800.0, 400.0)));
        assert_eq!(app.window_size, iced::Size::new(800.0, 400.0));
        assert_eq!(app.footer_height, 220.0);

        // 極端に小さいウィンドウでも最小値 128.0 を下回らない
        let _ = app.update(Message::WindowResized(iced::Size::new(800.0, 200.0)));
        assert_eq!(app.footer_height, 128.0);
    }

    #[test]
    fn test_merging_allows_commit_with_empty_staged() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot {
                special_status: Some(SpecialStatus::Merging),
                ..Default::default()
            },
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: "Merge branch 'feat'".to_string(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: true,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        let _ = app.update(Message::Commit { push_after: false });
        assert!(app.active_modal.is_none());
        assert!(app.busy);
        assert_eq!(
            app.pending_commit_message.as_deref(),
            Some("Merge branch 'feat'")
        );
    }

    #[test]
    fn test_git_op_finished_error_triggers_refresh_and_sets_modal() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: true,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: Some("msg".to_string()),
            pending_resolved_submodules: vec!["sub".to_string()],
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        let _ = app.update(Message::GitOpFinished {
            result: Err("git checkout failed".to_string()),
            launch_push_after: false,
        });
        assert!(!app.busy);
        assert!(app.loading);
        assert!(app.pending_commit_message.is_none());
        assert!(app.pending_resolved_submodules.is_empty());
        assert!(matches!(
            app.active_modal,
            Some(ActiveModal::Error(ref e)) if e == "git checkout failed"
        ));
    }

    #[test]
    fn test_file_has_conflict_markers_and_resolve_current_confirm_modal() {
        let dir = std::env::temp_dir().join(format!(
            "crustgit_test_conflict_markers_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let marked = dir.join("marked.txt");
        let clean = dir.join("clean.txt");
        let binary = dir.join("bin.dat");
        let utf16 = dir.join("utf16.txt");

        fs::write(&marked, "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\nb\n").unwrap();
        fs::write(&clean, "a\nresolved\nb\n").unwrap();
        fs::write(&binary, b"\x00\x01<<<<<<< HEAD\n").unwrap();
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for unit in "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\n".encode_utf16() {
            utf16_bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&utf16, utf16_bytes).unwrap();

        assert!(file_has_conflict_markers(&marked));
        assert!(!file_has_conflict_markers(&clean));
        assert!(!file_has_conflict_markers(&binary));
        assert!(file_has_conflict_markers(&utf16));

        let mut app = ChangesApp {
            working_dir: dir.clone(),
            working_dir_display: dir.to_string_lossy().to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot {
                unmerged: vec![
                    FileChange {
                        status_code: "UU".to_string(),
                        path: "marked.txt".to_string(),
                        orig_path: None,
                        is_untracked: false,
                        is_submodule: false,
                        submodule_summary: None,
                    },
                    FileChange {
                        status_code: "UU".to_string(),
                        path: "clean.txt".to_string(),
                        orig_path: None,
                        is_untracked: false,
                        is_submodule: false,
                        submodule_summary: None,
                    },
                ],
                ..Default::default()
            },
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        let _ = app.update(Message::MenuResolve {
            mode: ResolveMode::Current,
            paths: vec!["marked.txt".to_string(), "clean.txt".to_string()],
        });
        assert!(!app.busy);
        match &app.active_modal {
            Some(ActiveModal::ResolveCurrentMarkersConfirm { paths, marked_paths }) => {
                assert_eq!(paths, &vec!["marked.txt".to_string(), "clean.txt".to_string()]);
                assert_eq!(marked_paths, &vec!["marked.txt".to_string()]);
            }
            other => panic!("Expected ResolveCurrentMarkersConfirm, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_continue_special_state_rejects_empty_title_for_merging() {
        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot {
                special_status: Some(SpecialStatus::Merging),
                ..Default::default()
            },
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: true,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        let _ = app.update(Message::ContinueSpecialState);
        assert!(!app.busy);
        assert!(matches!(app.active_modal, Some(ActiveModal::Error(_))));
    }

    #[test]
    fn test_status_code_color_trims_and_covers_all_conflicts() {
        let theme = crate::theme::current_resolved_theme();
        let mod_color = crate::theme::color(theme, crate::theme::ColorKey::GitModified);
        let conflict_color = crate::theme::color(theme, crate::theme::ColorKey::GitConflict);
        assert_eq!(status_code_color("M "), mod_color);
        assert_eq!(status_code_color(" M"), mod_color);
        assert_eq!(status_code_color("T "), mod_color);
        for code in ["UU", "AA", "DD", "AU", "UA", "DU", "UD"] {
            assert_eq!(status_code_color(code), conflict_color);
        }
    }

    #[test]
    fn test_prune_selection_to_snapshot_and_submodule_helpers() {
        let dirty_only_sub = FileChange {
            status_code: " M".to_string(),
            path: "libs/sub".to_string(),
            orig_path: None,
            is_untracked: false,
            is_submodule: true,
            submodule_summary: Some(crate::views::changes_data::SubmoduleSummary {
                old_commit: Some("1111111".to_string()),
                new_commit: Some("1111111".to_string()),
                has_modified_content: true,
                has_untracked_content: false,
            }),
        };
        assert!(is_dirty_only_submodule(&dirty_only_sub));
        assert!(is_unstaged_revertable(&dirty_only_sub));

        let mut app = ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: Some(ContextSection::Unstaged),
            selected_paths: HashSet::from(["a.rs".to_string(), "b.rs".to_string()]),
            last_selected_path: Some((ContextSection::Unstaged, "b.rs".to_string())),
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        };

        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot {
                unstaged: vec![FileChange {
                    status_code: " M".to_string(),
                    path: "a.rs".to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: false,
                    submodule_summary: None,
                }],
                ..Default::default()
            }),
        });
        assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
        assert_eq!(app.selected_paths, HashSet::from(["a.rs".to_string()]));
        assert_eq!(app.last_selected_path, None);
    }

    fn make_test_app_for_tabs() -> ChangesApp {
        ChangesApp {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            snapshot: ChangesSnapshot::default(),
            loading: false,
            busy: false,
            request_id: 1,
            active_tab: ActiveTab::StagedUnstaged,
            had_unmerged: false,
            ignored_loaded: false,
            ignored_fetched: false,
            filter_text: String::new(),
            filtered_unmerged_count: 0,
            filtered_staged_count: 0,
            filtered_unstaged_count: 0,
            filtered_ignored_count: 0,
            has_stageable_unstaged: false,
            collapsed_staged: false,
            collapsed_unstaged: false,
            scroll_offset_y: 0.0,
            unmerged_scroll_offset: 0.0,
            changes_scroll_offset: 0.0,
            ignored_scroll_offset: 0.0,
            viewport_height: 600.0,
            list_scroll_id: Id::unique(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
            selected_section: None,
            selected_paths: HashSet::new(),
            last_selected_path: None,
            modifiers: Modifiers::empty(),
            last_click: None,
            commit_title: String::new(),
            commit_body: text_editor::Content::new(),
            footer_height: 180.0,
            dragging_editor_splitter: false,
            drag_start_y: 0.0,
            drag_start_height: 180.0,
            preset_applied_for_special: false,
            pending_commit_message: None,
            pending_resolved_submodules: Vec::new(),
            amend: false,
            new_branch: false,
            new_branch_name: String::new(),
            context_menu: None,
            active_modal: None,
            settings: AppSettings::default(),
        }
    }

    fn make_test_fc(status_code: &str, path: &str) -> FileChange {
        FileChange {
            status_code: status_code.to_string(),
            path: path.to_string(),
            orig_path: None,
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        }
    }

    #[test]
    fn test_auto_switch_unmerged_tab_on_snapshot_transitions() {
        let mut app = make_test_app_for_tabs();
        assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
        assert!(!app.had_unmerged);

        // 0 -> 1+: 自動で Unmerged タブへ切り替わる
        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot {
                unmerged: vec![make_test_fc("UU", "conflict.rs")],
                ..Default::default()
            }),
        });
        assert_eq!(app.active_tab, ActiveTab::Unmerged);
        assert!(app.had_unmerged);

        // コンフリクト継続中に手動で StagedUnstaged へ切り替え、再読み込みしても強制戻しされない
        let _ = app.update(Message::SwitchTab(ActiveTab::StagedUnstaged));
        assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot {
                unmerged: vec![make_test_fc("UU", "conflict.rs")],
                ..Default::default()
            }),
        });
        assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
        assert!(app.had_unmerged);

        // 再度 Unmerged タブへ戻してから 1+ -> 0 に遷移すると StagedUnstaged へ自動復帰する
        let _ = app.update(Message::SwitchTab(ActiveTab::Unmerged));
        assert_eq!(app.active_tab, ActiveTab::Unmerged);
        let _ = app.update(Message::SnapshotLoaded {
            request_id: 1,
            result: Ok(ChangesSnapshot::default()),
        });
        assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
        assert!(!app.had_unmerged);
    }

    #[test]
    fn test_switch_tab_ignored_loads_clears_selection_and_preserves_scroll() {
        let mut app = make_test_app_for_tabs();
        app.scroll_offset_y = 120.0;
        app.selected_section = Some(ContextSection::Staged);
        app.selected_paths = HashSet::from(["a.rs".to_string()]);
        app.last_selected_path = Some((ContextSection::Staged, "a.rs".to_string()));
        app.context_menu = Some(ContextMenuState {
            position: Point::ORIGIN,
            section: ContextSection::Staged,
            paths: vec!["a.rs".to_string()],
            can_diff: true,
            can_merge: false,
        });

        assert_eq!(app.ignored_tab_label(), "Ignored (-)");
        let _ = app.update(Message::SwitchTab(ActiveTab::Ignored));
        assert_eq!(app.active_tab, ActiveTab::Ignored);
        assert!(app.ignored_loaded);
        assert!(!app.ignored_fetched);
        assert_eq!(app.ignored_tab_label(), "Ignored (...)");
        assert!(app.selected_section.is_none());
        assert!(app.selected_paths.is_empty());
        assert!(app.last_selected_path.is_none());
        assert!(app.context_menu.is_none());
        assert_eq!(app.changes_scroll_offset, 120.0);
        assert_eq!(app.scroll_offset_y, 0.0);

        // スナップショット読み込み完了後は Ignored (N) 表記になる
        let req_id = app.request_id;
        let _ = app.update(Message::SnapshotLoaded {
            request_id: req_id,
            result: Ok(ChangesSnapshot {
                ignored: vec![make_test_fc("!!", "target/")],
                ..Default::default()
            }),
        });
        assert!(app.ignored_fetched);
        assert_eq!(app.ignored_tab_label(), "Ignored (1)");

        // Ignored タブでスクロール後に StagedUnstaged へ戻すと元のスクロール位置が復元される
        app.scroll_offset_y = 48.0;
        let _ = app.update(Message::SwitchTab(ActiveTab::StagedUnstaged));
        assert_eq!(app.ignored_scroll_offset, 48.0);
        assert_eq!(app.scroll_offset_y, 120.0);

        // 再度 Ignored へ切り替えると Ignored タブのスクロール位置が復元される
        let _ = app.update(Message::SwitchTab(ActiveTab::Ignored));
        assert_eq!(app.scroll_offset_y, 48.0);
    }

    #[test]
    fn test_cached_rows_per_active_tab() {
        let mut app = make_test_app_for_tabs();
        app.snapshot = ChangesSnapshot {
            unmerged: vec![make_test_fc("UU", "conflict.rs")],
            staged: vec![make_test_fc("M ", "staged.rs")],
            unstaged: vec![make_test_fc(" M", "unstaged.rs")],
            ignored: vec![make_test_fc("!!", "target/")],
            ..Default::default()
        };

        // Unmerged タブ: Unmerged のファイル行のみ（見出し行なし）
        app.active_tab = ActiveTab::Unmerged;
        app.rebuild_cached_rows();
        assert_eq!(app.cached_rows.len(), 1);
        assert!(matches!(
            app.cached_rows[0],
            CachedRow::File {
                section: ContextSection::Unmerged,
                index: 0,
                is_even: true
            }
        ));

        // StagedUnstaged タブ: Staged / Unstaged の見出し行 + ファイル行のみ
        app.active_tab = ActiveTab::StagedUnstaged;
        app.rebuild_cached_rows();
        assert_eq!(app.cached_rows.len(), 4);
        assert!(matches!(
            app.cached_rows[0],
            CachedRow::Header {
                section: ContextSection::Staged,
                ..
            }
        ));
        assert!(matches!(
            app.cached_rows[1],
            CachedRow::File {
                section: ContextSection::Staged,
                ..
            }
        ));
        assert!(matches!(
            app.cached_rows[2],
            CachedRow::Header {
                section: ContextSection::Unstaged,
                ..
            }
        ));
        assert!(matches!(
            app.cached_rows[3],
            CachedRow::File {
                section: ContextSection::Unstaged,
                ..
            }
        ));

        // Ignored タブ: Ignored のファイル行のみ（見出し行なし）
        app.active_tab = ActiveTab::Ignored;
        app.rebuild_cached_rows();
        assert_eq!(app.cached_rows.len(), 1);
        assert!(matches!(
            app.cached_rows[0],
            CachedRow::File {
                section: ContextSection::Ignored,
                index: 0,
                is_even: true
            }
        ));
    }

    #[test]
    fn test_filter_no_match_renders_empty_state_without_panic() {
        let mut app = make_test_app_for_tabs();
        app.ignored_loaded = true;
        app.ignored_fetched = true;
        app.snapshot = ChangesSnapshot {
            unmerged: vec![make_test_fc("UU", "conflict.rs")],
            staged: vec![make_test_fc("M ", "staged.rs")],
            unstaged: vec![make_test_fc(" M", "unstaged.rs")],
            ignored: vec![make_test_fc("!!", "target/")],
            ..Default::default()
        };

        // Ignored タブで一致しないフィルタを入力すると cached_rows が空になり、描画がパニックしない
        app.active_tab = ActiveTab::Ignored;
        let _ = app.update(Message::FilterChanged("no_such_file_xyz".to_string()));
        assert!(app.cached_rows.is_empty());
        assert_eq!(app.filtered_unmerged_count, 0);
        assert_eq!(app.filtered_staged_count, 0);
        assert_eq!(app.filtered_unstaged_count, 0);
        assert_eq!(app.filtered_ignored_count, 0);
        let _ = app.view_file_list();
        let _ = app.view();

        // Unmerged タブでも cached_rows が空になり、描画がパニックしない
        let _ = app.update(Message::SwitchTab(ActiveTab::Unmerged));
        assert!(app.cached_rows.is_empty());
        let _ = app.view_file_list();
        let _ = app.view();
    }
}


