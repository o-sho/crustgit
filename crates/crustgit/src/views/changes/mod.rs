//! Changes（コミット＆変更ファイル管理）画面 UI モジュール（Iced 0.13 Elm アーキテクチャ）。
//!
//! ステージ/アンステージ/競合ファイル一覧、コミットメッセージ入力、
//! コンテキストメニュー（Diff, Log, Stage, Unstage, Revert, Delete等）を統合画面として描画します。

mod context_menu;
mod data;
mod external;
mod modals;
mod resolve;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::HashSet;
use std::path::PathBuf;

use iced::keyboard::Modifiers;
use iced::widget::{Id, scrollable, text_editor};
use iced::{Point, Task};

use crate::git::repo::GitRepo;
use crate::git::status::SpecialStatus;
use crate::i18n::Lang;
use crate::settings::AppSettings;

use data::{ChangesSnapshot, FileChange, load_changes_snapshot};
use update::is_unstaged_revertable;

/// 仮想スクロール用のデータ行高さ（px）。
pub(super) const ROW_HEIGHT: f32 = 24.0;
/// 仮想スクロール用のセクション見出し行高さ（本体 `22px` + 下マージン `6px` 込み、px）。
pub(super) const HEADER_ROW_HEIGHT: f32 = 28.0;
/// 2 つ目以降のセクション見出しの上マージン（直上のアイテム行との余白、px）。
pub(super) const HEADER_TOP_MARGIN: f32 = 10.0;
/// ファイルリスト上下の内側余白（px、スクロールクリップ境界を外枠と一致させるため内側に配置）。
pub(super) const LIST_VERTICAL_PADDING: f32 = 6.0;

/// Changes 画面のデフォルトウィンドウ幅。
pub const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Changes 画面のデフォルトウィンドウ高さ。
pub const DEFAULT_WINDOW_HEIGHT: f32 = 650.0;
/// Changes 画面の最小ウィンドウ幅。
pub const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Changes 画面の最小ウィンドウ高さ。
pub const MIN_WINDOW_HEIGHT: f32 = 450.0;

/// 削除確認ダイアログの削除種別。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DeleteKind {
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
pub(super) struct DeleteConfirmState {
    pub paths: Vec<String>,
    pub kind: DeleteKind,
}

/// 画面内モーダル種別。
#[derive(Debug, Clone)]
pub(super) enum ActiveModal {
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
    CreateStash(crate::views::components::create_stash::CreateStashState),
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
pub(super) enum CachedRow {
    Header {
        section: ContextSection,
        title: &'static str,
        count: usize,
        total_count: usize,
        collapsed: bool,
        has_top_margin: bool,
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
pub(super) struct ContextMenuState {
    position: Point,
    section: ContextSection,
    paths: Vec<String>,
    can_diff: bool,
    can_merge: bool,
}

/// `ChangesApp` の Elm メッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// スナップショット読み込み要求。
    Refresh,
    /// スナップショット読み込み完了。
    SnapshotLoaded {
        request_id: u64,
        result: Box<Result<ChangesSnapshot, String>>,
    },
    /// Git コマンド列完了。
    GitOpFinished {
        result: Result<(), String>,
        launch_push_after: bool,
    },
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
    Commit {
        push_after: bool,
    },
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
    CreateStash(crate::views::components::create_stash::CreateStashMsg),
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
    /// ウィンドウの閉じるボタン押下（Git 操作実行中はクローズをブロック）。
    WindowCloseRequested(iced::window::Id),
    /// `Escape` キー押下（モーダル → コンテキストメニューの順に 1 段階閉じる）。
    EscapePressed,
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
    pub(super) working_dir: PathBuf,
    /// ヘッダー表示用の作業ディレクトリ文字列（キャッシュ）。
    pub(super) working_dir_display: String,
    /// 現在のウィンドウサイズ（スプリッター高さ上限の計算用）。
    pub(super) window_size: iced::Size,
    /// 最新の Git 変更スナップショット。
    snapshot: ChangesSnapshot,
    /// スナップショット読み込み中フラグ。
    pub(super) loading: bool,
    /// Git 操作コマンド実行中フラグ。
    pub(super) busy: bool,
    /// 非同期スナップショット読み込みの世代 ID（古い結果の破棄用）。
    pub(super) request_id: u64,

    // --- ファイル一覧・フィルタ・仮想スクロール関連 ---
    pub(super) active_tab: ActiveTab,
    pub(super) had_unmerged: bool,
    pub(super) ignored_loaded: bool,
    pub(super) ignored_fetched: bool,
    pub(super) filter_text: String,
    pub(super) filtered_unmerged_count: usize,
    pub(super) filtered_staged_count: usize,
    pub(super) filtered_unstaged_count: usize,
    pub(super) filtered_ignored_count: usize,
    pub(super) has_stageable_unstaged: bool,
    pub(super) collapsed_staged: bool,
    pub(super) collapsed_unstaged: bool,
    pub(super) scroll_offset_y: f32,
    pub(super) unmerged_scroll_offset: f32,
    pub(super) changes_scroll_offset: f32,
    pub(super) ignored_scroll_offset: f32,
    pub(super) viewport_height: f32,
    pub(super) unmerged_scroll_id: Id,
    pub(super) changes_scroll_id: Id,
    pub(super) ignored_scroll_id: Id,
    /// 仮想スクロール用にフラット化した表示行キャッシュ。
    pub(super) cached_rows: Vec<CachedRow>,
    /// 仮想スクロール用の累積 Y 座標配列（長さ `cached_rows.len() + 1`）。
    pub(super) row_offsets: Vec<f32>,
    /// 直近の `trigger_refresh()` 実行時刻（`WindowFocused` デバウンス用）。
    pub(super) last_refresh_at: Option<std::time::Instant>,

    // --- 選択・マウス・キーボード状態 ---
    pub(super) selected_section: Option<ContextSection>,
    pub(super) selected_paths: HashSet<String>,
    pub(super) last_selected_path: Option<(ContextSection, String)>,
    pub(super) modifiers: Modifiers,
    /// ダブルクリック判定用の直前クリック情報（セクション, パス, 時刻）。
    pub(super) last_click: Option<(ContextSection, String, std::time::Instant)>,

    // --- コミットメッセージ・スプリッター・オプション ---
    pub(super) commit_title: String,
    pub(super) commit_body: text_editor::Content,
    pub(super) footer_height: f32,
    pub(super) dragging_editor_splitter: bool,
    pub(super) drag_start_y: f32,
    pub(super) drag_start_height: f32,
    /// 特殊状態（Merge/Rebase等）のデフォルトメッセージ適用済みフラグ。
    pub(super) preset_applied_for_special: bool,
    /// コミット成功後に履歴へ保存するための保留メッセージ。
    pub(super) pending_commit_message: Option<String>,
    /// コンフリクト解消成功後に同期案内モーダルを表示するサブモジュールパス一覧。
    pub(super) pending_resolved_submodules: Vec<String>,
    pub(super) amend: bool,
    pub(super) new_branch: bool,
    pub(super) new_branch_name: String,

    // --- オーバーレイ・設定 ---
    context_menu: Option<ContextMenuState>,
    pub(super) active_modal: Option<ActiveModal>,
    pub(super) settings: AppSettings,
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
            unmerged_scroll_id: Id::unique(),
            changes_scroll_id: Id::unique(),
            ignored_scroll_id: Id::unique(),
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
    pub(super) fn lang(&self) -> Lang {
        self.settings.language
    }

    /// 現在のアクティブタブに対応するスクロールウィジェット ID を返します。
    pub(super) fn current_scroll_id(&self) -> Id {
        match self.active_tab {
            ActiveTab::Unmerged => self.unmerged_scroll_id.clone(),
            ActiveTab::StagedUnstaged => self.changes_scroll_id.clone(),
            ActiveTab::Ignored => self.ignored_scroll_id.clone(),
        }
    }

    /// 現在の表示キャッシュ行の総高さ（px）を返します。
    pub(super) fn total_cached_height(&self) -> f32 {
        match self.active_tab {
            ActiveTab::StagedUnstaged => self.row_offsets.last().copied().unwrap_or(0.0),
            ActiveTab::Unmerged | ActiveTab::Ignored => self.cached_rows.len() as f32 * ROW_HEIGHT,
        }
    }

    /// 現在の `scroll_offset_y` を有効範囲 `[0.0, max_y]` にクランプし、必要なら `scroll_to` を発行します。
    pub(super) fn clamp_scroll_offset(&mut self) -> Task<Message> {
        let max_y = (self.total_cached_height() + LIST_VERTICAL_PADDING * 2.0
            - self.viewport_height.max(100.0))
        .max(0.0);
        let clamped = self.scroll_offset_y.clamp(0.0, max_y);
        let needs_scroll_to = (self.scroll_offset_y - clamped).abs() >= 0.5;
        self.scroll_offset_y = clamped;
        if needs_scroll_to {
            iced::widget::operation::scroll_to(
                self.current_scroll_id(),
                iced::widget::operation::AbsoluteOffset { x: 0.0, y: clamped },
            )
        } else {
            Task::none()
        }
    }

    /// スナップショットの非同期再読み込みを開始します。
    pub(super) fn trigger_refresh(&mut self) -> Task<Message> {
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
                result: Box::new(result),
            },
        )
    }

    /// 指定された Git コマンド列を非同期で順次実行します。
    pub(super) fn spawn_git_commands(
        &mut self,
        commands: Vec<Vec<String>>,
        launch_push_after: bool,
    ) -> Task<Message> {
        self.busy = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move { GitRepo::new(&dir).run_sequence(&commands) },
            move |result| Message::GitOpFinished {
                result,
                launch_push_after,
            },
        )
    }

    /// 指定セクション内で現在のフィルタ条件に一致するファイルパス一覧を返します。
    pub(super) fn visible_paths_for_section(&self, section: ContextSection) -> Vec<String> {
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
    pub(super) fn find_file(&self, section: ContextSection, path: &str) -> Option<&FileChange> {
        let list = match section {
            ContextSection::Unmerged => &self.snapshot.unmerged,
            ContextSection::Staged => &self.snapshot.staged,
            ContextSection::Unstaged => &self.snapshot.unstaged,
            ContextSection::Ignored => &self.snapshot.ignored,
        };
        list.iter().find(|f| f.path == path)
    }

    /// コミットタイトル・ボディ双方が未入力（空白のみ含む）かどうかを返します。
    pub(super) fn is_commit_message_empty(&self) -> bool {
        self.commit_title.trim().is_empty() && self.commit_body.text().trim().is_empty()
    }

    /// コミットメッセージ全文をタイトル・ボディに分割して入力欄へ反映します。
    pub(super) fn set_commit_message_fields(&mut self, msg: &str) {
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
    pub(super) fn clear_commit_message_fields(&mut self) {
        self.commit_title.clear();
        self.commit_body = text_editor::Content::new();
    }

    /// スナップショット更新後、現在のセクションに存在しない選択パスを除去します。
    pub(super) fn prune_selection_to_snapshot(&mut self) {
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
    pub(super) fn partition_revert_paths(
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

/// フィルタ文字列がファイルパスまたはリネーム元パスに（ASCII 大文字・小文字非区別で）一致するか判定します。
fn matches_filter(fc: &FileChange, filter: &str) -> bool {
    contains_ascii_case_insensitive(&fc.path, filter)
        || fc
            .orig_path
            .as_deref()
            .is_some_and(|orig| contains_ascii_case_insensitive(orig, filter))
}

/// ASCII 大文字・小文字を区別せずに `haystack` が `needle` を含むか判定します。
pub(super) fn contains_ascii_case_insensitive(haystack: &str, needle: &str) -> bool {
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

/// コミットメッセージ全文を「1行目（タイトル）」と「ボディ」に分割します。
///
/// 2行目が空行（空白のみ含む）の場合はその1行をスキップして3行目以降をボディとし、
/// 2行目が空でない場合は2行目以降をそのままボディとして保持します。
pub(super) fn split_commit_message(msg: &str) -> (String, String) {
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
pub(super) fn join_commit_message(title: &str, body: &str) -> String {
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
