//! 内蔵 Blame 画面モジュール（UI・状態管理・非同期読み込み・履歴遷移）。
//!
//! 独立ウィンドウとして起動され、`git blame --porcelain` の結果を仮想スクロールで
//! 高速に描画する。サブモジュール構成は以下のとおり:
//! - `data`: `git blame` の同期実行・porcelain パース・ヒートマップ・検索ロジック（非 UI）
//! - `update`: Elm アーキテクチャの `update` 実装・キーボード購読・外部画面ディスパッチ
//! - `view`: 3 層固定レイアウト・仮想スクロール一覧・ツールチップ・右クリックメニュー描画
//! - `tests`: `data` モジュールの単体テスト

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
/// コード本文・ガター部（ハッシュ・行番号）のフォントサイズ（px）。
pub(super) const CODE_FONT_SIZE: f32 = 13.0;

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
///
/// 親コミットへ遡る際や履歴移動時に、表示対象とスクロール位置を復元するために保持する。
#[derive(Debug, Clone)]
pub(super) struct BlameHistoryEntry {
    /// 履歴時点のリポジトリ相対パス（リネーム追従で変化しうる）。
    pub(super) rel_path: String,
    /// 履歴時点のリビジョン（`None` の場合は作業ツリー）。
    pub(super) rev: Option<String>,
    /// 履歴時点の垂直スクロール位置（px）。
    pub(super) scroll_offset_y: f32,
}

/// 右クリックコンテキストメニューの表示状態。
#[derive(Debug, Clone)]
pub(super) struct BlameContextMenuState {
    /// 右クリック時のマウス座標（ウィンドウ内座標系）。
    pub(super) pos: Point,
    /// 右クリックされた行の 0 始まりインデックス。
    pub(super) line_idx: usize,
}

/// Blame ビューアの表示状態。
pub(super) enum ViewState {
    /// バックグラウンドで `git blame` を取得中。
    Loading,
    /// 読み込み成功・一覧描画可能。
    Ready {
        /// Blame 対象ファイルの全行データ。
        lines: Vec<BlameLine>,
        /// コミットハッシュをキーとしたメタ情報マップ。
        commits: HashMap<String, BlameCommitMeta>,
        /// 検出された文字エンコーディングと改行コード。
        format: FileFormat,
        /// コミットハッシュごとの経過時間ヒートマップ段階（0..=4）。
        heat_buckets: HashMap<String, u8>,
        /// 横スクロール幅の算出に使う実測最大コード幅（px）。
        max_code_width: f32,
        /// 描画のたびにフォーマットし直さないためのツールチップ文字列キャッシュ。
        tooltip_cache: HashMap<String, String>,
        /// 描画のたびに数値→文字列変換しないための行番号表示キャッシュ。
        line_no_cache: Vec<String>,
    },
    /// ファイルサイズが上限を超えたため表示をスキップした状態。
    SkippedLargeFile,
    /// バイナリファイルと判定されたため表示をスキップした状態。
    SkippedBinary,
    /// 1 行の文字数が上限を超えたため表示をスキップした状態。
    SkippedOversizedLine,
    /// 読み込みやパースに失敗した状態（エラーメッセージを保持）。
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
    /// 指定コミット情報をクリップボードにコピーする。
    CopyCommitInfo(String),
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
    /// 通知モーダルを閉じる。
    DismissNotice,
    /// ウィンドウサイズが変更された。
    WindowResized(iced::Size),
    /// ウィンドウを閉じる。
    CloseRequested,
}

/// 内蔵 Blame ビューアアプリケーション（独立ウィンドウ）。
pub struct BlameViewApp {
    /// リポジトリのルート作業ディレクトリ。
    pub(super) working_dir: PathBuf,
    /// 現在表示中のリポジトリ相対パス。
    pub(super) rel_path: String,
    /// 現在表示中のリビジョン（`None` の場合は作業ツリー）。
    pub(super) rev: Option<String>,
    /// UI 表示言語。
    pub(super) lang: Lang,
    /// 現在のビュー状態。
    pub(super) state: ViewState,
    /// 発行済み読み込みリクエストの連番（古い非同期結果の破棄に使用）。
    pub(super) req_id: u64,
    /// 戻る履歴スタック。
    pub(super) back_stack: Vec<BlameHistoryEntry>,
    /// 進む履歴スタック。
    pub(super) forward_stack: Vec<BlameHistoryEntry>,
    /// 現在選択中の行インデックス（0 始まり）。
    pub(super) selected_line: Option<usize>,
    /// 軽量検索のクエリおよび一致行状態。
    pub(super) find: BlameFindState,
    /// 検索入力欄がフォーカス中とみなされているか。
    pub(super) find_focused: bool,
    /// 表示中の右クリックコンテキストメニュー（非表示時は `None`）。
    pub(super) context_menu: Option<BlameContextMenuState>,
    /// 最新のマウスカーソル位置（右クリックメニューの表示位置決定に使用）。
    pub(super) cursor_pos: Point,
    /// 現在の垂直スクロールオフセット（px）。
    pub(super) scroll_offset_y: f32,
    /// 現在のスクロールビューポート高さ（px）。
    pub(super) viewport_height: f32,
    /// 現在のスクロールビューポート幅（px）。
    pub(super) viewport_width: f32,
    /// 現在のウィンドウ幅（メニューのはみ出し防止クランプに使用）。
    pub(super) window_width: f32,
    /// 現在のウィンドウ高さ（メニューのはみ出し防止クランプに使用）。
    pub(super) window_height: f32,
    /// 読み込み完了後に一度だけ復元する予定の垂直スクロール位置（px）。
    pub(super) pending_restore_scroll_y: Option<f32>,
    /// 外部 Diff ツール起動エラー等を表示する通知モーダルメッセージ。
    pub(super) notice_dialog: Option<String>,
    /// 仮想スクロール領域のウィジェット ID。
    pub(super) scroll_id: Id,
    /// 検索入力欄のウィジェット ID。
    pub(super) find_input_id: Id,
}

impl BlameViewApp {
    /// リクエストを受け取り、バックグラウンドで Blame 取得を開始します。
    pub fn new(req: BlameRequest) -> (Self, Task<Message>) {
        // 初期状態を構築（viewport_height は初回スクロールイベント前の仮値）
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
            viewport_width: DEFAULT_WINDOW_WIDTH - 24.0,
            window_width: DEFAULT_WINDOW_WIDTH,
            window_height: DEFAULT_WINDOW_HEIGHT,
            pending_restore_scroll_y: None,
            notice_dialog: None,
            scroll_id: Id::new("blame_view_scroll"),
            find_input_id: Id::new("blame_find_input"),
        };
        let task = app.start_load();
        (app, task)
    }

    /// 現在の `rel_path` / `rev` を対象に非同期 Blame 読み込みを開始します。
    ///
    /// 連番の `req_id` をインクリメントして返し、後続の再読み込み中に届いた
    /// 古いレスポンスは `update` 側で破棄できるようにしている。
    pub(super) fn start_load(&mut self) -> Task<Message> {
        // wrapping_add により長期稼働時のオーバーフローを避ける
        self.req_id = self.req_id.wrapping_add(1);
        let current_req_id = self.req_id;
        let working_dir = self.working_dir.clone();
        let rel_path = self.rel_path.clone();
        let rev = self.rev.clone();
        self.state = ViewState::Loading;
        self.context_menu = None;
        self.selected_line = None;

        // 同期の git blame 実行で UI スレッドをブロックしないよう別スレッドで実行し、
        // oneshot チャネル経由で結果を iced の Task へ受け渡す。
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
        |_: &BlameViewApp| "CrustGit - Blame".to_string(),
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
