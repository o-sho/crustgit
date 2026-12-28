//! Submodules（サブモジュール管理）画面 UI モジュール。
//!
//! リポジトリ内のサブモジュール一覧（状態・パス・コミット・追従ブランチ）を表示し、
//! 選択したサブモジュールに対する `Init`（同期）および `Update`（`--remote` 更新）を提供します。

mod data;
mod update;
mod view;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use iced::keyboard::Modifiers;
use iced::{Point, Size, Task};

use crate::i18n::Lang;
use crate::selection::SelectionState;
use crate::settings::AppSettings;

/// Submodules 画面のデフォルトウィンドウ幅（`docs/ui.md` 0.1 / 8章準拠）。
pub(super) const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// Submodules 画面のデフォルトウィンドウ高さ（`docs/ui.md` 0.1 / 8章準拠）。
pub(super) const DEFAULT_WINDOW_HEIGHT: f32 = 460.0;
/// Submodules 画面の最小ウィンドウ幅（`docs/ui.md` 0.1 / 8章準拠）。
pub(super) const MIN_WINDOW_WIDTH: f32 = 560.0;
/// Submodules 画面の最小ウィンドウ高さ（`docs/ui.md` 0.1 / 8章準拠）。
pub(super) const MIN_WINDOW_HEIGHT: f32 = 360.0;
/// リスト行の固定高さ（`docs/ui.md` 0.3 / 0.6章準拠）。
pub(super) const ROW_HEIGHT: f32 = 22.0;
/// コミットツールチップのメッセージ最大文字数。
pub(super) const TOOLTIP_MSG_MAX_CHARS: usize = 80;

/// サブモジュールの状態種別（`git submodule status` の先頭文字に対応）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmoduleStatus {
    /// 同期済み（先頭文字が空白 `' '`）：親リポジトリの記録コミットと一致。
    Synced,
    /// 未初期化（先頭文字が `'-'`）：まだ `init` / `update` されていない。
    Uninitialized,
    /// 変更あり（先頭文字が `'+'`）：現在チェックアウトされているコミットが親の記録と異なる。
    Modified,
    /// 競合中（先頭文字が `'U'`）：マージコンフリクトが発生している。
    Conflict,
}

/// サブモジュール一覧の1行分のデータ。
#[derive(Debug, Clone)]
pub struct SubmoduleEntry {
    /// サブモジュールの状態種別。
    pub status: SubmoduleStatus,
    /// リポジトリルートからの相対パス。
    pub path: String,
    /// コミットハッシュの短縮形（先頭7文字）。
    pub short_hash: String,
    /// `.gitmodules` に設定されている追従ブランチ名（未設定時は `None`）。
    pub branch: Option<String>,
    /// コミットセルにホバーした際に表示する詳細ツールチップ文字列。
    pub commit_tooltip: Option<String>,
}

/// 右クリック時に表示するコンテキストメニューの状態。
#[derive(Debug, Clone)]
pub(super) struct ContextMenuState {
    /// メニューを表示するウィンドウ内の座標。
    pub(super) position: Point,
    /// 右クリックされた行のインデックス（`entries` の添字）。
    pub(super) entry_index: usize,
}

/// Submodules 管理画面のメッセージ（Iced のイベントループで処理されるアクション）。
#[derive(Debug, Clone)]
pub enum Message {
    /// サブモジュール一覧の再読み込みを要求する（Refresh ボタン押下時）。
    Refresh,
    /// バックグラウンドでのサブモジュール一覧読み込み完了通知。
    Loaded(Result<Vec<SubmoduleEntry>, String>),
    /// 待機していたサブアプリ（`submodule-update` 等）のプロセス終了通知。
    DispatchExited,
    /// 「再帰的に実行（--recursive）」チェックボックスの切り替え。
    RecursiveToggled(bool),
    /// リスト行の左クリック（単一選択・修飾キーによる複数選択・ダブルクリック判定）。
    RowClicked(usize),
    /// リスト行の右クリック（選択更新＋コンテキストメニュー表示）。
    RowRightClicked(usize),
    /// リスト行のダブルクリック（初期化済みなら Changes 画面を開く）。
    RowDoubleClicked(usize),
    /// リストの空白領域クリックによる選択解除。
    ClearSelection,
    /// コンテキストメニューから対象サブモジュールの Changes 画面を開く。
    OpenSubmoduleChanges(String),
    /// コンテキストメニューから対象サブモジュールの Logs 画面を開く。
    OpenSubmoduleLogs(String),
    /// コンテキストメニュー外クリック等によるメニュー閉じ。
    DismissContextMenu,
    /// `Init` ボタン押下（`submodule-update` を通常モードで起動）。
    RunInit,
    /// `Update` ボタン押下（`submodule-update` を `--remote` モードで起動）。
    RunUpdate,
    /// キーボード修飾キー（Ctrl / Shift / Command 等）の状態変化。
    ModifiersChanged(Modifiers),
    /// マウスカーソル移動（右クリックメニューの表示位置特定用）。
    CursorMoved(Point),
    /// ウィンドウリサイズイベント（メニュー位置クランプ用に記録）。
    WindowResized(Size),
    /// Ctrl+A / Cmd+A による全行選択。
    SelectAll,
    /// Escape キー押下（エラーダイアログまたはコンテキストメニューを閉じる）。
    EscapePressed,
    /// エラーダイアログ内のメッセージをクリップボードへコピー。
    CopyError,
    /// エラーダイアログを閉じる。
    CloseErrorDialog,
    /// Close ボタン押下によるウィンドウ終了。
    CloseWindow,
}

/// Submodules 管理画面ビュー構造体。
pub struct SubmodulesView {
    /// 対象リポジトリのルートディレクトリ。
    pub(super) working_dir: PathBuf,
    /// 現在の表示言語設定。
    pub(super) lang: Lang,
    /// 読み込まれたサブモジュール一覧。
    pub(super) entries: Vec<SubmoduleEntry>,
    /// 一覧のバックグラウンド読み込み中フラグ。
    pub(super) loading: bool,
    /// `Init` / `Update` 実行時に `--recursive` を有効にするかどうか。
    pub(super) recursive: bool,
    /// 行の選択状態管理（単一・Ctrl/Shift 複数選択対応）。
    pub(super) sel: SelectionState,
    /// 現在の修飾キー押下状態。
    pub(super) modifiers: Modifiers,
    /// 現在のマウスカーソル座標。
    pub(super) cursor_position: Point,
    /// 現在のウィンドウサイズ（メニュー位置クランプ用）。
    pub(super) window_size: Size,
    /// 表示中のコンテキストメニュー状態（非表示時は `None`）。
    pub(super) context_menu: Option<ContextMenuState>,
    /// 表示中のエラーダイアログメッセージ（非表示時は `None`）。
    pub(super) error_dialog: Option<String>,
    /// ダブルクリック判定用の前回クリック情報 `(行インデックス, クリック時刻)`。
    pub(super) last_click: Option<(usize, std::time::Instant)>,
}

impl SubmodulesView {
    /// 新しい `SubmodulesView` を生成し、サブモジュール一覧の非同期読み込みを開始します。
    pub fn new(working_dir: PathBuf) -> (Self, Task<Message>) {
        // 設定ファイルから言語設定を読み込む
        let settings = AppSettings::load();
        let mut view = Self {
            working_dir,
            lang: settings.language,
            entries: Vec::new(),
            loading: false,
            recursive: true,
            sel: SelectionState::default(),
            modifiers: Modifiers::empty(),
            cursor_position: Point::ORIGIN,
            window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            context_menu: None,
            error_dialog: None,
            last_click: None,
        };
        // 初回のサブモジュール一覧読み込みタスクを実行
        let task = view.trigger_refresh();
        (view, task)
    }
}

/// Submodules 管理画面を起動します（Iced アプリケーションのエントリポイント）。
pub fn run_submodules_view(working_dir: PathBuf) {
    // Iced アプリケーションの構築と実行
    crate::app_runner::run_app_with_subscription(
        "CrustGit - Submodules",
        crate::app_runner::WindowConfig::new(Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || SubmodulesView::new(working_dir.clone()),
        SubmodulesView::update,
        SubmodulesView::view,
        SubmodulesView::subscription,
    );
}
