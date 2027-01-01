//! 内蔵簡易 Diff ビューア（Unified 1 ペイン型）UI モジュール。
//!
//! 任意のリビジョンペア（`HEAD` vs `:0`、`:0` vs `WORKING_TREE`、`stash@{n}^` vs `stash@{n}` 等）の
//! バイト列を非同期で取得し、左右独立のエンコード/バイナリ判定、5MB / 10,000文字ガードを経て
//! `similar` クレートによる行ベース差分を単一の双方向仮想スクロールで描画します。

mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::path::PathBuf;
use std::thread;

use iced::Task;
use iced::futures::channel::oneshot;
use iced::widget::{Id, scrollable};

use crate::git::command::strip_unc_prefix;
use crate::i18n::Lang;

#[allow(unused_imports)]
pub use crate::encoding::{
    MAX_VIEWER_FILE_BYTES as MAX_FILE_BYTES, MAX_VIEWER_LINE_CHARS as MAX_LINE_CHARS,
    has_oversized_line,
};
#[allow(unused_imports)]
pub use data::{
    build_diff_rows, compute_pane_format_badges, launch_diff, launch_diff_with,
    launch_external_diff_with,
};

use data::load_and_compute_diff;
use view::LineNumberCache;

/// 作業ツリー上のファイルを直接読み込むための特別リビジョン識別子。
pub const WORKING_TREE_REV: &str = "WORKING_TREE";

/// Diff 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Diff 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;
/// Diff 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Diff 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 480.0;

/// 内蔵簡易 Diff ビューアへの起動リクエスト。
#[derive(Debug, Clone)]
pub struct DiffRequest {
    /// リポジトリのルート作業ディレクトリ。
    pub working_dir: PathBuf,
    /// 表示対象のリポジトリ相対パス。
    pub path: String,
    /// リネーム・コピー時の変更前パス。
    pub old_path: Option<String>,
    /// 比較元リビジョン（例: `"HEAD"`, `":0"`, `"stash@{0}^"`, `EMPTY_TREE_HASH`）。
    pub left_rev: String,
    /// 比較先リビジョン（例: `":0"`, `"WORKING_TREE"`, `"stash@{0}"`）。
    pub right_rev: String,
    /// ヘッダー表示用の左側ラベル。
    pub left_label: String,
    /// ヘッダー表示用の右側ラベル。
    pub right_label: String,
    /// マージコミットの `--remerge-diff` モードを有効にするフラグ。
    pub remerge_diff: bool,
}

/// 差分行の変更種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    /// 変更なし。
    Equal,
    /// 削除行（左側のみ）。
    Delete,
    /// 追加行（右側のみ）。
    Insert,
}

/// Unified 1 ペインの 1 行分の表示データ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    /// 比較元（旧）の 1-based 行番号（追加行の場合は `None`）。
    pub left_line_no: Option<usize>,
    /// 比較先（新）の 1-based 行番号（削除行の場合は `None`）。
    pub right_line_no: Option<usize>,
    /// 行種別（`Equal` / `Delete` / `Insert`）。
    pub kind: DiffLineKind,
    /// 行テキスト。
    pub text: String,
}

/// カラムヘッダー内のメタデータセル（エンコード / 改行コード）の強調表示スタイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderCellStyle {
    /// 差分・警告なし（背景塗りなし＋通常文字色）。
    Normal,
    /// 左右リビジョン間に差異あり（アンバー帯＋白文字）。
    Diff,
    /// 改行コード混在（`LineEnding::Mixed`）検知（クリムゾン帯＋白文字）。
    Mixed,
}

/// 左右ペイン別のエンコード・改行コードバッジ表示情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneFormatBadges {
    pub left_enc: String,
    pub left_eol: String,
    pub right_enc: String,
    pub right_eol: String,
    pub left_enc_style: HeaderCellStyle,
    pub right_enc_style: HeaderCellStyle,
    pub left_eol_style: HeaderCellStyle,
    pub right_eol_style: HeaderCellStyle,
}

/// 非同期差分読み込み結果。
#[derive(Debug, Clone)]
pub enum DiffLoadResult {
    /// 差分計算完了。
    Ready {
        rows: Vec<DiffRow>,
        badges: PaneFormatBadges,
        left_empty: bool,
        right_empty: bool,
    },
    /// 5MB または 10,000 文字制限超過によるスキップ。
    SkippedLargeFile { badges: Option<PaneFormatBadges> },
    /// バイナリファイル検知によるスキップ。
    BinarySkipped,
    /// 読み込みエラー。
    Error(String),
}

/// ビューアの現在の表示状態。
pub(in crate::views::diff_view) enum ViewState {
    /// バックグラウンドで取得・差分計算中。
    Loading,
    /// 差分計算完了・表示可能。
    Ready {
        rows: Vec<DiffRow>,
        line_no_cache: LineNumberCache,
        badges: PaneFormatBadges,
        max_code_width: f32,
        left_empty: bool,
        right_empty: bool,
    },
    /// ファイルサイズまたは1行文字数上限超過のためスキップ。
    SkippedLargeFile { badges: Option<PaneFormatBadges> },
    /// バイナリファイル検知のためスキップ。
    BinarySkipped,
    /// エラー発生。
    Error(String),
}

/// 内蔵簡易 Diff ビューアを別プロセス（独立 OS ウィンドウ）として起動します。
pub fn spawn_builtin_diff(req: &DiffRequest) {
    let clean_dir = strip_unc_prefix(&req.working_dir);
    let mut args: Vec<std::ffi::OsString> = vec![
        "--internal-diff".into(),
        clean_dir.into_os_string(),
        req.path.clone().into(),
        "--left-rev".into(),
        req.left_rev.clone().into(),
        "--right-rev".into(),
        req.right_rev.clone().into(),
        "--left-label".into(),
        req.left_label.clone().into(),
        "--right-label".into(),
        req.right_label.clone().into(),
    ];
    if let Some(old) = &req.old_path {
        args.push("--old-path".into());
        args.push(old.into());
    }
    if req.remerge_diff {
        args.push("--remerge-diff".into());
    }
    if let Err(e) = crate::process::spawn_self_detached(&args, None) {
        crate::logger::log_line("ERROR", &e);
    }
}

/// `DiffViewApp` のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// バックグラウンドでの差分計算が完了した。
    DiffLoaded(DiffLoadResult),
    /// Diff テーブルのスクロール位置が更新された。
    Scrolled(scrollable::Viewport),
    /// 前の変更箇所（ハンク）へジャンプする。
    PrevHunk,
    /// 次の変更箇所（ハンク）へジャンプする。
    NextHunk,
    /// ウィンドウリサイズイベント。
    WindowResized(iced::Size),
    /// ウィンドウを閉じる（Close ボタン / Escape キー）。
    CloseRequested,
}

/// 内蔵簡易 Diff ビューアアプリケーション（独立ウィンドウ）。
pub struct DiffViewApp {
    /// 起動時の比較リクエスト情報。
    pub(super) req: DiffRequest,
    /// アプリケーション表示言語。
    pub(super) lang: Lang,
    /// 現在の表示状態。
    pub(in crate::views::diff_view) state: ViewState,
    /// 仮想スクロール用の現在の縦スクロールオフセット。
    pub(super) scroll_offset_y: f32,
    /// 仮想スクロール用の現在のビューポート高さ。
    pub(super) viewport_height: f32,
    /// 仮想スクロール用の現在のビューポート幅。
    pub(super) viewport_width: f32,
    /// スクロール制御用 ID。
    pub(super) scroll_id: Id,
    /// 変更箇所（ハンク）の先頭行インデックス一覧。
    pub(super) hunk_indices: Vec<usize>,
    /// 現在選択中のハンクカーソル。
    pub(super) active_hunk_cursor: usize,
}

impl DiffViewApp {
    /// リクエストを受け取り、バックグラウンドで差分データ取得・計算を開始します。
    pub fn new(req: DiffRequest) -> (Self, Task<Message>) {
        // 差分取得・計算はブロッキング I/O（git コマンドやファイル読み込み）を伴うため、
        // 別スレッドで実行し、結果を oneshot チャンネル経由で iced の Task へ渡す。
        let req_clone = req.clone();
        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let result = load_and_compute_diff(&req_clone);
            let _ = tx.send(result);
        });

        let task = Task::perform(
            async move {
                rx.await.unwrap_or_else(|_| {
                    DiffLoadResult::Error("Diff worker thread terminated unexpectedly".to_string())
                })
            },
            Message::DiffLoaded,
        );

        (
            Self {
                req,
                lang: crate::settings::AppSettings::load().language,
                state: ViewState::Loading,
                scroll_offset_y: 0.0,
                viewport_height: 600.0,
                viewport_width: DEFAULT_WINDOW_WIDTH - 24.0,
                scroll_id: Id::new("diff_view_scroll"),
                hunk_indices: Vec::new(),
                active_hunk_cursor: 0,
            },
            task,
        )
    }
}

/// 内蔵簡易 Diff ビューアを起動します。
pub fn run_diff_view(req: DiffRequest) {
    crate::app_runner::run_app_with_subscription(
        |state: &DiffViewApp| format!("CrustGit - Diff ({})", state.req.path),
        crate::app_runner::WindowConfig::new(iced::Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || DiffViewApp::new(req.clone()),
        DiffViewApp::update,
        DiffViewApp::view,
        DiffViewApp::subscription,
    );
}
