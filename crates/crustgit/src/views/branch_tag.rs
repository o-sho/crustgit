//! Branch / Tag 管理画面 UI モジュール（iced 0.14）。
//!
//! ローカルブランチ、リモート追跡ブランチ、タグをタブ切り替え＋仮想スクロールリストで表示し、
//! 検索フィルター、右クリックコンテキストメニューからの各種操作（Switch, Create, Pull, Push,
//! Merge, Log, Rename, Delete 等）を UI 上で提供します。

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;

use iced::futures::channel::oneshot;
use iced::widget::{
    button, checkbox, column, container, mouse_area, row, rule, scrollable, space, stack, text,
    text_input, Column, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Size, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git_runner::{
    check_ref_name_conflict, new_git_command, new_git_command_with_askpass, resolve_git_dir,
    suppress_askpass_git_env, validate_git_ref_name, validate_remote_name, RefTargetKind,
};
use crate::i18n::{
    tr, tr_behind_warning, tr_delete_branch_confirm, tr_fetch_all_branches_confirm,
    tr_force_delete_branch_confirm, tr_ref_conflict, tr_use_upstream_latest, Lang, TextKey,
};
use crate::logger;
use crate::settings::AppSettings;
use crate::views::table_utils::ellipsized_text;
use crate::views::{badge_container, filter_ascii_ref, icon_menu_button};

/// Branch / Tag 画面のデフォルトウィンドウ幅（`docs/ui.md` 0.1節準拠）。
const DEFAULT_WINDOW_WIDTH: f32 = 640.0;
/// Branch / Tag 画面のデフォルトウィンドウ高さ（`docs/ui.md` 0.1節準拠）。
const DEFAULT_WINDOW_HEIGHT: f32 = 480.0;
/// Branch / Tag 画面の最小ウィンドウ幅（`docs/ui.md` 0.1節準拠）。
const MIN_WINDOW_WIDTH: f32 = 600.0;
/// Branch / Tag 画面の最小ウィンドウ高さ（`docs/ui.md` 0.1節準拠）。
const MIN_WINDOW_HEIGHT: f32 = 420.0;

/// リスト行の固定高さ（px、`docs/ui.md` 0.3 / 0.6節準拠）。
const ROW_HEIGHT: f32 = 24.0;
/// セクション見出し行の高さ（本体 `22px` + 下マージン `6px` 込み、px）。
const HEADER_ROW_HEIGHT: f32 = 28.0;
/// リスト上下の内側余白（px、スクロールクリップ境界を外枠と一致させるため内側に配置）。
const LIST_VERTICAL_PADDING: f32 = 6.0;

/// 描画ごとのヒープアロケーションを避けるための Codicons `&'static str` 定数群。
const ICON_GIT_BRANCH: &str = "\u{ec6f}";
const ICON_CLOUD_DOWNLOAD: &str = "\u{ec1d}";
const ICON_REFRESH: &str = "\u{eb37}";
const ICON_WARNING: &str = "\u{ea6c}";
const ICON_TAG: &str = "\u{ea66}";
const ICON_CHECK: &str = "\u{eba4}";
const ICON_GLOBE: &str = "\u{ebaa}";
const ICON_INFO: &str = "\u{ea74}";
const ICON_CARET_DOWN: &str = "\u{eab4}";
const ICON_CARET_RIGHT: &str = "\u{eab6}";

/// Branch / Tag ウィンドウを起動します。
pub fn run_branch_tag_view(working_dir: PathBuf) {
    let win = iced::window::Settings {
        size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        ..Default::default()
    };

    // iced アプリケーションの構築と実行（状態初期化 / update / view / subscription / フォント / テーマ）
    let (app_fonts, default_font) = load_app_fonts_with_default();
    let _ = iced::application(
        move || BranchTagView::new(working_dir.clone()),
        BranchTagView::update,
        BranchTagView::view,
    )
    .subscription(BranchTagView::subscription)
    .title("CrustGit - Branch / Tag")
    .settings(iced::Settings {
        fonts: app_fonts,
        default_font,
        default_text_size: iced::Pixels(13.0),
        ..Default::default()
    })
    .window(win)
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &BranchTagView| t.clone()
    })
    .run();
}

/// 単一の参照（ローカルブランチ/リモートブランチ/タグ）エントリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefItem {
    pub name: String,
    pub short_hash: String,
    pub date: String,
    pub is_current: bool,
    pub upstream: Option<String>,
    pub is_gone: bool,
    pub ahead: u32,
    pub behind: u32,
    pub is_unpushed_tag: bool,
    pub annotation: Option<String>,
}

/// 取得した参照一覧のスナップショット。
#[derive(Debug, Clone, Default)]
pub struct BranchTagSnapshot {
    pub local: Vec<RefItem>,
    pub remote: Vec<RefItem>,
    pub tags: Vec<RefItem>,
    pub repo_warning: Option<&'static str>,
    pub detached_head_label: Option<String>,
    pub init_default_branch: Option<String>,
    pub default_remote: Option<String>,
    pub single_branch_remote: Option<String>,
    pub protected_remote_branches: HashSet<String>,
}

/// アクティブタブ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Branches,
    Tags,
}

/// 参照一覧のセクション種別（選択状態・メニュー識別用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefSection {
    Local,
    Remote,
    Tag,
}

/// 右クリックコンテキストメニュー状態。
#[derive(Debug, Clone)]
struct ContextMenuState {
    position: Point,
    section: RefSection,
    item_name: String,
}

/// 仮想スクロール用のフラット化行アイテム。
#[derive(Debug, Clone, Copy)]
enum FlatRow {
    SectionHeader(RefSection),
    Item(RefSection, usize, bool),
}

/// 新規ブランチ作成用ダイアログ状態。
#[derive(Debug, Clone)]
struct CreateBranchDialogState {
    name: String,
    base_ref: String,
    base_tooltip: Option<String>,
    switch_after_create: bool,
    behind_upstream: Option<(String, u32)>,
    use_upstream: bool,
    force_no_track: bool,
}

/// ブランチリネーム用ダイアログ状態。
#[derive(Debug, Clone)]
struct RenameDialogState {
    old_name: String,
    new_name: String,
}

/// 削除確認モーダル状態。
#[derive(Debug, Clone)]
enum DeleteConfirmKind {
    LocalBranchSafe(String),
    LocalBranchForce(String),
    Tag {
        name: String,
        can_delete_remote: bool,
        remote_name: Option<String>,
        delete_remote: bool,
    },
    FetchAllBranches(String),
}

/// UI メッセージ。
#[derive(Debug, Clone)]
enum Message {
    Refresh,
    SnapshotLoaded {
        request_id: u64,
        result: Result<BranchTagSnapshot, String>,
    },
    RemoteTagsLoaded {
        request_id: u64,
        remote_tags: HashSet<String>,
    },
    ActionFinished(Result<(), String>),
    CreateBranchFinished {
        result: Result<(), String>,
        switch_to_branches: bool,
    },
    DeleteBranchAttemptFinished {
        branch: String,
        result: Result<(), String>,
    },
    DispatchExited,
    SearchChanged(String),
    ClearSearch,
    SwitchTab(ActiveTab),
    ToggleLocal,
    ToggleRemote,
    RowClicked(RefSection, usize),
    RowRightClicked(RefSection, usize),
    ClearSelection,
    CloseContextMenu,
    ListScrolled(scrollable::Viewport),
    WindowResized(Size),
    WindowFocused,
    // ヘッダー操作
    FetchRepo,
    RequestFetchAllBranches(String),
    FetchAllBranchesConfigured(Result<(), String>),
    OpenChanges,
    // ローカルブランチ操作
    SwitchLocal(String),
    FastForwardPull(String),
    OpenPullDialog,
    OpenPushDialog,
    OpenMerge(String),
    OpenLog(String),
    OpenCreateBranch {
        base_ref: String,
        behind_upstream: Option<(String, u32)>,
        force_no_track: bool,
    },
    OpenRenameBranch(String),
    RequestDeleteLocalBranch(String),
    // リモートブランチ操作
    SwitchRemote(String),
    CreateLocalBranch(String, String),
    DeleteRemoteBranch(String),
    // タグ操作
    SwitchTag(String),
    PushTag(String),
    RequestDeleteTag(String, bool),
    // Create Branch モーダル
    CreateBranchBaseTooltipLoaded {
        base_ref: String,
        tooltip: Option<String>,
    },
    CreateBranchNameChanged(String),
    CreateBranchSwitchToggled(bool),
    CreateBranchUseUpstreamToggled(bool),
    ConfirmCreateBranch,
    CancelCreateBranch,
    // Rename モーダル
    RenameNewNameChanged(String),
    ConfirmRenameBranch,
    CancelRenameBranch,
    // Delete モーダル
    DeleteTagRemoteToggled(bool),
    ConfirmDelete,
    CancelDelete,
    // Error モーダル
    CopyError,
    DismissError,
    // クリップボードコピー
    CopyName(String),
    CopyCommitInfo(String),
    CopyCommitInfoLoaded(Result<String, String>),
    NoOp,
}

/// Branch / Tag ビュー構造体。
pub struct BranchTagView {
    working_dir: PathBuf,
    working_dir_display: String,
    lang: Lang,
    window_size: Size,
    search_query: String,
    active_tab: ActiveTab,
    snapshot: BranchTagSnapshot,
    loading: bool,
    local_open: bool,
    remote_open: bool,
    request_id: u64,
    rename_dialog: Option<RenameDialogState>,
    create_dialog: Option<CreateBranchDialogState>,
    delete_dialog: Option<DeleteConfirmKind>,
    error_dialog: Option<String>,
    selected_ref: Option<(RefSection, String)>,
    context_menu: Option<ContextMenuState>,
    branches_scroll_id: iced::widget::Id,
    tags_scroll_id: iced::widget::Id,
    branches_scroll_offset: f32,
    tags_scroll_offset: f32,
    list_viewport_height: f32,
    filtered_local: Vec<usize>,
    filtered_remote: Vec<usize>,
    filtered_tags: Vec<usize>,
    cached_rows: Vec<FlatRow>,
    row_offsets: Vec<f32>,
    last_refresh_at: Option<std::time::Instant>,
}

impl BranchTagView {
    /// `BranchTagView` の初期状態を生成し、初回データ取得タスクを返します。
    fn new(working_dir: PathBuf) -> (Self, Task<Message>) {
        // 設定から言語を読み込む
        let settings = AppSettings::load();
        let working_dir_display = working_dir.to_string_lossy().into_owned();
        let mut view = Self {
            working_dir,
            working_dir_display,
            lang: settings.language,
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            search_query: String::new(),
            active_tab: ActiveTab::Branches,
            snapshot: BranchTagSnapshot::default(),
            loading: false,
            local_open: true,
            remote_open: true,
            request_id: 0,
            rename_dialog: None,
            create_dialog: None,
            delete_dialog: None,
            error_dialog: None,
            selected_ref: None,
            context_menu: None,
            branches_scroll_id: iced::widget::Id::unique(),
            tags_scroll_id: iced::widget::Id::unique(),
            branches_scroll_offset: 0.0,
            tags_scroll_offset: 0.0,
            list_viewport_height: 500.0,
            filtered_local: Vec::new(),
            filtered_remote: Vec::new(),
            filtered_tags: Vec::new(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
        };
        // 初回スナップショット取得
        let task = view.trigger_refresh();
        (view, task)
    }

    /// 現在のアクティブタブに対応する `scrollable` ID を返します。
    fn current_scroll_id(&self) -> iced::widget::Id {
        match self.active_tab {
            ActiveTab::Branches => self.branches_scroll_id.clone(),
            ActiveTab::Tags => self.tags_scroll_id.clone(),
        }
    }

    /// 現在のアクティブタブに対応するスクロールオフセット（Y座標）を返します。
    fn current_scroll_offset(&self) -> f32 {
        match self.active_tab {
            ActiveTab::Branches => self.branches_scroll_offset,
            ActiveTab::Tags => self.tags_scroll_offset,
        }
    }

    /// 現在のアクティブタブに対応するスクロールオフセット（Y座標）を更新します。
    fn set_current_scroll_offset(&mut self, offset: f32) {
        match self.active_tab {
            ActiveTab::Branches => self.branches_scroll_offset = offset,
            ActiveTab::Tags => self.tags_scroll_offset = offset,
        }
    }

    /// 現在の `search_query` に基づいてローカル・リモート・タグのフィルタ済みインデックス配列を再構築します。
    fn rebuild_filtered_indices(&mut self) {
        let query = self.search_query.trim().to_lowercase();
        let filter_indices = |items: &[RefItem]| -> Vec<usize> {
            if query.is_empty() {
                (0..items.len()).collect()
            } else {
                items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| contains_ignore_case(&item.name, &query))
                    .map(|(idx, _)| idx)
                    .collect()
            }
        };
        self.filtered_local = filter_indices(&self.snapshot.local);
        self.filtered_remote = filter_indices(&self.snapshot.remote);
        self.filtered_tags = filter_indices(&self.snapshot.tags);
        self.rebuild_cached_rows();
    }

    /// 現在のタブ・セクション開閉状態・フィルタ済みインデックスから `cached_rows` を再構築します。
    fn rebuild_cached_rows(&mut self) {
        self.cached_rows.clear();
        match self.active_tab {
            ActiveTab::Branches => {
                self.cached_rows
                    .push(FlatRow::SectionHeader(RefSection::Local));
                if self.local_open {
                    for (vis_idx, &idx) in self.filtered_local.iter().enumerate() {
                        self.cached_rows
                            .push(FlatRow::Item(RefSection::Local, idx, vis_idx % 2 == 0));
                    }
                }
                self.cached_rows
                    .push(FlatRow::SectionHeader(RefSection::Remote));
                if self.remote_open {
                    for (vis_idx, &idx) in self.filtered_remote.iter().enumerate() {
                        self.cached_rows
                            .push(FlatRow::Item(RefSection::Remote, idx, vis_idx % 2 == 0));
                    }
                }
            }
            ActiveTab::Tags => {
                for (vis_idx, &idx) in self.filtered_tags.iter().enumerate() {
                    self.cached_rows
                        .push(FlatRow::Item(RefSection::Tag, idx, vis_idx % 2 == 0));
                }
            }
        }
        self.row_offsets.clear();
        self.row_offsets.reserve(self.cached_rows.len() + 1);
        let mut y = 0.0_f32;
        self.row_offsets.push(y);
        for r in &self.cached_rows {
            y += match r {
                FlatRow::SectionHeader(_) => HEADER_ROW_HEIGHT,
                FlatRow::Item(_, _, _) => ROW_HEIGHT,
            };
            self.row_offsets.push(y);
        }
    }

    /// 現在の `cached_rows` の総高さ（px）を返します。
    fn total_cached_height(&self) -> f32 {
        self.row_offsets.last().copied().unwrap_or(0.0)
    }

    /// ウィンドウリサイズ・フォーカスおよびカーソル位置記録用のグローバルイベントを購読します。
    ///
    /// `CursorMoved` は最新座標を `LAST_CURSOR_PACKED` に記録するだけに留め、
    /// 不要な `update()` / `view()` 再構築を抑止します（右クリックメニュー位置特定に使用）。
    fn subscription(&self) -> iced::Subscription<Message> {
        iced::event::listen_with(listen_events)
    }

    /// バックグラウンドスレッドで `load_branch_tag_snapshot` を実行し、最新の一覧を非同期取得します。
    ///
    /// `request_id` をインクリメントすることで、古いリクエストの遅延レスポンスを無視できるようにします。
    fn trigger_refresh(&mut self) -> Task<Message> {
        self.request_id += 1;
        let req_id = self.request_id;
        self.loading = true;
        self.last_refresh_at = Some(std::time::Instant::now());
        let dir = self.working_dir.clone();

        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    let res = load_branch_tag_snapshot(&dir);
                    let _ = tx.send(res);
                });
                rx.await
                    .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
            },
            move |result| Message::SnapshotLoaded {
                request_id: req_id,
                result,
            },
        )
    }

    /// リモート上のタグ一覧を非同期取得し、ローカルにのみ存在する未プッシュタグを判定します。
    fn trigger_remote_tags(&self, req_id: u64, remote: String) -> Task<Message> {
        let dir = self.working_dir.clone();
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    let tags = fetch_remote_tags(&dir, &remote).unwrap_or_default();
                    let _ = tx.send(tags);
                });
                rx.await.unwrap_or_default()
            },
            move |remote_tags| Message::RemoteTagsLoaded {
                request_id: req_id,
                remote_tags,
            },
        )
    }

    /// 対話入力不要な軽量 Git コマンド（`branch`, `tag -d`, `fetch` 等）をバックグラウンドで実行します。
    fn run_light_action(&mut self, args: Vec<String>, use_askpass: bool) -> Task<Message> {
        self.run_light_action_with(args, use_askpass, Message::ActionFinished)
    }

    /// 対話入力不要な軽量 Git コマンドをバックグラウンドで実行し、完了結果を任意のメッセージへ変換します。
    fn run_light_action_with<F>(
        &mut self,
        args: Vec<String>,
        use_askpass: bool,
        map_result: F,
    ) -> Task<Message>
    where
        F: FnOnce(Result<(), String>) -> Message + Send + 'static,
    {
        self.loading = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    let cmd_str = format!("git {}", args.join(" "));
                    logger::log_line("BRANCH_TAG_ACT", &format!("cwd={:?} cmd={cmd_str}", dir));
                    let mut cmd = if use_askpass {
                        new_git_command_with_askpass(&dir, false)
                    } else {
                        new_git_command(&dir, false)
                    };
                    cmd.args(&args).stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => {
                            let msg =
                                crate::git_runner::format_git_command_error(&out, &cmd_str);
                            logger::log_line("ERROR", &msg);
                            Err(msg)
                        }
                        Err(e) => {
                            let msg = format!("Failed to execute `{cmd_str}`: {e}");
                            logger::log_line("ERROR", &msg);
                            Err(msg)
                        }
                    };
                    let _ = tx.send(result);
                });
                rx.await
                    .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
            },
            map_result,
        )
    }

    /// アクティブタブを切り替え、キャッシュ行とスクロール位置を更新します。
    fn switch_tab(&mut self, tab: ActiveTab) -> Task<Message> {
        self.active_tab = tab;
        self.context_menu = None;
        self.rebuild_cached_rows();
        let max_y = (self.total_cached_height() - self.list_viewport_height.max(100.0)).max(0.0);
        let offset = self.current_scroll_offset().clamp(0.0, max_y);
        self.set_current_scroll_offset(offset);
        iced::widget::operation::scroll_to(
            self.current_scroll_id(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: offset },
        )
    }

    /// `git branch -d <branch>` による安全なブランチ削除を試行します。
    ///
    /// 未マージ（`not fully merged`）で失敗した場合は、`update` 側で強制削除確認モーダル（`-D`）へ遷移し、
    /// それ以外のエラーは通常のエラーダイアログを表示します。
    fn run_delete_branch_safe(&mut self, branch: String) -> Task<Message> {
        self.loading = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                let branch_c = branch.clone();
                thread::spawn(move || {
                    let mut cmd = new_git_command(&dir, false);
                    cmd.args(["branch", "-d", "--", &branch_c])
                        .stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => Err(crate::git_runner::format_git_command_error(
                            &out,
                            &format!("git branch -d {branch_c}"),
                        )),
                        Err(e) => Err(format!("Failed to execute git branch -d: {e}")),
                    };
                    let _ = tx.send(result);
                });
                let result = rx
                    .await
                    .unwrap_or_else(|_| Err("Worker thread panicked".to_string()));
                (branch, result)
            },
            |(branch, result)| Message::DeleteBranchAttemptFinished { branch, result },
        )
    }

    /// 指定リモートの single-branch fetch 制限を解除（`--replace-all`）します。
    fn run_fetch_all_branches_config(&mut self, remote: String) -> Task<Message> {
        if validate_remote_name(&remote).is_err() {
            self.error_dialog = Some(tr(self.lang, TextKey::InvalidRemoteName).to_string());
            return Task::none();
        }
        self.loading = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    let key = format!("remote.{remote}.fetch");
                    let val = format!("+refs/heads/*:refs/remotes/{remote}/*");
                    let args = ["config", "--replace-all", &key, &val];
                    logger::log_line(
                        "BRANCH_TAG_ACT",
                        &format!("cwd={:?} cmd=git {}", dir, args.join(" ")),
                    );
                    let mut cmd = new_git_command(&dir, false);
                    cmd.args(args).stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => Err(crate::git_runner::format_git_command_error(
                            &out,
                            &format!("git config --replace-all {key}"),
                        )),
                        Err(e) => Err(format!("Failed to execute git config: {e}")),
                    };
                    let _ = tx.send(result);
                });
                rx.await
                    .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
            },
            Message::FetchAllBranchesConfigured,
        )
    }

    /// リモートタグ（`git push <remote> --delete refs/tags/<tag>`）を削除した後にローカルタグ（`git tag -d <tag>`）を削除します。
    fn run_delete_tag_with_remote(&mut self, remote: String, tag: String) -> Task<Message> {
        self.loading = true;
        let dir = self.working_dir.clone();
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    let tag_ref = format!("refs/tags/{tag}");
                    let push_args = ["push", "--delete", "--", &remote, &tag_ref];
                    let push_cmd_str = format!("git {}", push_args.join(" "));
                    logger::log_line(
                        "BRANCH_TAG_ACT",
                        &format!("cwd={:?} cmd={push_cmd_str}", dir),
                    );
                    let mut push_cmd = new_git_command_with_askpass(&dir, false);
                    push_cmd.args(push_args).stdin(Stdio::null());
                    let result = match push_cmd.output() {
                        Ok(out) if out.status.success() => {
                            let del_args = ["tag", "-d", "--", &tag];
                            let del_cmd_str = format!("git {}", del_args.join(" "));
                            let mut del_cmd = new_git_command(&dir, false);
                            del_cmd.args(del_args).stdin(Stdio::null());
                            match del_cmd.output() {
                                Ok(del_out) if del_out.status.success() => Ok(()),
                                Ok(del_out) => {
                                    let msg = format_git_failure_message(
                                        &del_cmd_str,
                                        &del_out.stdout,
                                        &del_out.stderr,
                                        del_out.status.code(),
                                    );
                                    logger::log_line("ERROR", &msg);
                                    Err(msg)
                                }
                                Err(e) => {
                                    let msg = format!("Failed to execute `{del_cmd_str}`: {e}");
                                    logger::log_line("ERROR", &msg);
                                    Err(msg)
                                }
                            }
                        }
                        Ok(out) => {
                            let msg = format_git_failure_message(
                                &push_cmd_str,
                                &out.stdout,
                                &out.stderr,
                                out.status.code(),
                            );
                            logger::log_line("ERROR", &msg);
                            Err(msg)
                        }
                        Err(e) => {
                            let msg = format!("Failed to execute `{push_cmd_str}`: {e}");
                            logger::log_line("ERROR", &msg);
                            Err(msg)
                        }
                    };
                    let _ = tx.send(result);
                });
                rx.await
                    .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
            },
            Message::ActionFinished,
        )
    }

    /// 現在の実行バイナリ自身を別サブコマンド（`fetch`, `switch`, `pull`, `push`, `merge`, `logs` 等）として
    /// 子プロセス起動し、終了を待機した後に画面をリフレッシュします。
    fn dispatch_console(&mut self, args: Vec<String>) -> Task<Message> {
        self.loading = true;
        Task::perform(
            async move {
                let (tx, rx) = oneshot::channel();
                thread::spawn(move || {
                    match std::env::current_exe() {
                        Ok(exe) => {
                            let mut cmd = std::process::Command::new(&exe);
                            cmd.args(&args);
                            match cmd.spawn() {
                                Ok(mut child) => {
                                    let _ = child.wait();
                                }
                                Err(e) => {
                                    logger::log_line(
                                        "ERROR",
                                        &format!(
                                            "Failed to spawn `{}` with args {:?}: {e}",
                                            exe.display(),
                                            args
                                        ),
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            logger::log_line(
                                "ERROR",
                                &format!(
                                    "Failed to resolve current executable for args {:?}: {e}",
                                    args
                                ),
                            );
                        }
                    }
                    let _ = tx.send(());
                });
                let _ = rx.await;
            },
            |_| Message::DispatchExited,
        )
    }

    /// `RefSection` とインデックスから対応する `RefItem` を参照します。
    fn resolve_ref_item(&self, section: RefSection, idx: usize) -> Option<&RefItem> {
        match section {
            RefSection::Local => self.snapshot.local.get(idx),
            RefSection::Remote => self.snapshot.remote.get(idx),
            RefSection::Tag => self.snapshot.tags.get(idx),
        }
    }

    /// UI イベント・非同期タスク完了結果を受け取り、状態更新と次の非同期タスク発行を行います。
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // --- データ取得・更新系 ---
            Message::Refresh => {
                self.context_menu = None;
                return self.trigger_refresh();
            }
            Message::SnapshotLoaded { request_id, result } => {
                if request_id == self.request_id {
                    self.loading = false;
                    match result {
                        Ok(snap) => {
                            let has_tags = !snap.tags.is_empty();
                            let default_remote = snap.default_remote.clone();
                            self.snapshot = snap;
                            self.rebuild_filtered_indices();
                            if has_tags
                                && let Some(remote) = default_remote {
                                    return self.trigger_remote_tags(request_id, remote);
                                }
                        }
                        Err(e) => {
                            self.error_dialog = Some(e);
                        }
                    }
                }
            }
            Message::RemoteTagsLoaded {
                request_id,
                remote_tags,
            } => {
                if request_id == self.request_id {
                    for tag in &mut self.snapshot.tags {
                        tag.is_unpushed_tag = !remote_tags.contains(&tag.name);
                    }
                }
            }
            Message::ActionFinished(res) => {
                self.loading = false;
                if let Err(e) = res {
                    self.error_dialog = Some(e);
                }
                return self.trigger_refresh();
            }
            Message::CreateBranchFinished {
                result,
                switch_to_branches,
            } => {
                self.loading = false;
                match result {
                    Ok(()) => {
                        let refresh_task = self.trigger_refresh();
                        if switch_to_branches {
                            let switch_task = self.switch_tab(ActiveTab::Branches);
                            return Task::batch([switch_task, refresh_task]);
                        }
                        return refresh_task;
                    }
                    Err(e) => {
                        self.error_dialog = Some(e);
                        return self.trigger_refresh();
                    }
                }
            }
            Message::DeleteBranchAttemptFinished { branch, result } => {
                self.loading = false;
                match result {
                    Ok(()) => return self.trigger_refresh(),
                    Err(err) if is_not_fully_merged_error(&err) => {
                        self.delete_dialog = Some(DeleteConfirmKind::LocalBranchForce(branch));
                    }
                    Err(err) => {
                        self.error_dialog = Some(err);
                    }
                }
            }
            Message::DispatchExited => {
                self.loading = false;
                return self.trigger_refresh();
            }
            Message::SearchChanged(q) => {
                self.search_query = q;
                self.context_menu = None;
                self.set_current_scroll_offset(0.0);
                self.rebuild_filtered_indices();
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::ClearSearch => {
                self.search_query.clear();
                self.context_menu = None;
                self.set_current_scroll_offset(0.0);
                self.rebuild_filtered_indices();
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                );
            }
            Message::SwitchTab(tab) => {
                return self.switch_tab(tab);
            }
            Message::ToggleLocal => {
                self.local_open = !self.local_open;
                self.context_menu = None;
                self.rebuild_cached_rows();
                let max_y = (self.total_cached_height() + LIST_VERTICAL_PADDING * 2.0
                    - self.list_viewport_height.max(100.0))
                    .max(0.0);
                let clamped = self.current_scroll_offset().clamp(0.0, max_y);
                self.set_current_scroll_offset(clamped);
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: clamped },
                );
            }
            Message::ToggleRemote => {
                self.remote_open = !self.remote_open;
                self.context_menu = None;
                self.rebuild_cached_rows();
                let max_y = (self.total_cached_height() + LIST_VERTICAL_PADDING * 2.0
                    - self.list_viewport_height.max(100.0))
                    .max(0.0);
                let clamped = self.current_scroll_offset().clamp(0.0, max_y);
                self.set_current_scroll_offset(clamped);
                return iced::widget::operation::scroll_to(
                    self.current_scroll_id(),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: clamped },
                );
            }
            Message::RowClicked(sec, idx) => {
                if let Some(item) = self.resolve_ref_item(sec, idx) {
                    self.selected_ref = Some((sec, item.name.clone()));
                }
                self.context_menu = None;
            }
            Message::RowRightClicked(sec, idx) => {
                if let Some(item) = self.resolve_ref_item(sec, idx) {
                    let name = item.name.clone();
                    self.selected_ref = Some((sec, name.clone()));
                    let position = crate::views::load_last_cursor().unwrap_or(Point::ORIGIN);
                    self.context_menu = Some(ContextMenuState {
                        position,
                        section: sec,
                        item_name: name,
                    });
                }
            }
            Message::ClearSelection => {
                self.selected_ref = None;
                self.context_menu = None;
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                if (self.current_scroll_offset() - new_offset).abs() < 1.0
                    && (self.list_viewport_height - new_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.set_current_scroll_offset(new_offset);
                self.list_viewport_height = new_height;
            }
            Message::WindowResized(size) => {
                self.window_size = size;
            }
            Message::WindowFocused => {
                if !self.loading
                    && !self
                        .last_refresh_at
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800))
                {
                    return self.trigger_refresh();
                }
            }
            Message::FetchRepo => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "fetch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--exec".to_string(),
                ]);
            }
            Message::RequestFetchAllBranches(remote) => {
                self.context_menu = None;
                self.delete_dialog = Some(DeleteConfirmKind::FetchAllBranches(remote));
            }
            Message::FetchAllBranchesConfigured(res) => match res {
                Ok(()) => {
                    return self.dispatch_console(vec![
                        "fetch".to_string(),
                        self.working_dir.to_string_lossy().to_string(),
                        "--exec".to_string(),
                    ]);
                }
                Err(msg) => {
                    self.loading = false;
                    self.error_dialog = Some(msg);
                }
            },
            Message::OpenChanges => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "changes".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::SwitchLocal(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                    "--exec".to_string(),
                ]);
            }
            Message::FastForwardPull(name) => {
                self.context_menu = None;
                if let Some(item) = self.snapshot.local.iter().find(|b| b.name == name)
                    && let Some(up) = &item.upstream
                        && let Some((remote, remote_branch)) = up.split_once('/') {
                            if let Err(e) = crate::git_runner::validate_remote_name(remote) {
                                self.error_dialog = Some(e.to_string());
                                return Task::none();
                            }
                            if let Err(e) = crate::git_runner::validate_git_ref_name(remote_branch)
                            {
                                self.error_dialog = Some(e.to_string());
                                return Task::none();
                            }
                            if let Err(e) = crate::git_runner::validate_git_ref_name(&name) {
                                self.error_dialog = Some(e.to_string());
                                return Task::none();
                            }
                            return self.run_light_action(
                                vec![
                                    "fetch".to_string(),
                                    "--".to_string(),
                                    remote.to_string(),
                                    format!("refs/heads/{remote_branch}:refs/heads/{name}"),
                                ],
                                true,
                            );
                        }
            }
            Message::OpenPullDialog => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "pull".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::OpenPushDialog => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "push".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                ]);
            }
            Message::OpenMerge(target) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "merge".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    target,
                ]);
            }
            Message::OpenLog(target) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "logs".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    target,
                ]);
            }
            Message::OpenCreateBranch {
                base_ref,
                behind_upstream,
                force_no_track,
            } => {
                self.context_menu = None;
                let use_upstream = behind_upstream.is_some();
                self.create_dialog = Some(CreateBranchDialogState {
                    name: String::new(),
                    base_ref: base_ref.clone(),
                    base_tooltip: None,
                    switch_after_create: true,
                    behind_upstream,
                    use_upstream,
                    force_no_track,
                });
                let dir = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = oneshot::channel();
                        let rev = base_ref.clone();
                        thread::spawn(move || {
                            let tip = fetch_commit_tooltip(&dir, &rev);
                            let _ = tx.send(tip);
                        });
                        (base_ref, rx.await.ok().flatten())
                    },
                    |(base_ref, tooltip)| Message::CreateBranchBaseTooltipLoaded {
                        base_ref,
                        tooltip,
                    },
                );
            }
            Message::OpenRenameBranch(old_name) => {
                self.context_menu = None;
                self.rename_dialog = Some(RenameDialogState {
                    new_name: old_name.clone(),
                    old_name,
                });
            }
            Message::RequestDeleteLocalBranch(branch) => {
                self.context_menu = None;
                self.delete_dialog = Some(DeleteConfirmKind::LocalBranchSafe(branch));
            }
            Message::SwitchRemote(name) => {
                self.context_menu = None;
                if let Some((_, local_short)) = name.split_once('/') {
                    if validate_git_ref_name(local_short).is_err() {
                        self.error_dialog =
                            Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                        return Task::none();
                    }
                    if let Err(conflict) = check_ref_name_conflict(
                        &self.working_dir,
                        local_short,
                        RefTargetKind::Branch,
                        None,
                    ) {
                        self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                        return Task::none();
                    }
                }
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    format!("remotes/{name}"),
                    "--exec".to_string(),
                ]);
            }
            Message::CreateLocalBranch(local_short, remote_ref) => {
                self.context_menu = None;
                if validate_git_ref_name(&local_short).is_err() {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                    return Task::none();
                }
                if let Err(conflict) = check_ref_name_conflict(
                    &self.working_dir,
                    &local_short,
                    RefTargetKind::Branch,
                    None,
                ) {
                    self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                    return Task::none();
                }
                return self.run_light_action(
                    vec![
                        "branch".to_string(),
                        "--".to_string(),
                        local_short,
                        format!("refs/remotes/{remote_ref}"),
                    ],
                    false,
                );
            }
            Message::DeleteRemoteBranch(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "delete-remote-branch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                ]);
            }
            Message::SwitchTag(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "switch".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    format!("tags/{name}"),
                    "--exec".to_string(),
                ]);
            }
            Message::PushTag(name) => {
                self.context_menu = None;
                return self.dispatch_console(vec![
                    "push".to_string(),
                    self.working_dir.to_string_lossy().to_string(),
                    "--target".to_string(),
                    name,
                    "--exec".to_string(),
                ]);
            }
            Message::RequestDeleteTag(name, is_unpushed) => {
                self.context_menu = None;
                let remote_name = self.snapshot.default_remote.clone();
                let can_delete_remote = !is_unpushed && remote_name.is_some();
                self.delete_dialog = Some(DeleteConfirmKind::Tag {
                    name,
                    can_delete_remote,
                    remote_name,
                    delete_remote: false,
                });
            }
            Message::CreateBranchBaseTooltipLoaded { base_ref, tooltip } => {
                if let Some(d) = &mut self.create_dialog
                    && d.base_ref == base_ref
                {
                    d.base_tooltip = tooltip;
                }
            }
            Message::CreateBranchNameChanged(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.name = filter_ascii_ref(&v);
                }
            }
            Message::CreateBranchSwitchToggled(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.switch_after_create = v;
                }
            }
            Message::CreateBranchUseUpstreamToggled(v) => {
                if let Some(d) = &mut self.create_dialog {
                    d.use_upstream = v;
                }
            }
            Message::ConfirmCreateBranch => {
                let valid = self
                    .create_dialog
                    .as_ref()
                    .is_some_and(|d| validate_git_ref_name(&d.name).is_ok());
                if valid {
                    let name = self
                        .create_dialog
                        .as_ref()
                        .map(|d| d.name.trim().to_string())
                        .unwrap_or_default();
                    if let Err(conflict) = check_ref_name_conflict(
                        &self.working_dir,
                        &name,
                        RefTargetKind::Branch,
                        None,
                    ) {
                        self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                        return Task::none();
                    }
                    if let Some(d) = self.create_dialog.take() {
                        let name = d.name.trim().to_string();
                        let actual_base = if d.use_upstream {
                            d.behind_upstream
                                .as_ref()
                                .map(|(up, _)| {
                                    if up.starts_with("refs/") {
                                        up.clone()
                                    } else {
                                        format!("refs/remotes/{up}")
                                    }
                                })
                                .unwrap_or(d.base_ref)
                        } else {
                            d.base_ref
                        };
                        let mut args = if d.switch_after_create {
                            vec!["switch".to_string(), "-c".to_string(), name]
                        } else {
                            vec!["branch".to_string(), name]
                        };
                        if d.force_no_track || (d.use_upstream && d.behind_upstream.is_some()) {
                            args.push("--no-track".to_string());
                        }
                        let switch_to_branches = self.active_tab == ActiveTab::Tags
                            || actual_base.starts_with("refs/tags/");
                        if d.switch_after_create {
                            // `git switch -c <new-branch> [--no-track] -- <start-point>`
                            args.push("--".to_string());
                            args.push(actual_base);
                        } else {
                            // `git branch [--no-track] -- <branchname> <start-point>`
                            let branch_name = args.remove(1);
                            args.push("--".to_string());
                            args.push(branch_name);
                            args.push(actual_base);
                        }
                        return self.run_light_action_with(args, false, move |result| {
                            Message::CreateBranchFinished {
                                result,
                                switch_to_branches,
                            }
                        });
                    }
                } else if self.create_dialog.is_some() {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
            }
            Message::CancelCreateBranch => {
                self.create_dialog = None;
            }
            Message::RenameNewNameChanged(v) => {
                if let Some(d) = &mut self.rename_dialog {
                    d.new_name = filter_ascii_ref(&v);
                }
            }
            Message::ConfirmRenameBranch => {
                let valid = self.rename_dialog.as_ref().is_some_and(|d| {
                    let new_name = d.new_name.trim();
                    !new_name.is_empty()
                        && new_name != d.old_name
                        && validate_git_ref_name(new_name).is_ok()
                });
                if valid {
                    if let Some(d) = self.rename_dialog.as_ref() {
                        let new_name = d.new_name.trim();
                        if let Err(conflict) = check_ref_name_conflict(
                            &self.working_dir,
                            new_name,
                            RefTargetKind::Branch,
                            Some(&d.old_name),
                        ) {
                            self.error_dialog = Some(tr_ref_conflict(self.lang, &conflict));
                            return Task::none();
                        }
                    }
                    if let Some(d) = self.rename_dialog.take() {
                        let new_name = d.new_name.trim().to_string();
                        return self.run_light_action(
                            vec![
                                "branch".to_string(),
                                "-m".to_string(),
                                "--".to_string(),
                                d.old_name,
                                new_name,
                            ],
                            false,
                        );
                    }
                } else if self
                    .rename_dialog
                    .as_ref()
                    .is_some_and(|d| !d.new_name.trim().is_empty() && d.new_name.trim() != d.old_name)
                {
                    self.error_dialog = Some(tr(self.lang, TextKey::InvalidRefName).to_string());
                }
            }
            Message::CancelRenameBranch => {
                self.rename_dialog = None;
            }
            Message::DeleteTagRemoteToggled(v) => {
                if let Some(DeleteConfirmKind::Tag { delete_remote, .. }) = &mut self.delete_dialog
                {
                    *delete_remote = v;
                }
            }
            Message::ConfirmDelete => {
                if let Some(kind) = self.delete_dialog.take() {
                    match kind {
                        DeleteConfirmKind::LocalBranchSafe(branch) => {
                            return self.run_delete_branch_safe(branch);
                        }
                        DeleteConfirmKind::LocalBranchForce(branch) => {
                            return self.run_light_action(
                                vec![
                                    "branch".to_string(),
                                    "-D".to_string(),
                                    "--".to_string(),
                                    branch,
                                ],
                                false,
                            );
                        }
                        DeleteConfirmKind::Tag {
                            name,
                            can_delete_remote,
                            remote_name,
                            delete_remote,
                        } => {
                            if can_delete_remote && delete_remote
                                && let Some(remote) = remote_name {
                                    return self.run_delete_tag_with_remote(remote, name);
                                }
                            return self.run_light_action(
                                vec![
                                    "tag".to_string(),
                                    "-d".to_string(),
                                    "--".to_string(),
                                    name,
                                ],
                                false,
                            );
                        }
                        DeleteConfirmKind::FetchAllBranches(remote) => {
                            return self.run_fetch_all_branches_config(remote);
                        }
                    }
                }
            }
            Message::CancelDelete => {
                self.delete_dialog = None;
            }
            Message::CopyError => {
                if let Some(err) = &self.error_dialog {
                    return iced::clipboard::write(err.clone());
                }
            }
            Message::DismissError => {
                self.error_dialog = None;
            }
            Message::CopyName(name) => {
                self.context_menu = None;
                return iced::clipboard::write(name);
            }
            Message::CopyCommitInfo(full_ref) => {
                self.context_menu = None;
                let dir = self.working_dir.clone();
                return Task::perform(
                    async move {
                        let (tx, rx) = oneshot::channel();
                        thread::spawn(move || {
                            let res = fetch_commit_info(&dir, &full_ref);
                            let _ = tx.send(res);
                        });
                        rx.await
                            .unwrap_or_else(|_| Err("Worker thread panicked".to_string()))
                    },
                    Message::CopyCommitInfoLoaded,
                );
            }
            Message::CopyCommitInfoLoaded(result) => match result {
                Ok(info) => return iced::clipboard::write(info),
                Err(err) => self.error_dialog = Some(err),
            },
            Message::NoOp => {}
        }
        Task::none()
    }

    /// 画面全体の UI ツリーを構築します。
    ///
    /// ベース層（ヘッダー・仮想スクロールリスト・フッター）の上に、
    /// 右クリックコンテキストメニューや各種モーダルダイアログを `stack` で重ねて描画します。
    fn view(&self) -> Element<'_, Message> {
        let locked = self.snapshot.repo_warning.is_some();
        let local_count = self.filtered_local.len();
        let remote_count = self.filtered_remote.len();
        let tag_count = self.filtered_tags.len();

        // 1. 上部固定ヘッダー（タイトル、検索バー、Fetch/Refresh、状態バナー、タブバー）
        let header = self.view_header(local_count + remote_count, tag_count, locked);

        // 2. 中央可変リスト（仮想スクロールによるブランチ/タグ一覧）
        let central = self.view_list();

        // 3. 下部固定フッター（ローディング表示または現在の表示件数）
        let status_text = if self.loading {
            text("Loading...")
                .size(12)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextSecondary))
        } else {
            text(match self.active_tab {
                ActiveTab::Branches => format!("Local: {local_count} / Remote: {remote_count}"),
                ActiveTab::Tags => format!("Tags: {tag_count}"),
            })
            .size(12)
            .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextMuted))
        };

        let footer = row![status_text]
            .spacing(8)
            .align_y(Alignment::Center);

        // ベースパネル（背景色・パディング付き）
        let main_content = container(
            column![header, central, footer]
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::SurfacePanelBg.from_iced(theme))),
            ..Default::default()
        });

        // オーバーレイレイヤーの積み上げ（ベース -> コンテキストメニュー -> モーダル）
        let mut layers: Vec<Element<'_, Message>> = vec![main_content.into()];

        if let Some(menu) = &self.context_menu {
            layers.push(self.view_context_menu(menu, locked));
        }

        if let Some(d) = &self.create_dialog {
            layers.push(self.view_create_modal(d));
        } else if let Some(d) = &self.rename_dialog {
            layers.push(self.view_rename_modal(d));
        } else if let Some(d) = &self.delete_dialog {
            layers.push(self.view_delete_modal(d));
        }
        if let Some(err) = &self.error_dialog {
            layers.push(self.view_error_modal(err));
        }

        stack(layers).width(Length::Fill).height(Length::Fill).into()
    }

    /// 画面上部のヘッダー領域を構築します。
    ///
    /// - タイトル行（ブランチアイコン + "Branch / Tag" + リポジトリパス）
    /// - 検索・アクション行（フィルタ入力欄、Clearボタン、Fetchボタン、Refreshボタン）
    /// - 状態警告バナー（マージ/リベース中等のロック警告、または Detached HEAD 警告）
    /// - タブバー（Branches / Tags 切り替え）
    fn view_header(
        &self,
        branches_count: usize,
        tags_count: usize,
        locked: bool,
    ) -> Element<'_, Message> {
        // タイトル行
        let title_row = row![
            text(ICON_GIT_BRANCH)
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::HeaderIcon)),
            text("Branch / Tag").size(16),
            text("|").size(14).color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::HeaderSeparator)),
            text(&self.working_dir_display)
                .size(14)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::HeaderPath)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let fetch_btn = {
            let b = button(
                row![
                    text(ICON_CLOUD_DOWNLOAD)
                        .font(ICON_FONT)
                        .size(12),
                    text("Fetch").size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([3, 8]);
            if locked || self.loading {
                b
            } else {
                b.on_press(Message::FetchRepo)
            }
        };

        let refresh_btn = {
            let b = button(text(ICON_REFRESH).font(ICON_FONT).size(13))
                .padding([3, 8]);
            if self.loading {
                b
            } else {
                b.on_press(Message::Refresh)
            }
        };

        let mut search_row = row![
            text_input("Filter branches / tags...", &self.search_query)
                .on_input(Message::SearchChanged)
                .width(Length::Fill)
                .size(13),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if !self.search_query.is_empty() {
            search_row = search_row.push(
                button(text(tr(self.lang, TextKey::ClearButton)).size(12))
                    .padding([3, 8])
                    .on_press(Message::ClearSearch),
            );
        }
        search_row = search_row.push(fetch_btn).push(refresh_btn);

        let mut col = column![title_row, search_row].spacing(8).width(Length::Fill);

        if let Some(warn) = self.snapshot.repo_warning {
            let banner = row![
                badge_container(
                    row![
                        text(ICON_WARNING).font(ICON_FONT).size(12),
                        text(warn).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::BadgeWarningBg),
                ),
                button(text("Open Changes").size(12))
                    .padding([3, 8])
                    .on_press(Message::OpenChanges),
                text(tr(self.lang, TextKey::SpecialStatusLocked))
                    .size(12)
                    .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextWarning)),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            col = col.push(banner);
        } else if let Some(detached) = &self.snapshot.detached_head_label {
            let banner = row![
                badge_container(
                    row![
                        text(ICON_WARNING).font(ICON_FONT).size(12),
                        text(format!("Detached HEAD ({detached})")).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::BadgeWarningBg),
                ),
                button(text("Create branch here...").size(12))
                    .padding([3, 8])
                    .on_press(Message::OpenCreateBranch {
                        base_ref: "HEAD".to_string(),
                        behind_upstream: None,
                        force_no_track: false,
                    }),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            col = col.push(banner);
        }

        if let Some(remote) = &self.snapshot.single_branch_remote {
            let resolved_theme = crate::theme::current_resolved_theme();
            let badge = crate::views::info_tooltip(
                badge_container(
                    row![
                        text(ICON_INFO).font(ICON_FONT).size(12),
                        text(format!("Single-branch ({remote})")).size(12),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                ),
                tr(self.lang, TextKey::SingleBranchTooltip),
            );
            let fetch_all_btn = {
                let b = button(text("Fetch all branches").size(12)).padding([3, 8]);
                if locked || self.loading {
                    b
                } else {
                    b.on_press(Message::RequestFetchAllBranches(remote.clone()))
                }
            };
            let banner = row![badge, fetch_all_btn]
                .spacing(8)
                .align_y(Alignment::Center);
            col = col.push(banner);
        }

        let branches_tab = tab_button(
            ICON_GIT_BRANCH,
            format!("Branches ({branches_count})"),
            self.active_tab == ActiveTab::Branches,
            Message::SwitchTab(ActiveTab::Branches),
        );
        let tags_tab = tab_button(
            ICON_TAG,
            format!("Tags ({tags_count})"),
            self.active_tab == ActiveTab::Tags,
            Message::SwitchTab(ActiveTab::Tags),
        );

        let tab_bar = row![branches_tab, tags_tab, space::horizontal()]
            .spacing(6)
            .align_y(Alignment::Center);
        col = col.push(tab_bar);

        col.into()
    }

    /// 中央の仮想スクロールリストを構築します。
    ///
    /// キャッシュ済みの `cached_rows` を直接スライス参照し、
    /// スクロール位置とビューポート高さから可視範囲（前後バッファ含む）のみをウィジェット化して
    /// 上下を `Space` で埋めることで大量のブランチ/タグでも高速に描画します。
    fn view_list(&self) -> Element<'_, Message> {
        let total = self.cached_rows.len();
        if total == 0 {
            return mouse_area(
                container(
                    text(tr(self.lang, TextKey::NoMatchingItems))
                        .size(13)
                        .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextMuted)),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .style(crate::views::panel_container_style),
            )
            .on_press(Message::ClearSelection)
            .into();
        }

        let vp_h = self.list_viewport_height.max(100.0);
        let scroll_offset = self.current_scroll_offset();
        let effective_scroll = (scroll_offset - LIST_VERTICAL_PADDING).max(0.0);
        let (first_idx, last_idx, top_spacer, bottom_spacer) = match self.active_tab {
            // タグタブは全行が固定高さ（ROW_HEIGHT）なので O(1) の固定高さ算出を使う
            ActiveTab::Tags => crate::views::compute_fixed_virtual_window(
                total,
                ROW_HEIGHT,
                effective_scroll,
                vp_h,
                2,
            ),
            ActiveTab::Branches => crate::views::compute_virtual_window_from_offsets(
                &self.row_offsets,
                effective_scroll,
                vp_h,
                2,
            ),
        };

        let resolved_theme = crate::theme::current_resolved_theme();
        let colors = ListRowColors::from_theme(resolved_theme);

        let mut content = Column::new().width(Length::Fill);
        // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾をまたいだ際に
        // Column の子インデックスがズレて EllipsizedText のキャッシュが無効化されるのを防ぐ。
        content = content.push(Space::new().height(top_spacer));

        for row_item in &self.cached_rows[first_idx..last_idx] {
            match row_item {
                FlatRow::SectionHeader(section) => {
                    let (title, open, msg) = match section {
                        RefSection::Local => (
                            format!("Local Branches ({})", self.filtered_local.len()),
                            self.local_open,
                            Message::ToggleLocal,
                        ),
                        RefSection::Remote => (
                            format!("Remote Branches ({})", self.filtered_remote.len()),
                            self.remote_open,
                            Message::ToggleRemote,
                        ),
                        RefSection::Tag => continue,
                    };
                    content = content.push(section_header(title, open, msg));
                }
                FlatRow::Item(section, idx, is_even) => match section {
                    RefSection::Local => {
                        content = content.push(self.view_local_row(
                            *idx,
                            &self.snapshot.local[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                    RefSection::Remote => {
                        content = content.push(self.view_remote_row(
                            *idx,
                            &self.snapshot.remote[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                    RefSection::Tag => {
                        content = content.push(self.view_tag_row(
                            *idx,
                            &self.snapshot.tags[*idx],
                            *is_even,
                            &colors,
                        ));
                    }
                },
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
        .id(self.current_scroll_id())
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

    /// ローカルブランチ行の UI を構築します。
    ///
    /// 左側: チェックアイコン（現在ブランチのみ） / ブランチ名 / `remote deleted` バッジ /
    ///       アップストリームツールチップ付き地球アイコン / ahead・behind バッジ
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_local_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Local, name)) if name == &item.name);

        let icon_el: Element<'a, Message> = if item.is_current {
            container(
                text(ICON_CHECK)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.branch_current),
            )
            .width(18.0)
            .center_x(18.0)
            .into()
        } else {
            Space::new().width(18.0).into()
        };

        let name_text = ellipsized_text(&item.name)
            .size(13.0)
            .width(Length::Fill)
            .color(if item.is_current {
                colors.branch_current
            } else {
                colors.text_primary
            });

        let mut left = row![icon_el, name_text]
            .spacing(6)
            .width(Length::Fill)
            .align_y(Alignment::Center);

        if item.is_gone {
            left = left.push(badge_container(
                text("remote deleted").size(11),
                colors.badge_warning_bg,
            ));
        } else if let Some(upstream) = &item.upstream {
            let globe_icon = container(
                text(ICON_GLOBE)
                    .font(ICON_FONT)
                    .size(12)
                    .color(colors.git_renamed),
            )
            .width(20.0)
            .height(ROW_HEIGHT)
            .center_x(20.0)
            .center_y(ROW_HEIGHT);
            left = left.push(crate::views::lazy_info_tooltip(
                globe_icon,
                format!("Upstream: {upstream}"),
            ));
            if let Some(badge) = crate::views::ahead_behind_badge(
                item.ahead as usize,
                item.behind as usize,
            ) {
                left = left.push(badge);
            }
        }

        ref_row_container(
            row![left, row_meta(item, colors)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            is_selected,
            is_even,
            RefSection::Local,
            idx,
        )
    }

    /// リモート追跡ブランチ行の UI を構築します。
    ///
    /// 左側: 地球アイコン / リモートブランチ名
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_remote_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Remote, name)) if name == &item.name);

        let left = row![
            container(
                text(ICON_GLOBE)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.git_renamed),
            )
            .width(18.0)
            .center_x(18.0),
            ellipsized_text(&item.name)
                .size(13.0)
                .width(Length::Fill)
                .color(colors.text_primary),
        ]
        .spacing(6)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        ref_row_container(
            row![left, row_meta(item, colors)]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Length::Fill),
            is_selected,
            is_even,
            RefSection::Remote,
            idx,
        )
    }

    /// タグ行の UI を構築します。
    ///
    /// 左側: タグアイコン / タグ名 / 注釈付きタグの場合は `i` アイコン（ホバーでツールチップ表示） / 未プッシュタグの場合は `local only` バッジ
    /// 右側: コミット短縮ハッシュと日時（`row_meta`）
    fn view_tag_row<'a>(
        &'a self,
        idx: usize,
        item: &'a RefItem,
        is_even: bool,
        colors: &ListRowColors,
    ) -> Element<'a, Message> {
        let is_selected =
            matches!(&self.selected_ref, Some((RefSection::Tag, name)) if name == &item.name);

        let mut left = row![
            container(
                text(ICON_TAG)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.text_warning),
            )
            .width(18.0)
            .center_x(18.0),
            ellipsized_text(&item.name)
                .size(13.0)
                .width(Length::Fill)
                .color(colors.text_primary),
        ]
        .spacing(6)
        .width(Length::Fill)
        .align_y(Alignment::Center);

        if let Some(annotation) = &item.annotation {
            let info_icon = container(
                text(ICON_INFO)
                    .font(ICON_FONT)
                    .size(13)
                    .color(colors.text_muted),
            )
            .width(22.0)
            .height(ROW_HEIGHT)
            .center_x(22.0)
            .center_y(ROW_HEIGHT);
            left = left.push(crate::views::lazy_info_tooltip(
                info_icon,
                annotation.as_str(),
            ));
        }

        if item.is_unpushed_tag {
            left = left.push(badge_container(
                text("local only").size(11),
                colors.badge_neutral_bg,
            ));
        }

        let row_content: Element<'a, Message> = row![left, row_meta(item, colors)]
            .spacing(8)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .into();

        ref_row_container(
            row_content,
            is_selected,
            is_even,
            RefSection::Tag,
            idx,
        )
    }

    /// 右クリックコンテキストメニューのオーバーレイ UI を構築します。
    ///
    /// `menu.section`（Local / Remote / Tag）に応じて利用可能な操作項目を動的に組み立て、
    /// ウィンドウ端からはみ出さないように座標をクランプして配置します。
    /// メニュー外クリックで閉じるための透明 `mouse_area` で画面全体を覆います。
    fn view_context_menu<'a>(
        &'a self,
        menu: &'a ContextMenuState,
        locked: bool,
    ) -> Element<'a, Message> {
        let mut items = Column::new().spacing(2).width(260.0);

        if locked {
            items = items
                .push(
                    container(
                        text(tr(self.lang, TextKey::SpecialStatusLocked))
                            .size(12)
                            .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextWarning)),
                    )
                    .padding([4, 8]),
                )
                .push(rule::horizontal(1));
        }

        let current_branch = self
            .snapshot
            .local
            .iter()
            .find(|b| b.is_current)
            .map(|b| b.name.as_str());

        match menu.section {
            RefSection::Local => {
                if let Some(item) = self
                    .snapshot
                    .local
                    .iter()
                    .find(|b| b.name == menu.item_name)
                {
                    let can_switch = !item.is_current && !locked;
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        "Switch",
                        can_switch.then(|| Message::SwitchLocal(item.name.clone())),
                    ));

                    let behind_upstream = if item.behind >= 1 {
                        item.upstream.as_ref().map(|u| (u.clone(), item.behind))
                    } else {
                        None
                    };
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        "Create new branch...",
                        (!locked).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/heads/{}", item.name),
                            behind_upstream,
                            force_no_track: false,
                        }),
                    ));

                    let can_pull = item.is_current && item.upstream.is_some() && !locked;
                    items = items.push(menu_item(
                        icons::DOWNLOAD,
                        "Pull...",
                        can_pull.then_some(Message::OpenPullDialog),
                    ));

                    let can_ff = !item.is_current
                        && item.upstream.is_some()
                        && item.ahead == 0
                        && item.behind >= 1
                        && !locked;
                    items = items.push(menu_item(
                        icons::DOWNLOAD,
                        tr(self.lang, TextKey::FastForwardPull),
                        can_ff.then(|| Message::FastForwardPull(item.name.clone())),
                    ));

                    let can_push = item.is_current && !locked;
                    items = items.push(menu_item(
                        icons::CLOUD_UPLOAD,
                        "Push...",
                        can_push.then_some(Message::OpenPushDialog),
                    ));

                    let merge_label = merge_into_label(current_branch);
                    let can_merge = !item.is_current && current_branch.is_some() && !locked;
                    items = items.push(menu_item(
                        icons::MERGE,
                        merge_label,
                        can_merge.then(|| Message::OpenMerge(format!("refs/heads/{}", item.name))),
                    ));

                    items = items.push(menu_item(
                        icons::LOG,
                        "Log",
                        (!locked).then(|| Message::OpenLog(item.name.clone())),
                    ));

                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Name",
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Commit Info",
                        Some(Message::CopyCommitInfo(format!("refs/heads/{}", item.name))),
                    ));

                    items = items.push(rule::horizontal(1));

                    let can_rename = item.name != "main"
                        && item.name != "master"
                        && (item.upstream.is_none() || item.is_gone)
                        && !locked;
                    items = items.push(menu_item(
                        icons::PENCIL,
                        "Rename",
                        can_rename.then(|| Message::OpenRenameBranch(item.name.clone())),
                    ));

                    let can_delete = !item.is_current && !locked;
                    items = items.push(menu_item(
                        icons::TRASH,
                        "Delete",
                        can_delete.then(|| Message::RequestDeleteLocalBranch(item.name.clone())),
                    ));
                }
            }
            RefSection::Remote => {
                if let Some(item) = self
                    .snapshot
                    .remote
                    .iter()
                    .find(|b| b.name == menu.item_name)
                {
                    let local_short = item
                        .name
                        .split_once('/')
                        .map(|(_, b)| b)
                        .unwrap_or(&item.name);
                    let already_tracked_or_exists = self.snapshot.local.iter().any(|b| {
                        b.upstream.as_deref() == Some(item.name.as_str()) || b.name == local_short
                    });

                    let can_track = !already_tracked_or_exists && !locked;
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        "Switch (Create local track)",
                        can_track.then(|| Message::SwitchRemote(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        tr(self.lang, TextKey::CreateLocalBranchNoSwitch),
                        can_track.then(|| {
                            Message::CreateLocalBranch(local_short.to_string(), item.name.clone())
                        }),
                    ));
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        "Create new branch...",
                        (!locked).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/remotes/{}", item.name),
                            behind_upstream: None,
                            force_no_track: true,
                        }),
                    ));

                    let merge_label = merge_into_label(current_branch);
                    items = items.push(menu_item(
                        icons::MERGE,
                        merge_label,
                        (current_branch.is_some() && !locked)
                            .then(|| Message::OpenMerge(format!("refs/remotes/{}", item.name))),
                    ));

                    items = items.push(menu_item(
                        icons::LOG,
                        "Log",
                        (!locked).then(|| Message::OpenLog(item.name.clone())),
                    ));

                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Name",
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Commit Info",
                        Some(Message::CopyCommitInfo(format!("refs/remotes/{}", item.name))),
                    ));

                    items = items.push(rule::horizontal(1));

                    let branch_part = item
                        .name
                        .split_once('/')
                        .map(|(_, b)| b)
                        .unwrap_or(&item.name);
                    let is_init_default = self
                        .snapshot
                        .init_default_branch
                        .as_deref()
                        .is_some_and(|d| d == branch_part);
                    let is_protected = self.snapshot.protected_remote_branches.contains(&item.name);
                    let can_delete_remote = !item.name.ends_with("/HEAD")
                        && branch_part != "main"
                        && branch_part != "master"
                        && !is_init_default
                        && !is_protected
                        && !locked;
                    items = items.push(menu_item(
                        icons::TRASH,
                        "Delete",
                        can_delete_remote.then(|| Message::DeleteRemoteBranch(item.name.clone())),
                    ));
                }
            }
            RefSection::Tag => {
                if let Some(item) = self
                    .snapshot
                    .tags
                    .iter()
                    .find(|t| t.name == menu.item_name)
                {
                    items = items.push(menu_item(
                        icons::GIT_BRANCH,
                        "Create new branch...",
                        (!locked).then(|| Message::OpenCreateBranch {
                            base_ref: format!("refs/tags/{}", item.name),
                            behind_upstream: None,
                            force_no_track: false,
                        }),
                    ));
                    items = items.push(menu_item(
                        icons::SWAP_HORIZONTAL,
                        tr(self.lang, TextKey::SwitchDetachedPreview),
                        (!locked).then(|| Message::SwitchTag(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CLOUD_UPLOAD,
                        "Push to remote",
                        (item.is_unpushed_tag && !locked)
                            .then(|| Message::PushTag(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Name",
                        Some(Message::CopyName(item.name.clone())),
                    ));
                    items = items.push(menu_item(
                        icons::CONTENT_COPY,
                        "Copy Commit Info",
                        Some(Message::CopyCommitInfo(format!("refs/tags/{}", item.name))),
                    ));
                    items = items.push(rule::horizontal(1));
                    items = items.push(menu_item(
                        icons::TRASH,
                        "Delete",
                        (!locked)
                            .then(|| Message::RequestDeleteTag(item.name.clone(), item.is_unpushed_tag)),
                    ));
                }
            }
        }

        let card = container(items)
            .padding(4)
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::MenuBg.from_iced(theme))),
                border: Border {
                    color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            });

        let menu_height_est = match menu.section {
            RefSection::Local => 380.0,
            RefSection::Remote => 290.0,
            RefSection::Tag => 200.0,
        } + if locked { 35.0 } else { 0.0 };
        let x = menu
            .position
            .x
            .min((self.window_size.width - 280.0).max(8.0))
            .max(8.0);
        let y = menu
            .position
            .y
            .min((self.window_size.height - menu_height_est).max(8.0))
            .max(8.0);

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

    /// 新規ブランチ作成モーダルダイアログの UI を構築します。
    ///
    /// ベース参照名、アップストリーム遅延警告（該当時）、ブランチ名入力欄、
    /// 作成後すぐ切り替えるかのチェックボックス、Create / Cancel ボタンを配置します。
    fn view_create_modal<'a>(&'a self, d: &'a CreateBranchDialogState) -> Element<'a, Message> {
        let can_ok = !d.name.trim().is_empty();
        let ok_btn = button(text(tr(self.lang, TextKey::CreateButton)).size(13)).padding([6, 14]);
        let ok_btn = if can_ok {
            ok_btn.on_press(Message::ConfirmCreateBranch)
        } else {
            ok_btn
        };

        let base_display = d
            .base_ref
            .strip_prefix("refs/heads/")
            .or_else(|| d.base_ref.strip_prefix("refs/remotes/"))
            .or_else(|| d.base_ref.strip_prefix("refs/tags/"))
            .unwrap_or(&d.base_ref);

        let resolved_theme = crate::theme::current_resolved_theme();
        let base_label: Element<'a, Message> = {
            let label = row![
                text(format!("Base: {base_display}"))
                    .size(12)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextSecondary,
                    )),
                text(ICON_INFO)
                    .font(ICON_FONT)
                    .size(12)
                    .color(crate::theme::color(
                        resolved_theme,
                        crate::theme::ColorKey::TextSecondary,
                    )),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            if let Some(tip) = &d.base_tooltip {
                crate::views::info_tooltip(label, tip.as_str())
            } else {
                label.into()
            }
        };

        let mut col = column![
            text(tr(self.lang, TextKey::CreateNewBranchTitle)).size(16),
            base_label,
        ]
        .spacing(10)
        .width(440);

        if let Some((upstream, behind)) = &d.behind_upstream {
            col = col.push(badge_container(
                row![
                    text(ICON_WARNING).font(ICON_FONT).size(12),
                    text(tr_behind_warning(self.lang, base_display, *behind)).size(12),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
            ));
            col = col.push(
                checkbox(d.use_upstream)
                    .label(tr_use_upstream_latest(self.lang, upstream))
                    .on_toggle(Message::CreateBranchUseUpstreamToggled)
                    .size(15)
                    .text_size(13),
            );
        }

        col = col.push(
            row![
                text(tr(self.lang, TextKey::BranchNameLabel)).size(13),
                text_input("New branch name", &d.name)
                    .on_input(Message::CreateBranchNameChanged)
                    .on_submit(Message::ConfirmCreateBranch)
                    .size(13)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        col = col.push(
            checkbox(d.switch_after_create)
                .label(tr(self.lang, TextKey::SwitchAfterCreate))
                .on_toggle(Message::CreateBranchSwitchToggled)
                .size(15)
                .text_size(13),
        );
        col = col.push(
            row![
                space::horizontal(),
                ok_btn,
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::CancelCreateBranch),
            ]
            .spacing(8),
        );

        modal_backdrop(col)
    }

    /// ブランチリネームモーダルダイアログの UI を構築します。
    fn view_rename_modal<'a>(&'a self, d: &'a RenameDialogState) -> Element<'a, Message> {
        let can_ok = !d.new_name.trim().is_empty() && d.new_name.trim() != d.old_name;
        let ok_btn = button(text(tr(self.lang, TextKey::RenameButton)).size(13)).padding([6, 14]);
        let ok_btn = if can_ok {
            ok_btn.on_press(Message::ConfirmRenameBranch)
        } else {
            ok_btn
        };

        modal_backdrop(
            column![
                text(tr(self.lang, TextKey::RenameBranchTitle)).size(16),
                text(format!("From: {}", d.old_name))
                    .size(12)
                    .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextSecondary)),
                row![
                    text(tr(self.lang, TextKey::NewNameLabel)).size(13),
                    text_input("New branch name", &d.new_name)
                        .on_input(Message::RenameNewNameChanged)
                        .on_submit(Message::ConfirmRenameBranch)
                        .size(13)
                        .width(Length::Fill),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                row![
                    space::horizontal(),
                    ok_btn,
                    button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                        .padding([6, 14])
                        .on_press(Message::CancelRenameBranch),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .width(420),
        )
    }

    /// ブランチ / タグ削除確認モーダルダイアログの UI を構築します。
    ///
    /// 通常削除（`-d`）、強制削除（`-D`）、タグ削除（リモート同時削除チェック付き）の
    /// 3パターンを切り替えて表示します。
    fn view_delete_modal<'a>(&'a self, d: &'a DeleteConfirmKind) -> Element<'a, Message> {
        let mut col = Column::new().spacing(12).width(440);
        match d {
            DeleteConfirmKind::FetchAllBranches(remote) => {
                col = col.push(text(tr(self.lang, TextKey::FetchAllBranchesTitle)).size(16));
                col = col.push(text(tr_fetch_all_branches_confirm(self.lang, remote)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::FetchAllBranchesConfirmButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::LocalBranchSafe(branch) => {
                col = col.push(text(tr(self.lang, TextKey::DeleteBranchTitle)).size(16));
                col = col.push(text(tr_delete_branch_confirm(self.lang, branch)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::LocalBranchForce(branch) => {
                col = col.push(
                    text(tr(self.lang, TextKey::ForceDeleteBranchTitle))
                        .size(16)
                        .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextError)),
                );
                col = col.push(text(tr_force_delete_branch_confirm(self.lang, branch)).size(13));
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::ForceDeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
            DeleteConfirmKind::Tag {
                name,
                can_delete_remote,
                remote_name,
                delete_remote,
            } => {
                col = col.push(text(tr(self.lang, TextKey::DeleteTagTitle)).size(16));
                col = col.push(
                    text(tr(self.lang, TextKey::ConfirmDeleteTag).replace("{name}", name)).size(13),
                );
                if *can_delete_remote {
                    let r_label = remote_name.as_deref().unwrap_or("origin");
                    col = col.push(
                        checkbox(*delete_remote)
                            .label(
                                tr(self.lang, TextKey::DeleteTagAlsoRemote)
                                    .replace("{remote}", r_label),
                            )
                            .on_toggle(Message::DeleteTagRemoteToggled)
                            .size(15)
                            .text_size(13),
                    );
                }
                col = col.push(
                    row![
                        space::horizontal(),
                        button(text(tr(self.lang, TextKey::DeleteButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::ConfirmDelete),
                        button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                            .padding([6, 14])
                            .on_press(Message::CancelDelete),
                    ]
                    .spacing(8),
                );
            }
        }
        modal_backdrop(col)
    }

    /// エラーメッセージ表示用モーダルダイアログの UI を構築します（Copy / Close ボタン付き）。
    fn view_error_modal<'a>(&'a self, err: &'a str) -> Element<'a, Message> {
        crate::views::message_modal(
            crate::views::ModalSeverity::Error,
            tr(self.lang, TextKey::OperationFailedTitle),
            scrollable(text(err).size(13)).height(Length::Fixed(120.0)),
            460.0,
            Some(crate::views::ModalCopy {
                tooltip_label: tr(self.lang, TextKey::CopyButton),
                on_press: Message::CopyError,
            }),
            vec![
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .padding([6, 16])
                    .on_press(Message::DismissError)
                    .into(),
            ],
            Message::NoOp,
        )
    }
}

/// `CursorMoved` を座標保存のみに留めて再描画を抑止するイベントフィルタ。
fn listen_events(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            crate::views::store_last_cursor(position);
            None
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
        _ => None,
    }
}

/// タブバー用の切り替えボタンを構築します（アクティブ状態に応じて背景色・枠線を変更）。
fn tab_button<'a>(
    icon: &'static str,
    label: String,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    button(
        row![
            text(icon).font(ICON_FONT).size(13),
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

/// コンテキストメニューの1項目を構築します。`on_press` が `None` の場合は無効状態（グレーアウト）で描画します。
fn menu_item<'a>(
    icon: char,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if let Some(msg) = on_press {
        icon_menu_button(icon, label, msg)
    } else {
        let icon_box = container(
            text(icon.to_string())
                .font(ICON_FONT)
                .size(13)
                .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextDisabled)),
        )
        .width(22.0)
        .center_x(22.0);
        let label_text = text(label.into())
            .size(13)
            .color(crate::theme::color(crate::theme::current_resolved_theme(), crate::theme::ColorKey::TextDisabled));

        container(
            row![icon_box, label_text]
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .width(Length::Fill)
        .padding([4, 8])
        .into()
    }
}

/// 折りたたみ可能なセクションヘッダー行（Local Branches / Remote Branches）を構築します。
fn section_header<'a>(title: String, open: bool, on_toggle: Message) -> Element<'a, Message> {
    let icon = if open {
        ICON_CARET_DOWN
    } else {
        ICON_CARET_RIGHT
    };
    let toggle_btn = button(
        row![
            text(icon).font(ICON_FONT).size(11),
            text(title).size(13).font(crate::fonts::ui_bold_font()),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill),
    )
    .width(Length::Fill)
    .height(22.0)
    .padding([0, 4])
    .style(|theme, _status| button::Style {
        background: Some(Background::Color(Color::TRANSPARENT)),
        text_color: crate::theme::ColorKey::TextPrimary.from_iced(theme),
        ..Default::default()
    })
    .on_press(on_toggle);

    column![
        container(toggle_btn)
            .height(22.0)
            .width(Length::Fill)
            .align_y(Alignment::Center),
        Space::new().height(6.0),
    ]
    .width(Length::Fill)
    .height(HEADER_ROW_HEIGHT)
    .into()
}

/// リスト行描画で共通利用する解決済みテーマカラー群（`view_list()` ごとに1回だけ算出）。
struct ListRowColors {
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    text_warning: Color,
    branch_current: Color,
    git_renamed: Color,
    badge_warning_bg: Color,
    badge_neutral_bg: Color,
}

impl ListRowColors {
    fn from_theme(resolved_theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            text_primary: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary),
            text_secondary: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::TextSecondary,
            ),
            text_muted: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted),
            text_warning: crate::theme::color(resolved_theme, crate::theme::ColorKey::TextWarning),
            branch_current: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BranchCurrent,
            ),
            git_renamed: crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed),
            badge_warning_bg: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeWarningBg,
            ),
            badge_neutral_bg: crate::theme::color(
                resolved_theme,
                crate::theme::ColorKey::BadgeNeutralBg,
            ),
        }
    }
}

/// 各行の右端に配置するメタ情報（短縮コミットハッシュ + コミット日時）を構築します。
fn row_meta<'a>(item: &'a RefItem, colors: &ListRowColors) -> Element<'a, Message> {
    row![
        text(&item.short_hash)
            .font(crate::fonts::mono_font())
            .size(13)
            .wrapping(text::Wrapping::None)
            .color(colors.text_secondary),
        container(
            text(&item.date)
                .size(13)
                .wrapping(text::Wrapping::None)
                .color(colors.text_muted),
        )
        .width(155.0)
        .align_x(Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// コンテキストメニューの「Merge into '<current>'」ラベルを生成します（長いブランチ名は中央省略）。
fn merge_into_label(current_branch: Option<&str>) -> String {
    match current_branch {
        Some(cb) => format!("Merge into '{}'", middle_ellipsis(cb, 22)),
        None => "Merge into current".to_string(),
    }
}

/// 参照行の共通コンテナを構築します。選択状態・ホバー・ゼブラ背景と左クリック/右クリックイベントを付与します。
fn ref_row_container<'a>(
    content: impl Into<Element<'a, Message>>,
    selected: bool,
    is_even: bool,
    section: RefSection,
    idx: usize,
) -> Element<'a, Message> {
    let row_btn = button(content)
        .width(Length::Fill)
        .height(ROW_HEIGHT)
        .padding([2, 6])
        .style(move |theme, status| {
            crate::views::table_row_button_style(theme, status, selected, is_even)
        })
        .on_press(Message::RowClicked(section, idx));
    mouse_area(row_btn)
        .on_right_press(Message::RowRightClicked(section, idx))
        .into()
}

/// モーダルダイアログ用の共通背景オーバーレイ（半透明バックドロップ＋中央カード）を構築します。
fn modal_backdrop<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let card = container(content)
        .padding(18)
        .style(crate::views::card_container_style);

    crate::views::modal_backdrop(card, Message::NoOp)
}

/// 指定参照が指すコミット情報（フルハッシュ・日時・コミッター・件名1行目）を取得して整形します。
/// タグ参照の場合でも peeled commit を対象に取得します。
fn fetch_commit_info(working_dir: &Path, full_ref: &str) -> Result<String, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "log",
        "-1",
        "--format=%H%x1f%cd%x1f%cn <%ce>%x1f%s",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
        full_ref,
        "--",
    ])
    .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to execute git log -1: {e}"))?;
    if !out.status.success() {
        return Err(crate::git_runner::format_git_command_error(
            &out,
            &format!("git log -1 {full_ref}"),
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    format_commit_info(&stdout)
}

/// `git log -1 --format=%H%x1f%cd%x1f%cn <%ce>%x1f%s` の出力をコピー用テキストへ整形します。
fn format_commit_info(output: &str) -> Result<String, String> {
    let line = output.trim_matches(|c| c == '\r' || c == '\n');
    let mut parts = line.split('\x1f');
    let Some(hash) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("Commit info is empty".to_string());
    };
    let date = parts.next().map(str::trim).unwrap_or("");
    let committer = parts.next().map(str::trim).unwrap_or("");
    let subject = parts.next().map(str::trim).unwrap_or("");
    Ok(format!(
        "Commit: {hash}\nDate: {date}\nCommitter: {committer}\nMessage: {subject}"
    ))
}

/// ツールチップに表示するコミットメッセージ1行目の最大文字数。
const BASE_TOOLTIP_MSG_MAX_CHARS: usize = 80;

/// 指定参照が指すコミット情報（Author / フルハッシュ / 日時 / 件名1行目）をツールチップ用に取得します。
fn fetch_commit_tooltip(working_dir: &Path, full_ref: &str) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "log",
        "-1",
        "--date=format-local:%Y/%m/%d %H:%M:%S",
        "--format=%an%x1f%H%x1f%cd%x1f%s",
        full_ref,
        "--",
    ])
    .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    format_commit_tooltip(&stdout)
}

/// `git log -1 --format=%an%x1f%H%x1f%cd%x1f%s` の出力をツールチップ用テキストへ整形します。
fn format_commit_tooltip(output: &str) -> Option<String> {
    let line = output.trim_matches(|c| c == '\r' || c == '\n');
    let mut parts = line.split('\x1f');
    let author = crate::git_runner::sanitize_display_text(parts.next()?).replace('\n', " ");
    let full_hash = parts.next()?.trim();
    if full_hash.is_empty() {
        return None;
    }
    let date = parts.next()?.trim();
    let subject =
        crate::git_runner::sanitize_display_text(parts.next().unwrap_or("")).replace('\n', " ");
    let truncated_subject: String = if subject.chars().count() > BASE_TOOLTIP_MSG_MAX_CHARS {
        let s: String = subject.chars().take(BASE_TOOLTIP_MSG_MAX_CHARS).collect();
        format!("{s}...")
    } else {
        subject
    };
    Some(format!(
        "Author: {author}\nHash: {full_hash}\nDate: {date}\nMessage: {truncated_subject}"
    ))
}

/// デフォルトリモート名を取得します（`origin` 優先、なければ先頭リモート）。
fn default_remote_name(working_dir: &Path) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.arg("remote");
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let remotes: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if remotes.iter().any(|r| r == "origin") {
        Some("origin".to_string())
    } else {
        remotes.into_iter().next()
    }
}

/// リモートリポジトリ上のタグ一覧を取得します（未プッシュタグ判定用）。
fn fetch_remote_tags(working_dir: &Path, remote: &str) -> Option<HashSet<String>> {
    let mut cmd = new_git_command(working_dir, false);
    suppress_askpass_git_env(&mut cmd);
    cmd.args(["ls-remote", "--tags", "--", remote])
        .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut set = HashSet::new();
    for line in text.lines() {
        if let Some((_, r)) = line.split_once('\t')
            && let Some(tag) = r.strip_prefix("refs/tags/") {
                let tag_name = tag.strip_suffix("^{}").unwrap_or(tag);
                set.insert(tag_name.to_string());
            }
    }
    Some(set)
}

/// `git for-each-ref` 等を実行して参照一覧スナップショットを構築します。
pub fn load_branch_tag_snapshot(working_dir: &Path) -> Result<BranchTagSnapshot, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args([
        "for-each-ref",
        "--sort=refname",
        "--format=%(HEAD)%1f%(refname)%1f%(if)%(*objectname)%(then)%(*objectname:short)%(else)%(objectname:short)%(end)%1f%(if)%(*committerdate)%(then)%(*committerdate:format-local:%Y/%m/%d %H:%M:%S)%(else)%(committerdate:format-local:%Y/%m/%d %H:%M:%S)%(end)%1f%(upstream)%1f%(upstream:track)%1f%(symref)%1f%(objecttype)%1f%(taggername)%1f%(taggerdate:format-local:%Y/%m/%d %H:%M:%S)%1f%(contents)%1e",
        "--",
        "refs/heads",
        "refs/remotes",
        "refs/tags",
    ]);
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to execute git for-each-ref: {e}"))?;
    if !out.status.success() {
        return Err(crate::git_runner::format_git_command_error(
            &out,
            "git for-each-ref",
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut snap = parse_for_each_ref(&stdout);
    snap.repo_warning = detect_repo_warning(working_dir);
    snap.detached_head_label = detect_detached_head(working_dir, &snap);
    snap.init_default_branch = read_init_default_branch(working_dir);
    snap.default_remote = default_remote_name(working_dir);
    snap.single_branch_remote =
        detect_single_branch_remote(working_dir, snap.default_remote.as_deref());
    sort_snapshot_refs(&mut snap);
    Ok(snap)
}

/// `.git` ディレクトリ内の状態ファイルを確認し、マージ/リベース等の進行中ステータスを検出します。
fn detect_repo_warning(working_dir: &Path) -> Option<&'static str> {
    let git_dir = resolve_git_dir(working_dir)?;
    if git_dir.join("MERGE_HEAD").exists() {
        Some("MERGING")
    } else if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        Some("REBASING")
    } else if git_dir.join("CHERRY_PICK_HEAD").exists() {
        Some("CHERRY-PICKING")
    } else if git_dir.join("REVERT_HEAD").exists() {
        Some("REVERTING")
    } else {
        None
    }
}

/// どのローカルブランチもカレントでない場合（Detached HEAD）に `HEAD` の短縮ハッシュを返します。
fn detect_detached_head(working_dir: &Path, snap: &BranchTagSnapshot) -> Option<String> {
    if snap.local.iter().any(|b| b.is_current) {
        return None;
    }
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["rev-parse", "--short", "HEAD"]);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let hash = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if hash.is_empty() {
        None
    } else {
        Some(hash)
    }
}

/// 指定リモートの `remote.<remote>.fetch` が single-branch 設定かどうかを判定します。
/// `remote.<remote>.fetch` が未設定（空・終了コード 1 等）でも、`remote.<remote>.url` が
/// 非空で存在する場合はタグ指定の `--single-branch` クローン等とみなして `Some(remote)` を返します。
fn detect_single_branch_remote(working_dir: &Path, remote: Option<&str>) -> Option<String> {
    let remote = remote?;
    if validate_remote_name(remote).is_err() {
        return None;
    }
    let fetch_key = format!("remote.{remote}.fetch");
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["config", "--get-all", &fetch_key]);
    let out = cmd.output().ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || stdout.trim().is_empty() {
        let url_key = format!("remote.{remote}.url");
        let mut url_cmd = new_git_command(working_dir, false);
        url_cmd.args(["config", "--get", &url_key]);
        let url_out = url_cmd.output().ok()?;
        if !url_out.status.success() {
            return None;
        }
        let url = String::from_utf8_lossy(&url_out.stdout);
        return if url.trim().is_empty() {
            None
        } else {
            Some(remote.to_string())
        };
    }
    if is_single_branch_fetch_spec(&stdout) {
        Some(remote.to_string())
    } else {
        None
    }
}

/// `git config --get-all remote.<remote>.fetch` の出力から、
/// `refs/heads/*` ワイルドカードを含まず個別 `refs/heads/` または `refs/tags/` refspec のみを持つか判定します。
pub(crate) fn is_single_branch_fetch_spec(output: &str) -> bool {
    let mut has_specific_ref = false;
    for raw in output.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let spec = line.strip_prefix('+').unwrap_or(line);
        let src = spec.split(':').next().unwrap_or("");
        if src == "refs/heads/*" {
            return false;
        }
        if (src.starts_with("refs/heads/") || src.starts_with("refs/tags/")) && !src.contains('*') {
            has_specific_ref = true;
        }
    }
    has_specific_ref
}

/// `git config --get init.defaultBranch` からデフォルトブランチ名を取得します。
fn read_init_default_branch(working_dir: &Path) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["config", "--get", "init.defaultBranch"]);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

/// `git for-each-ref` 出力をパースして `BranchTagSnapshot` を構築します。
pub fn parse_for_each_ref(output: &str) -> BranchTagSnapshot {
    let mut snap = BranchTagSnapshot::default();
    if output.contains('\x1e') {
        for line in output.split('\x1e') {
            parse_for_each_ref_record(line, &mut snap);
        }
    } else {
        for line in output.lines() {
            parse_for_each_ref_record(line, &mut snap);
        }
    }
    sort_snapshot_refs(&mut snap);
    snap
}

/// `git for-each-ref` の単一レコードをイテレータ走査でパースし、`Vec` アロケーションなしで `snap` に追加します。
fn parse_for_each_ref_record(record: &str, snap: &mut BranchTagSnapshot) {
    let line = record.trim_matches(|c| c == '\r' || c == '\n');
    if line.trim().is_empty() {
        return;
    }
    let mut parts = line.split('\x1f');
    let Some(head_raw) = parts.next() else {
        return;
    };
    let Some(full_ref_raw) = parts.next() else {
        return;
    };
    let Some(short_hash_raw) = parts.next() else {
        return;
    };
    let Some(date_raw) = parts.next() else {
        return;
    };

    let is_current = head_raw.trim() == "*";
    let full_ref = full_ref_raw.trim();
    let short_hash = short_hash_raw.trim().to_string();
    let date = date_raw.trim().to_string();
    let upstream_raw = parts.next().map(str::trim).unwrap_or("");
    let track_raw = parts.next().map(str::trim).unwrap_or("");
    let symref_raw = parts.next().map(str::trim).unwrap_or("");
    let obj_type = parts.next().map(str::trim).unwrap_or("");
    let tagger = parts.next().map(str::trim).unwrap_or("");
    let tagger_date = parts.next().map(str::trim).unwrap_or("");
    let contents = parts.next().map(str::trim).unwrap_or("");

    let is_gone = track_raw.contains("[gone]");
    let upstream_norm = upstream_raw
        .strip_prefix("refs/remotes/")
        .or_else(|| upstream_raw.strip_prefix("refs/heads/"))
        .unwrap_or(upstream_raw);
    let symref_norm = symref_raw
        .strip_prefix("refs/remotes/")
        .or_else(|| symref_raw.strip_prefix("refs/heads/"))
        .unwrap_or(symref_raw);
    let upstream = if upstream_norm.is_empty() || is_gone {
        None
    } else {
        Some(upstream_norm.to_string())
    };
    let (ahead, behind) = parse_track_counts(track_raw);

    if let Some(name) = full_ref.strip_prefix("refs/heads/") {
        snap.local.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current,
            upstream,
            is_gone,
            ahead,
            behind,
            is_unpushed_tag: false,
            annotation: None,
        });
    } else if let Some(name) = full_ref.strip_prefix("refs/remotes/") {
        if name.ends_with("/HEAD") {
            if !symref_norm.is_empty() {
                snap.protected_remote_branches
                    .insert(symref_norm.to_string());
            }
            return;
        }
        snap.remote.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current: false,
            upstream: None,
            is_gone: false,
            ahead: 0,
            behind: 0,
            is_unpushed_tag: false,
            annotation: None,
        });
    } else if let Some(name) = full_ref.strip_prefix("refs/tags/") {
        let annotation = if obj_type == "tag" {
            format_tag_annotation(tagger, tagger_date, contents)
        } else {
            None
        };
        snap.tags.push(RefItem {
            name: name.to_string(),
            short_hash,
            date,
            is_current: false,
            upstream: None,
            is_gone: false,
            ahead: 0,
            behind: 0,
            is_unpushed_tag: false,
            annotation,
        });
    }
}

/// 参照名を自然順（Natural Sort）＋大文字・小文字非区別の昇順（同値時は元の文字列順）で比較します。
///
/// - 連続する ASCII 数字列（`0`–`9`）は先頭ゼロを除いた桁数・辞書順で数値比較するため、
///   `u64` / `u128` を超える長い数字列でもオーバーフローせず安全に比較できます。
/// - 非数値文字は `to_ascii_lowercase()` で大文字・小文字を区別せず比較します。
fn cmp_ref_name(a: &str, b: &str) -> std::cmp::Ordering {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Token<'a> {
        Num(&'a str),
        Char(char),
    }

    fn next_token<'a>(s: &'a str) -> Option<(Token<'a>, &'a str)> {
        let first = s.chars().next()?;
        if first.is_ascii_digit() {
            let num_end = s
                .char_indices()
                .find(|&(_, c)| !c.is_ascii_digit())
                .map_or(s.len(), |(idx, _)| idx);
            let digits = &s[..num_end];
            let trimmed = digits.trim_start_matches('0');
            Some((Token::Num(trimmed), &s[num_end..]))
        } else {
            let next_idx = first.len_utf8();
            Some((Token::Char(first.to_ascii_lowercase()), &s[next_idx..]))
        }
    }

    let mut rem_a = a;
    let mut rem_b = b;
    loop {
        match (next_token(rem_a), next_token(rem_b)) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some((tok_a, rest_a)), Some((tok_b, rest_b))) => {
                let ord = match (tok_a, tok_b) {
                    (Token::Num(na), Token::Num(nb)) => na.len().cmp(&nb.len()).then_with(|| na.cmp(nb)),
                    (Token::Char(ca), Token::Char(cb)) => ca.cmp(&cb),
                    (Token::Num(_), Token::Char(cb)) => '0'.cmp(&cb),
                    (Token::Char(ca), Token::Num(_)) => ca.cmp(&'0'),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
                rem_a = rest_a;
                rem_b = rest_b;
            }
        }
    }
}

/// `snap.local` の先頭に配置するデフォルトブランチ名を判定します。
///
/// 優先順:
/// 1. `<default_remote>/HEAD`（`protected_remote_branches`）の参照先
/// 2. `init.defaultBranch`
/// 3. `main` / `master`
fn resolve_default_local_branch(snap: &BranchTagSnapshot) -> Option<String> {
    let has_local = |name: &str| snap.local.iter().any(|b| b.name == name);

    if let Some(remote) = &snap.default_remote {
        let prefix = format!("{remote}/");
        let mut candidates: Vec<&str> = snap
            .protected_remote_branches
            .iter()
            .filter_map(|r| r.strip_prefix(&prefix))
            .filter(|name| has_local(name))
            .collect();
        candidates.sort_by(|a, b| cmp_ref_name(a, b));
        if let Some(found) = candidates.first() {
            return Some((*found).to_string());
        }
    }

    let mut fallback_remote_heads: Vec<&str> = snap
        .protected_remote_branches
        .iter()
        .filter_map(|r| r.split_once('/').map(|(_, branch)| branch))
        .filter(|name| has_local(name))
        .collect();
    fallback_remote_heads.sort_by(|a, b| cmp_ref_name(a, b));
    if let Some(found) = fallback_remote_heads.first() {
        return Some((*found).to_string());
    }

    if let Some(init_def) = &snap.init_default_branch
        && has_local(init_def) {
            return Some(init_def.clone());
        }

    for candidate in ["main", "master"] {
        if has_local(candidate) {
            return Some(candidate.to_string());
        }
    }

    None
}

/// `BranchTagSnapshot` 内のローカル（デフォルトブランチ先頭＋自然順昇順）・リモート（自然順昇順）・タグ（自然順降順）をソートします。
fn sort_snapshot_refs(snap: &mut BranchTagSnapshot) {
    let default_local = resolve_default_local_branch(snap);
    snap.local.sort_by(|a, b| {
        let a_def = default_local.as_deref() == Some(a.name.as_str());
        let b_def = default_local.as_deref() == Some(b.name.as_str());
        b_def
            .cmp(&a_def)
            .then_with(|| cmp_ref_name(&a.name, &b.name))
    });
    snap.remote.sort_by(|a, b| cmp_ref_name(&a.name, &b.name));
    snap.tags.sort_by(|a, b| cmp_ref_name(&b.name, &a.name));
}

/// 注釈付きタグのタガー名・日時・メッセージ本文をツールチップ表示用に整形します（最大12行）。
fn format_tag_annotation(tagger: &str, tagger_date: &str, contents: &str) -> Option<String> {
    let mut lines = Vec::new();
    if !tagger.is_empty() || !tagger_date.is_empty() {
        let header = match (tagger.is_empty(), tagger_date.is_empty()) {
            (false, false) => format!("Tagger: {tagger} ({tagger_date})"),
            (false, true) => format!("Tagger: {tagger}"),
            (true, false) => format!("Date: {tagger_date}"),
            (true, true) => String::new(),
        };
        if !header.is_empty() {
            lines.push(header);
        }
    }
    let body = contents.trim();
    if !body.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        for line in body.lines().take(12) {
            lines.push(line.to_string());
        }
        if body.lines().count() > 12 {
            lines.push("...".to_string());
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

/// `%(upstream:track)` 文字列から `(ahead, behind)` を抽出します。
pub fn parse_track_counts(track: &str) -> (u32, u32) {
    let mut ahead = 0;
    let mut behind = 0;
    let inner = track.trim().trim_start_matches('[').trim_end_matches(']');
    for part in inner.split(',') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("ahead ") {
            if let Ok(n) = rest.trim().parse::<u32>() {
                ahead = n;
            }
        } else if let Some(rest) = p.strip_prefix("behind ")
            && let Ok(n) = rest.trim().parse::<u32>() {
                behind = n;
            }
    }
    (ahead, behind)
}

/// `git branch -d` のエラー出力が未マージによる失敗かどうかを判定します（大文字・小文字非区別）。
fn is_not_fully_merged_error(err: &str) -> bool {
    err.to_ascii_lowercase().contains("not fully merged")
}

/// 失敗した Git コマンド出力からエラーメッセージを構築します。
///
/// `stderr` が空の場合は `stdout` へ、さらに空の場合は終了コード付きのメッセージへフォールバックします。
fn format_git_failure_message(
    cmd_str: &str,
    stdout: &[u8],
    stderr: &[u8],
    exit_code: Option<i32>,
) -> String {
    crate::git_runner::format_git_output_error(stderr, stdout, exit_code, cmd_str)
}

/// 大文字・小文字を区別しない部分一致検索（`needle_lower` は事前小文字化済み）。
///
/// 双方 ASCII の場合はヒープアロケーションなしで比較し、非 ASCII を含む場合のみ `to_lowercase()` へフォールバックします。
#[inline]
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    haystack.to_lowercase().contains(needle_lower)
}

/// 指定文字数を超える文字列を中央省略（`head...tail`）形式に整形します。
fn middle_ellipsis(s: &str, max_chars: usize) -> Cow<'_, str> {
    // UTF-8 の文字数は常にバイト長以下であるため、s.len() <= max_chars なら全文字走査不要
    if max_chars < 5 || s.len() <= max_chars {
        return Cow::Borrowed(s);
    }
    let char_count = s.chars().count();
    if char_count <= max_chars {
        return Cow::Borrowed(s);
    }
    let keep = (max_chars - 3) / 2;
    let head_end = s
        .char_indices()
        .nth(keep)
        .map_or(s.len(), |(idx, _)| idx);
    let tail_start = s
        .char_indices()
        .nth(char_count - keep)
        .map_or(s.len(), |(idx, _)| idx);
    Cow::Owned(format!("{}...{}", &s[..head_end], &s[tail_start..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_test_view() -> BranchTagView {
        BranchTagView {
            working_dir: PathBuf::from("."),
            working_dir_display: ".".to_string(),
            lang: Lang::En,
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            search_query: String::new(),
            active_tab: ActiveTab::Branches,
            snapshot: BranchTagSnapshot::default(),
            loading: true,
            local_open: true,
            remote_open: true,
            request_id: 0,
            rename_dialog: None,
            create_dialog: None,
            delete_dialog: None,
            error_dialog: None,
            selected_ref: None,
            context_menu: None,
            branches_scroll_id: iced::widget::Id::unique(),
            tags_scroll_id: iced::widget::Id::unique(),
            branches_scroll_offset: 0.0,
            tags_scroll_offset: 0.0,
            list_viewport_height: 500.0,
            filtered_local: Vec::new(),
            filtered_remote: Vec::new(),
            filtered_tags: Vec::new(),
            cached_rows: Vec::new(),
            row_offsets: Vec::new(),
            last_refresh_at: None,
        }
    }

    #[test]
    fn test_is_not_fully_merged_error() {
        assert!(is_not_fully_merged_error(
            "error: the branch 'feature/foo' is not fully merged.\nIf you are sure you want to delete it, run 'git branch -D feature/foo'."
        ));
        assert!(is_not_fully_merged_error(
            "ERROR: Branch 'dev' is NOT FULLY MERGED."
        ));
        assert!(!is_not_fully_merged_error(
            "error: cannot delete branch 'feature/foo' used by worktree at '/tmp/wt'"
        ));
        assert!(!is_not_fully_merged_error(
            "fatal: Unable to create '.git/index.lock': File exists."
        ));
    }

    #[test]
    fn test_delete_branch_attempt_finished_error_routing() {
        let mut view = make_test_view();
        let _ = view.update(Message::DeleteBranchAttemptFinished {
            branch: "feature/unmerged".to_string(),
            result: Err("error: The branch 'feature/unmerged' is Not Fully Merged.".to_string()),
        });
        assert!(!view.loading);
        assert!(matches!(
            view.delete_dialog,
            Some(DeleteConfirmKind::LocalBranchForce(ref b)) if b == "feature/unmerged"
        ));
        assert!(view.error_dialog.is_none());

        let mut view2 = make_test_view();
        let worktree_err = "error: cannot delete branch 'main' used by worktree at '/tmp/wt'";
        let _ = view2.update(Message::DeleteBranchAttemptFinished {
            branch: "main".to_string(),
            result: Err(worktree_err.to_string()),
        });
        assert!(!view2.loading);
        assert!(view2.delete_dialog.is_none());
        assert_eq!(view2.error_dialog.as_deref(), Some(worktree_err));
    }

    #[test]
    fn test_is_single_branch_fetch_spec() {
        // 標準のワイルドカード refspec -> false
        assert!(!is_single_branch_fetch_spec(
            "+refs/heads/*:refs/remotes/origin/*"
        ));
        // 単一ブランチ -> true
        assert!(is_single_branch_fetch_spec(
            "+refs/heads/main:refs/remotes/origin/main"
        ));
        // 複数個別ブランチ（set-branches --add） -> true
        assert!(is_single_branch_fetch_spec(
            "+refs/heads/main:refs/remotes/origin/main\n+refs/heads/release/v1:refs/remotes/origin/release/v1"
        ));
        // 個別ブランチ + ワイルドカード混在 -> false
        assert!(!is_single_branch_fetch_spec(
            "+refs/heads/main:refs/remotes/origin/main\n+refs/heads/*:refs/remotes/origin/*"
        ));
        // タグのみ（--branch <tag> --single-branch） -> true
        assert!(is_single_branch_fetch_spec(
            "+refs/tags/v1.0.0:refs/tags/v1.0.0"
        ));
        // 個別タグ + ワイルドカード混在 -> false
        assert!(!is_single_branch_fetch_spec(
            "+refs/tags/v1.0.0:refs/tags/v1.0.0\n+refs/heads/*:refs/remotes/origin/*"
        ));
        // 空出力 -> false
        assert!(!is_single_branch_fetch_spec(""));
    }

    #[test]
    fn test_detect_single_branch_remote_with_git_repo() {
        let unique = format!(
            "crustgit_test_single_branch_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let repo_dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&repo_dir);
        std::fs::create_dir_all(&repo_dir).unwrap();

        let run_git = |args: &[&str]| {
            let mut cmd = new_git_command(&repo_dir, false);
            cmd.args(args);
            let out = cmd.output().expect("git command should run");
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run_git(&["init"]);
        run_git(&["remote", "add", "origin", "https://example.com/repo.git"]);
        // `git remote add` が設定するデフォルトの fetch を削除し、
        // `remote.origin.url` あり・`remote.origin.fetch` 未設定の状態を作る
        run_git(&["config", "--unset-all", "remote.origin.fetch"]);

        // 1. remote.origin.url あり・remote.origin.fetch 未設定 -> Some("origin")
        assert_eq!(
            detect_single_branch_remote(&repo_dir, Some("origin")),
            Some("origin".to_string())
        );

        // 2. remote.origin.fetch = +refs/heads/*:refs/remotes/origin/* -> None
        run_git(&[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ]);
        assert_eq!(detect_single_branch_remote(&repo_dir, Some("origin")), None);

        // 3. remote.origin.fetch = +refs/heads/main:refs/remotes/origin/main -> Some("origin")
        run_git(&[
            "config",
            "--replace-all",
            "remote.origin.fetch",
            "+refs/heads/main:refs/remotes/origin/main",
        ]);
        assert_eq!(
            detect_single_branch_remote(&repo_dir, Some("origin")),
            Some("origin".to_string())
        );

        let _ = std::fs::remove_dir_all(&repo_dir);
    }

    #[test]
    fn test_format_git_failure_message() {
        assert_eq!(
            format_git_failure_message("git push origin --delete refs/tags/v1.0", b"out", b"  err msg \n", Some(1)),
            "err msg"
        );
        assert_eq!(
            format_git_failure_message("git push origin --delete refs/tags/v1.0", b"  stdout fallback \n", b"   ", Some(1)),
            "stdout fallback"
        );
        assert_eq!(
            format_git_failure_message("git tag -d v1.0", b"", b"", Some(128)),
            "git tag -d v1.0 failed with exit code 128"
        );
        assert_eq!(
            format_git_failure_message("git tag -d v1.0", b"", b"", None),
            "git tag -d v1.0 failed (terminated by signal)"
        );
    }

    #[test]
    fn test_parse_track_counts() {
        assert_eq!(parse_track_counts("[ahead 3]"), (3, 0));
        assert_eq!(parse_track_counts("[behind 2]"), (0, 2));
        assert_eq!(parse_track_counts("[ahead 1, behind 4]"), (1, 4));
        assert_eq!(parse_track_counts("[gone]"), (0, 0));
        assert_eq!(parse_track_counts(""), (0, 0));
    }

    #[test]
    fn test_parse_for_each_ref() {
        let sample = concat!(
            "*\x1frefs/heads/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1forigin/main\x1f[ahead 2, behind 1]\x1f\n",
            " \x1frefs/remotes/origin/HEAD\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1forigin/main\n",
            " \x1frefs/remotes/origin/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1f\n",
            " \x1frefs/tags/v1.0.0\x1fe4f5g6h\x1f2026/11/17 09:15:40\x1f\x1f\x1f\n",
        );
        let snap = parse_for_each_ref(sample);
        assert_eq!(snap.local.len(), 1);
        assert!(snap.local[0].is_current);
        assert_eq!(snap.local[0].ahead, 2);
        assert_eq!(snap.local[0].behind, 1);
        assert_eq!(snap.remote.len(), 1);
        assert_eq!(snap.remote[0].name, "origin/main");
        assert!(snap.protected_remote_branches.contains("origin/main"));
        assert_eq!(snap.tags.len(), 1);
        assert_eq!(snap.tags[0].name, "v1.0.0");
        assert!(snap.tags[0].annotation.is_none());
    }

    #[test]
    fn test_parse_for_each_ref_normalizes_full_upstream_and_symref() {
        let sample = concat!(
            "*\x1frefs/heads/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1frefs/remotes/origin/main\x1f[ahead 1]\x1f\n",
            " \x1frefs/heads/local-track\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1frefs/heads/main\x1f\x1f\n",
            " \x1frefs/remotes/origin/HEAD\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1frefs/remotes/origin/main\n",
            " \x1frefs/remotes/origin/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1f\n",
        );
        let snap = parse_for_each_ref(sample);
        let main_branch = snap.local.iter().find(|b| b.name == "main").unwrap();
        assert_eq!(main_branch.upstream.as_deref(), Some("origin/main"));
        let local_track = snap.local.iter().find(|b| b.name == "local-track").unwrap();
        assert_eq!(local_track.upstream.as_deref(), Some("main"));
        assert!(snap.protected_remote_branches.contains("origin/main"));
    }

    #[test]
    fn test_parse_for_each_ref_annotated_tag_with_rs() {
        let sample = concat!(
            " \x1frefs/tags/v2.0.0\x1fdeadbee\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1ftag\x1fAlice\x1f2026/12/01 10:05:00\x1fRelease v2.0.0\n\nSecond line\x1e",
            " \x1frefs/tags/light\x1fcafebabe\x1f2026/11/30 09:00:00\x1f\x1f\x1f\x1fcommit\x1f\x1f\x1f\x1e",
        );
        let snap = parse_for_each_ref(sample);
        assert_eq!(snap.tags.len(), 2);
        // タグは自然順・降順でソートされる
        assert_eq!(snap.tags[0].name, "v2.0.0");
        assert_eq!(snap.tags[0].short_hash, "deadbee");
        assert_eq!(snap.tags[0].date, "2026/12/01 10:00:00");
        let ann = snap.tags[0].annotation.as_deref().unwrap();
        assert!(ann.contains("Tagger: Alice (2026/12/01 10:05:00)"));
        assert!(ann.contains("Release v2.0.0"));
        assert!(ann.contains("Second line"));
        assert_eq!(snap.tags[1].name, "light");
        assert!(snap.tags[1].annotation.is_none());
    }

    #[test]
    fn test_parse_for_each_ref_sorts_default_branch_first_then_by_name() {
        // 1. リモート HEAD (origin/develop) がある場合はカレントブランチ (topic) ではなく develop が先頭
        let sample = concat!(
            " \x1frefs/heads/zeta\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/Alpha\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
            "*\x1frefs/heads/topic\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/develop\x1f4444444\x1f2026/12/04 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/beta\x1f5555555\x1f2026/12/05 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/remotes/origin/HEAD\x1f4444444\x1f2026/12/04 10:00:00\x1f\x1f\x1forigin/develop\x1e",
            " \x1frefs/remotes/origin/z-branch\x1f5555555\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/remotes/origin/Alpha\x1f6666666\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/tags/v2.0\x1f7777777\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/tags/Release-1\x1f8888888\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
        );
        let snap = parse_for_each_ref(sample);
        let local_names: Vec<&str> = snap.local.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(local_names, vec!["develop", "Alpha", "beta", "topic", "zeta"]);

        let remote_names: Vec<&str> = snap.remote.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(remote_names, vec!["origin/Alpha", "origin/z-branch"]);

        let tag_names: Vec<&str> = snap.tags.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(tag_names, vec!["v2.0", "Release-1"]);

        // 2. リモート HEAD が無く init_default_branch がある場合はそちらが先頭
        let mut snap2 = parse_for_each_ref(concat!(
            "*\x1frefs/heads/feature\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/trunk\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/alpha\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
        ));
        snap2.init_default_branch = Some("trunk".to_string());
        sort_snapshot_refs(&mut snap2);
        let local_names2: Vec<&str> = snap2.local.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(local_names2, vec!["trunk", "alpha", "feature"]);

        // 3. いずれも無い場合は main (または master) が先頭
        let snap3 = parse_for_each_ref(concat!(
            "*\x1frefs/heads/feature\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/main\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
            " \x1frefs/heads/alpha\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
        ));
        let local_names3: Vec<&str> = snap3.local.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(local_names3, vec!["main", "alpha", "feature"]);
    }

    fn make_dummy_item(name: &str) -> RefItem {
        RefItem {
            name: name.to_string(),
            short_hash: "abc1234".to_string(),
            date: "2026/12/01 10:00:00".to_string(),
            is_current: false,
            upstream: None,
            is_gone: false,
            ahead: 0,
            behind: 0,
            is_unpushed_tag: false,
            annotation: None,
        }
    }

    #[test]
    fn test_tab_scroll_offsets_and_clamp() {
        let mut view = make_test_view();
        view.list_viewport_height = 220.0; // 10 rows visible
        for i in 0..40 {
            view.snapshot.local.push(make_dummy_item(&format!("feat/{i}")));
        }
        for i in 0..40 {
            view.snapshot.tags.push(make_dummy_item(&format!("v1.0.{i}")));
        }
        view.rebuild_filtered_indices();

        view.branches_scroll_offset = 240.0;
        let _ = view.update(Message::SwitchTab(ActiveTab::Tags));
        assert_eq!(view.active_tab, ActiveTab::Tags);
        assert_eq!(view.branches_scroll_offset, 240.0);

        view.tags_scroll_offset = 180.0;
        let _ = view.update(Message::SwitchTab(ActiveTab::Branches));
        assert_eq!(view.active_tab, ActiveTab::Branches);
        assert_eq!(view.branches_scroll_offset, 240.0);
        assert_eq!(view.tags_scroll_offset, 180.0);

        // SearchChanged resets only current tab's scroll offset
        let _ = view.update(Message::SearchChanged("feat/1".to_string()));
        assert_eq!(view.branches_scroll_offset, 0.0);
        assert_eq!(view.tags_scroll_offset, 180.0);

        // ClearSearch resets current tab's scroll offset
        view.branches_scroll_offset = 100.0;
        let _ = view.update(Message::ClearSearch);
        assert_eq!(view.branches_scroll_offset, 0.0);

        // ToggleLocal clamps scroll offset when total height shrinks
        view.branches_scroll_offset = 500.0;
        let _ = view.update(Message::ToggleLocal);
        // Only 2 section headers remain (2 * 22 = 44 < viewport 220 -> max_y = 0)
        assert_eq!(view.branches_scroll_offset, 0.0);
    }

    #[test]
    fn test_row_right_click_and_context_menu_lifecycle() {
        let mut view = make_test_view();
        let mut tag_item = make_dummy_item("v1.0.0");
        tag_item.annotation = Some("tag note".to_string());
        view.snapshot.tags.push(tag_item);

        let _ = view.update(Message::RowRightClicked(RefSection::Tag, 0));
        assert_eq!(
            view.selected_ref,
            Some((RefSection::Tag, "v1.0.0".to_string()))
        );
        assert_eq!(
            view.context_menu.as_ref().map(|m| m.item_name.as_str()),
            Some("v1.0.0")
        );

        let _ = view.update(Message::SwitchTab(ActiveTab::Tags));
        assert!(view.context_menu.is_none());

        let _ = view.update(Message::RowRightClicked(RefSection::Tag, 0));
        assert!(view.context_menu.is_some());
        let _ = view.update(Message::SearchChanged("v1".to_string()));
        assert!(view.context_menu.is_none());
    }

    #[test]
    fn test_icon_str_constants_match_icons_mod() {
        assert_eq!(ICON_GIT_BRANCH.chars().next(), Some(icons::GIT_BRANCH));
        assert_eq!(ICON_CLOUD_DOWNLOAD.chars().next(), Some(icons::CLOUD_DOWNLOAD));
        assert_eq!(ICON_REFRESH.chars().next(), Some(icons::REFRESH));
        assert_eq!(ICON_WARNING.chars().next(), Some(icons::WARNING));
        assert_eq!(ICON_TAG.chars().next(), Some(icons::TAG));
        assert_eq!(ICON_CHECK.chars().next(), Some(icons::CHECK));
        assert_eq!(ICON_GLOBE.chars().next(), Some(icons::GLOBE));
        assert_eq!(ICON_INFO.chars().next(), Some(icons::INFO));
        assert_eq!(ICON_CARET_DOWN.chars().next(), Some(icons::CARET_DOWN));
        assert_eq!(ICON_CARET_RIGHT.chars().next(), Some(icons::CARET_RIGHT));
    }

    #[test]
    fn test_contains_ignore_case() {
        assert!(contains_ignore_case("Feature/Login-UI", ""));
        assert!(contains_ignore_case("Feature/Login-UI", "login"));
        assert!(contains_ignore_case("Feature/Login-UI", "feature/login-ui"));
        assert!(!contains_ignore_case("main", "feature"));
        assert!(!contains_ignore_case("a", "ab"));
        // 非 ASCII フォールバック
        assert!(contains_ignore_case("リリース-Alpha", "リリース-alpha"));
    }

    #[test]
    fn test_middle_ellipsis() {
        assert_eq!(middle_ellipsis("main", 10), Cow::Borrowed("main"));
        assert_eq!(middle_ellipsis("feature/abc", 4), Cow::Borrowed("feature/abc"));
        // マルチバイト文字でも文字数ベースで高速パス・省略が動作すること
        assert_eq!(middle_ellipsis("日本語ブランチ", 7), Cow::Borrowed("日本語ブランチ"));
        assert_eq!(middle_ellipsis("abcdefghijklmnop", 11), Cow::Owned::<str>("abcd...mnop".to_string()));
        assert_eq!(middle_ellipsis("日本語ブランチテスト長い名前", 9), Cow::Owned::<str>("日本語...い名前".to_string()));
    }

    #[test]
    fn test_cmp_ref_name_natural_sort() {
        use std::cmp::Ordering;

        // セマンティックバージョン / 数値列の自然順比較
        let mut versions = vec!["v1.10.0", "v2.0", "v1.2.0", "v1.2.10", "v1.2.2"];
        versions.sort_by(|a, b| cmp_ref_name(a, b));
        assert_eq!(
            versions,
            vec!["v1.2.0", "v1.2.2", "v1.2.10", "v1.10.0", "v2.0"]
        );

        // ハイフン区切りブランチ名
        let mut features = vec!["feature-10", "feature-2", "feature-1", "feature-20"];
        features.sort_by(|a, b| cmp_ref_name(a, b));
        assert_eq!(
            features,
            vec!["feature-1", "feature-2", "feature-10", "feature-20"]
        );

        // 先頭ゼロの扱い（数値として同値、タイブレークで元の文字列順）
        assert_eq!(cmp_ref_name("v01", "v1"), Ordering::Less);
        assert_eq!(cmp_ref_name("v1", "v01"), Ordering::Greater);
        assert_eq!(cmp_ref_name("v0", "v00"), Ordering::Less);
        assert_eq!(cmp_ref_name("v01", "v2"), Ordering::Less);
        assert_eq!(cmp_ref_name("v010", "v2"), Ordering::Greater);

        // 大文字・小文字混在（非数値は大文字・小文字非区別、同値時は元の文字列順）
        let mut mixed = vec!["release-10", "Release-2", "release-2", "RELEASE-1"];
        mixed.sort_by(|a, b| cmp_ref_name(a, b));
        assert_eq!(
            mixed,
            vec!["RELEASE-1", "Release-2", "release-2", "release-10"]
        );

        // u128 を超える巨大数字列でもパニックせず桁数・値で安全に比較
        let huge_small = "rel-9999999999999999999999999999999999999999"; // 40桁
        let huge_large = "rel-10000000000000000000000000000000000000000"; // 41桁
        let huge_zero_padded = "rel-00009999999999999999999999999999999999999999";
        assert_eq!(cmp_ref_name(huge_small, huge_large), Ordering::Less);
        assert_eq!(cmp_ref_name(huge_zero_padded, huge_small), Ordering::Less);
        assert_eq!(cmp_ref_name(huge_zero_padded, huge_large), Ordering::Less);

        // 推移律の検証（全ペアで矛盾がないこと）
        let samples = [
            "v01", "v1", "v01a", "v1a", "v1b", "v2", "v10", "v-1", "va", "V1",
        ];
        for &x in &samples {
            assert_eq!(cmp_ref_name(x, x), Ordering::Equal);
            for &y in &samples {
                assert_eq!(cmp_ref_name(x, y), cmp_ref_name(y, x).reverse());
                for &z in &samples {
                    if cmp_ref_name(x, y) == Ordering::Less && cmp_ref_name(y, z) == Ordering::Less
                    {
                        assert_eq!(cmp_ref_name(x, z), Ordering::Less, "{x} < {y} < {z}");
                    }
                }
            }
        }
    }

    #[test]
    fn test_sort_snapshot_refs_natural_and_tag_descending() {
        let mut snap = BranchTagSnapshot::default();
        for name in ["feature-10", "feature-2", "main", "alpha"] {
            snap.local.push(make_dummy_item(name));
        }
        for name in ["origin/release-10", "origin/release-2", "origin/main"] {
            snap.remote.push(make_dummy_item(name));
        }
        for name in ["v1.2.0", "v1.10.0", "v2.0", "v0.9.0", "v1.2.1"] {
            snap.tags.push(make_dummy_item(name));
        }

        sort_snapshot_refs(&mut snap);

        let local_names: Vec<&str> = snap.local.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(local_names, vec!["main", "alpha", "feature-2", "feature-10"]);

        let remote_names: Vec<&str> = snap.remote.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            remote_names,
            vec!["origin/main", "origin/release-2", "origin/release-10"]
        );

        let tag_names: Vec<&str> = snap.tags.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            tag_names,
            vec!["v2.0", "v1.10.0", "v1.2.1", "v1.2.0", "v0.9.0"]
        );
    }

    #[test]
    fn test_error_dialog_overlays_create_and_rename_modals() {
        let mut view = make_test_view();
        view.create_dialog = Some(CreateBranchDialogState {
            name: "-bad".to_string(),
            base_ref: "refs/heads/main".to_string(),
            base_tooltip: None,
            switch_after_create: true,
            behind_upstream: None,
            use_upstream: false,
            force_no_track: false,
        });

        // 不正ブランチ名で確定 → create_dialog を維持したまま error_dialog を設定
        let _ = view.update(Message::ConfirmCreateBranch);
        assert!(view.create_dialog.is_some());
        assert!(view.error_dialog.is_some());

        // create_dialog と error_dialog の同時表示状態で view() がパニックしないこと
        let _ = view.view();

        // DismissError 後に error_dialog が閉じ、元の入力モーダルへ復帰できること
        let _ = view.update(Message::DismissError);
        assert!(view.error_dialog.is_none());
        assert!(view.create_dialog.is_some());

        // CreateBranchBaseTooltipLoaded が base_ref 一致時のみ反映されること
        let _ = view.update(Message::CreateBranchBaseTooltipLoaded {
            base_ref: "refs/heads/other".to_string(),
            tooltip: Some("should ignore".to_string()),
        });
        assert_eq!(
            view.create_dialog
                .as_ref()
                .and_then(|d| d.base_tooltip.as_deref()),
            None
        );
        let _ = view.update(Message::CreateBranchBaseTooltipLoaded {
            base_ref: "refs/heads/main".to_string(),
            tooltip: Some("Author: Alice\nHash: abc\nDate: 2026/12/22 10:00:00\nMessage: init".to_string()),
        });
        assert!(view
            .create_dialog
            .as_ref()
            .and_then(|d| d.base_tooltip.as_deref())
            .is_some());
        let _ = view.view();

        // rename_dialog でも同様に維持・復帰・描画できること
        view.create_dialog = None;
        view.rename_dialog = Some(RenameDialogState {
            old_name: "main".to_string(),
            new_name: "bad..name".to_string(),
        });
        let _ = view.update(Message::ConfirmRenameBranch);
        assert!(view.rename_dialog.is_some());
        assert!(view.error_dialog.is_some());
        let _ = view.view();
        let _ = view.update(Message::DismissError);
        assert!(view.error_dialog.is_none());
        assert!(view.rename_dialog.is_some());
    }

    #[test]
    fn test_create_branch_from_tag_switches_to_branches_tab_only_on_success() {
        let mut view = make_test_view();
        view.active_tab = ActiveTab::Tags;
        view.loading = true;

        // 失敗時は Tags タブのまま維持し、error_dialog を設定した上でリフレッシュを開始する
        let prev_req_id = view.request_id;
        let _ = view.update(Message::CreateBranchFinished {
            result: Err("git switch failed".to_string()),
            switch_to_branches: true,
        });
        assert!(view.loading);
        assert_eq!(view.request_id, prev_req_id + 1);
        assert_eq!(view.active_tab, ActiveTab::Tags);
        assert_eq!(view.error_dialog.as_deref(), Some("git switch failed"));

        // 成功時は Branches タブへ切り替わり、リフレッシュを開始する
        view.error_dialog = None;
        let prev_req_id = view.request_id;
        let _ = view.update(Message::CreateBranchFinished {
            result: Ok(()),
            switch_to_branches: true,
        });
        assert!(view.loading);
        assert_eq!(view.request_id, prev_req_id + 1);
        assert_eq!(view.active_tab, ActiveTab::Branches);
        assert!(view.error_dialog.is_none());

        // switch_to_branches が false の場合は現在のタブを維持する
        view.active_tab = ActiveTab::Tags;
        let _ = view.update(Message::CreateBranchFinished {
            result: Ok(()),
            switch_to_branches: false,
        });
        assert_eq!(view.active_tab, ActiveTab::Tags);
    }

    #[test]
    fn test_format_commit_info() {
        let raw = "0123456789abcdef0123456789abcdef01234567\x1f2026/12/22 10:20:30\x1fAlice <alice@example.com>\x1ffeat: add copy commit info\n";
        let formatted = format_commit_info(raw).expect("should format commit info");
        assert_eq!(
            formatted,
            "Commit: 0123456789abcdef0123456789abcdef01234567\nDate: 2026/12/22 10:20:30\nCommitter: Alice <alice@example.com>\nMessage: feat: add copy commit info"
        );

        assert!(format_commit_info("").is_err());
        assert!(format_commit_info("\n").is_err());
    }

    #[test]
    fn test_copy_commit_info_loaded_error_sets_dialog() {
        let mut view = make_test_view();
        let _ = view.update(Message::CopyCommitInfoLoaded(Err(
            "failed to read commit".to_string(),
        )));
        assert_eq!(view.error_dialog.as_deref(), Some("failed to read commit"));
    }

    #[test]
    fn test_format_commit_tooltip() {
        let raw = "Alice\x1f0123456789abcdef0123456789abcdef01234567\x1f2026/12/22 10:20:30\x1ffeat: tooltip\n";
        let tip = format_commit_tooltip(raw).expect("should format tooltip");
        assert_eq!(
            tip,
            "Author: Alice\nHash: 0123456789abcdef0123456789abcdef01234567\nDate: 2026/12/22 10:20:30\nMessage: feat: tooltip"
        );

        let long_msg = "a".repeat(100);
        let raw_long = format!("Bob\x1fabcdef\x1f2026/12/22 10:20:30\x1f{long_msg}\n");
        let tip_long = format_commit_tooltip(&raw_long).expect("should truncate long subject");
        assert!(tip_long.ends_with(&format!("Message: {}...", "a".repeat(BASE_TOOLTIP_MSG_MAX_CHARS))));

        assert!(format_commit_tooltip("").is_none());
        assert!(format_commit_tooltip("Alice\x1f\x1f2026/12/22 10:20:30\x1fmsg\n").is_none());
    }
}
