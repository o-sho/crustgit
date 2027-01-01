//! 内蔵 Blame 画面モジュール（UI・状態管理・非同期読み込み・履歴遷移）。

pub mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread;

use iced::futures::channel::oneshot;
use iced::widget::{Id, scrollable};
use iced::{Point, Task};

use crate::encoding::FileFormat;
use crate::i18n::Lang;

pub use data::{
    BlameCommitMeta, BlameFindState, BlameLine, BlameLoadResult, find_matching_lines,
    load_blame_sync, parse_line_jump,
};

/// Blame 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Blame 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;
/// Blame 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Blame 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 480.0;

/// 仮想スクロールの 1 行あたりの固定高さ（px）。
pub(super) const ROW_HEIGHT: f32 = 22.0;

/// 内蔵 Blame 画面への起動リクエスト。
#[derive(Debug, Clone)]
pub struct BlameRequest {
    /// リポジトリのルート作業ディレクトリ。
    pub working_dir: PathBuf,
    /// 表示対象のリポジトリ相対パス。
    pub rel_path: String,
    /// 表示対象リビジョン（`None` の場合は作業ツリー）。
    pub rev: Option<String>,
}

/// 戻る・進むナビゲーション用の履歴エントリ。
#[derive(Debug, Clone)]
pub(super) struct BlameHistoryEntry {
    pub(super) rel_path: String,
    pub(super) rev: Option<String>,
    pub(super) scroll_offset_y: f32,
}

/// 右クリックコンテキストメニューの表示状態。
#[derive(Debug, Clone)]
pub(super) struct BlameContextMenuState {
    pub(super) pos: Point,
    pub(super) line_idx: usize,
}

/// Blame ビューアの表示状態。
pub(super) enum ViewState {
    Loading,
    Ready {
        lines: Vec<BlameLine>,
        commits: HashMap<String, BlameCommitMeta>,
        format: FileFormat,
        heat_buckets: HashMap<String, u8>,
        max_chars: usize,
        tooltip_cache: HashMap<String, String>,
        line_no_cache: Vec<String>,
    },
    SkippedLargeFile,
    SkippedBinary,
    SkippedOversizedLine,
    Error(String),
}

/// `BlameViewApp` のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// バックグラウンドの Blame 読み込みが完了した（`req_id` で古い結果を破棄）。
    BlameLoaded(u64, BlameLoadResult),
    /// 仮想スクロール位置・ビューポート高さが更新された。
    Scrolled(scrollable::Viewport),
    /// 行が左クリックで選択された。
    LineSelected(usize),
    /// 行が右クリックされた（コンテキストメニュー表示）。
    LineRightClicked(usize),
    /// マウスカーソル位置が更新された（右クリックメニュー配置用）。
    CursorMoved(Point),
    /// コンテキストメニューを閉じる。
    CloseContextMenu,
    /// 履歴を戻る。
    GoBack,
    /// 履歴を進む。
    GoForward,
    /// 現在の表示を再読み込みする。
    Reload,
    /// 選択中（または指定）行の親コミットへ Blame を遡る。
    BlameParent,
    /// 選択中行のコミット差分を内蔵 Diff で開く。
    ViewCommitDiff,
    /// 選択中行のコミットを Logs 画面で開く。
    OpenCommitInLogs,
    /// 指定コミットハッシュをクリップボードにコピーする。
    CopyCommitHash(String),
    /// 指定行のテキストをクリップボードにコピーする。
    CopyLine(String),
    /// 検索クエリが変更された。
    FindQueryChanged(String),
    /// 検索入力欄へフォーカスする（`Ctrl+F`）。
    FocusFind,
    /// 検索を実行する（`:line` ジャンプまたは次の一致行へ移動）。
    FindSubmit,
    /// 前の一致行へ移動する（`Shift+Enter` / `[▲]`）。
    FindPrev,
    /// 次の一致行へ移動する（`[▼]`）。
    FindNext,
    /// 検索をクリアしてフォーカスを解除する（`[x]`）。
    FindClear,
    /// `Escape` キーが押された。
    EscapePressed,
    /// ウィンドウサイズが変更された。
    WindowResized(iced::Size),
    /// ウィンドウを閉じる。
    CloseRequested,
}

/// 内蔵 Blame ビューアアプリケーション（独立ウィンドウ）。
pub struct BlameViewApp {
    pub(super) working_dir: PathBuf,
    pub(super) rel_path: String,
    pub(super) rev: Option<String>,
    pub(super) lang: Lang,
    pub(super) state: ViewState,
    pub(super) req_id: u64,
    pub(super) back_stack: Vec<BlameHistoryEntry>,
    pub(super) forward_stack: Vec<BlameHistoryEntry>,
    pub(super) selected_line: Option<usize>,
    pub(super) find: BlameFindState,
    pub(super) find_focused: bool,
    pub(super) context_menu: Option<BlameContextMenuState>,
    pub(super) cursor_pos: Point,
    pub(super) scroll_offset_y: f32,
    pub(super) viewport_height: f32,
    pub(super) window_width: f32,
    pub(super) window_height: f32,
    pub(super) pending_restore_scroll_y: Option<f32>,
    pub(super) scroll_id: Id,
    pub(super) find_input_id: Id,
}

impl BlameViewApp {
    /// リクエストを受け取り、バックグラウンドで Blame 取得を開始します。
    pub fn new(req: BlameRequest) -> (Self, Task<Message>) {
        let mut app = Self {
            working_dir: req.working_dir,
            rel_path: req.rel_path,
            rev: req.rev,
            lang: crate::settings::AppSettings::load().language,
            state: ViewState::Loading,
            req_id: 0,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            selected_line: None,
            find: BlameFindState::default(),
            find_focused: false,
            context_menu: None,
            cursor_pos: Point::ORIGIN,
            scroll_offset_y: 0.0,
            viewport_height: 600.0,
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            pending_restore_scroll_y: None,
            scroll_id: Id::new("blame_view_scroll"),
            find_input_id: Id::new("blame_find_input"),
        };
        let task = app.start_load();
        (app, task)
    }

    /// 現在の `rel_path` / `rev` を対象に非同期 Blame 読み込みを開始します。
    pub(super) fn start_load(&mut self) -> Task<Message> {
        self.req_id = self.req_id.wrapping_add(1);
        let current_req_id = self.req_id;
        let working_dir = self.working_dir.clone();
        let rel_path = self.rel_path.clone();
        let rev = self.rev.clone();
        self.state = ViewState::Loading;
        self.context_menu = None;
        self.selected_line = None;

        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let result = load_blame_sync(&working_dir, &rel_path, rev.as_deref());
            let _ = tx.send(result);
        });

        Task::perform(
            async move {
                rx.await.unwrap_or_else(|_| {
                    BlameLoadResult::Error(
                        "Blame worker thread terminated unexpectedly".to_string(),
                    )
                })
            },
            move |result| Message::BlameLoaded(current_req_id, result),
        )
    }

    /// 選択中行に紐づくコミットメタ情報を返します。
    pub(super) fn selected_commit(&self) -> Option<&BlameCommitMeta> {
        let idx = self.selected_line?;
        match &self.state {
            ViewState::Ready { lines, commits, .. } => {
                let line = lines.get(idx)?;
                commits.get(&line.commit_hash)
            }
            _ => None,
        }
    }
}

/// 内蔵 Blame ビューアを起動します。
pub fn run(req: BlameRequest) {
    crate::app_runner::run_app_with_subscription(
        |state: &BlameViewApp| format!("CrustGit - Blame ({})", state.rel_path),
        crate::app_runner::WindowConfig::new(iced::Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || BlameViewApp::new(req.clone()),
        BlameViewApp::update,
        BlameViewApp::view,
        BlameViewApp::subscription,
    );
}
