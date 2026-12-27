//! Branch / Tag 管理画面 UI モジュール（iced 0.14）。
//!
//! ローカルブランチ、リモート追跡ブランチ、タグをタブ切り替え＋仮想スクロールリストで表示し、
//! 検索フィルター、右クリックコンテキストメニューからの各種操作（Switch, Create, Pull, Push,
//! Merge, Log, Rename, Delete 等）を UI 上で提供します。

mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Stdio;
use std::thread;

use iced::futures::channel::oneshot;
use iced::widget::scrollable;
use iced::{Point, Size, Task};

use crate::fonts::load_app_fonts_with_default;
use crate::git::repo::GitRepo;
use crate::git::validate::validate_remote_name;
use crate::i18n::{tr, Lang, TextKey};
use crate::logger;
use crate::settings::AppSettings;

pub use data::load_branch_tag_snapshot;

use data::{fetch_remote_tags, format_git_failure_message};

/// Branch / Tag 画面のデフォルトウィンドウ幅（`docs/ui.md` 0.1節準拠）。
pub(super) const DEFAULT_WINDOW_WIDTH: f32 = 640.0;
/// Branch / Tag 画面のデフォルトウィンドウ高さ（`docs/ui.md` 0.1節準拠）。
pub(super) const DEFAULT_WINDOW_HEIGHT: f32 = 480.0;
/// Branch / Tag 画面の最小ウィンドウ幅（`docs/ui.md` 0.1節準拠）。
const MIN_WINDOW_WIDTH: f32 = 600.0;
/// Branch / Tag 画面の最小ウィンドウ高さ（`docs/ui.md` 0.1節準拠）。
const MIN_WINDOW_HEIGHT: f32 = 420.0;

/// リスト行の固定高さ（px、`docs/ui.md` 0.3 / 0.6節準拠）。
pub(super) const ROW_HEIGHT: f32 = 24.0;
/// セクション見出し行の高さ（本体 `22px` + 下マージン `6px` 込み、px）。
pub(super) const HEADER_ROW_HEIGHT: f32 = 28.0;
/// 2 つ目のセクション見出し（`Remote Branches`）の上マージン（直上のアイテム行との余白、px）。
pub(super) const HEADER_TOP_MARGIN: f32 = 10.0;
/// リスト上下の内側余白（px、スクロールクリップ境界を外枠と一致させるため内側に配置）。
pub(super) const LIST_VERTICAL_PADDING: f32 = 6.0;

/// 描画ごとのヒープアロケーションを避けるための Codicons `&'static str` 定数群。
pub(super) const ICON_GIT_BRANCH: &str = "\u{ec6f}";
pub(super) const ICON_CLOUD_DOWNLOAD: &str = "\u{ec1d}";
pub(super) const ICON_REFRESH: &str = "\u{eb37}";
pub(super) const ICON_WARNING: &str = "\u{ea6c}";
pub(super) const ICON_TAG: &str = "\u{ea66}";
pub(super) const ICON_CHECK: &str = "\u{eba4}";
pub(super) const ICON_GLOBE: &str = "\u{ebaa}";
pub(super) const ICON_INFO: &str = "\u{ea74}";
pub(super) const ICON_CARET_DOWN: &str = "\u{eab4}";
pub(super) const ICON_CARET_RIGHT: &str = "\u{eab6}";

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
pub(super) enum ActiveTab {
    Branches,
    Tags,
}

/// 参照一覧のセクション種別（選択状態・メニュー識別用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RefSection {
    Local,
    Remote,
    Tag,
}

/// 右クリックコンテキストメニュー状態。
#[derive(Debug, Clone)]
pub(super) struct ContextMenuState {
    position: Point,
    section: RefSection,
    item_name: String,
}

/// 仮想スクロール用のフラット化行アイテム。
#[derive(Debug, Clone, Copy)]
pub(super) enum FlatRow {
    SectionHeader(RefSection),
    Item(RefSection, usize, bool),
}

/// 新規ブランチ作成用ダイアログ状態。
#[derive(Debug, Clone)]
pub(super) struct CreateBranchDialogState {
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
pub(super) struct RenameDialogState {
    old_name: String,
    new_name: String,
}

/// 削除確認モーダル状態。
#[derive(Debug, Clone)]
pub(super) enum DeleteConfirmKind {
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
pub(super) enum Message {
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
    PushLocalBranch(String),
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

    /// 現在のアクティブタブのスクロールオフセットをコンテンツ高さに合わせてクランプし、
    /// 変化が大きい場合のみ `scroll_to` タスクを発行します。
    fn clamp_current_scroll_offset(&mut self) -> Task<Message> {
        let max_y = (self.total_cached_height() + LIST_VERTICAL_PADDING * 2.0
            - self.list_viewport_height.max(100.0))
        .max(0.0);
        let cur = self.current_scroll_offset();
        let clamped = cur.clamp(0.0, max_y);
        self.set_current_scroll_offset(clamped);
        if (cur - clamped).abs() >= 0.5 {
            iced::widget::operation::scroll_to(
                self.current_scroll_id(),
                iced::widget::operation::AbsoluteOffset { x: 0.0, y: clamped },
            )
        } else {
            Task::none()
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
                FlatRow::SectionHeader(section) => {
                    HEADER_ROW_HEIGHT
                        + if *section == RefSection::Remote {
                            HEADER_TOP_MARGIN
                        } else {
                            0.0
                        }
                }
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
                        GitRepo::new(&dir).command_with_askpass(false)
                    } else {
                        GitRepo::new(&dir).command(false)
                    };
                    cmd.args(&args).stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => {
                            let msg =
                                crate::git::output::format_git_command_error(&out, &cmd_str);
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
        self.clamp_current_scroll_offset()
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
                    let mut cmd = GitRepo::new(&dir).command(false);
                    cmd.args(["branch", "-d", "--", &branch_c])
                        .stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => Err(crate::git::output::format_git_command_error(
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
                    let mut cmd = GitRepo::new(&dir).command(false);
                    cmd.args(args).stdin(Stdio::null());
                    let result = match cmd.output() {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => Err(crate::git::output::format_git_command_error(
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
                    let mut push_cmd = GitRepo::new(&dir).command_with_askpass(false);
                    push_cmd.args(push_args).stdin(Stdio::null());
                    let result = match push_cmd.output() {
                        Ok(out) if out.status.success() => {
                            let del_args = ["tag", "-d", "--", &tag];
                            let del_cmd_str = format!("git {}", del_args.join(" "));
                            let mut del_cmd = GitRepo::new(&dir).command(false);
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

    /// 現在の実行バイナリ自身を別サブコマンド（`fetch`, `switch`, `pull`, `push`, `merge`, `delete-remote-branch` 等）として
    /// 子プロセス起動し、終了を待機した後に画面をリフレッシュします。
    fn dispatch_console(&mut self, args: Vec<String>) -> Task<Message> {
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

    /// 独立ウィンドウとして開くサブコマンド（`logs`, `changes` 等）を非ブロッキングで起動します。
    ///
    /// `self.loading` は変更せず、子プロセスの終了も待機しません。
    fn spawn_subapp(&self, args: Vec<String>) {
        #[cfg(test)]
        {
            let _ = args;
        }
        #[cfg(not(test))]
        match std::env::current_exe() {
            Ok(exe) => {
                if let Err(e) = std::process::Command::new(&exe).args(&args).spawn() {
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
    }

    /// `RefSection` とインデックスから対応する `RefItem` を参照します。
    fn resolve_ref_item(&self, section: RefSection, idx: usize) -> Option<&RefItem> {
        match section {
            RefSection::Local => self.snapshot.local.get(idx),
            RefSection::Remote => self.snapshot.remote.get(idx),
            RefSection::Tag => self.snapshot.tags.get(idx),
        }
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
