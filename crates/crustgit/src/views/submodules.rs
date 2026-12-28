//! Submodules（サブモジュール管理）画面 UI モジュール。
//!
//! リポジトリ内のサブモジュール一覧（状態・パス・コミット・追従ブランチ）を表示し、
//! 選択したサブモジュールに対する `Init`（同期）および `Update`（`--remote` 更新）を提供します。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use iced::keyboard::{self, key::Named, Key, Modifiers};
use iced::widget::{
    button, checkbox, column, container, mouse_area, row, rule, scrollable, space, stack, text,
    tooltip, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Size, Subscription, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git::repo::GitRepo;
use crate::i18n::{tr, tr_selected_count, Lang, TextKey};
use crate::logger;
use crate::selection::SelectionState;
use crate::settings::AppSettings;
use crate::views::{badge_container, icon_menu_button};

/// Submodules 画面のデフォルトウィンドウ幅（`docs/ui.md` 0.1 / 8章準拠）。
const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// Submodules 画面のデフォルトウィンドウ高さ（`docs/ui.md` 0.1 / 8章準拠）。
const DEFAULT_WINDOW_HEIGHT: f32 = 460.0;
/// Submodules 画面の最小ウィンドウ幅（`docs/ui.md` 0.1 / 8章準拠）。
const MIN_WINDOW_WIDTH: f32 = 560.0;
/// Submodules 画面の最小ウィンドウ高さ（`docs/ui.md` 0.1 / 8章準拠）。
const MIN_WINDOW_HEIGHT: f32 = 360.0;
/// リスト行の固定高さ（`docs/ui.md` 0.3 / 0.6章準拠）。
const ROW_HEIGHT: f32 = 22.0;
/// コミットツールチップのメッセージ最大文字数。
const TOOLTIP_MSG_MAX_CHARS: usize = 80;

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

impl SubmoduleStatus {
    /// 現在の表示言語に応じた状態バッジのラベル文字列を返します。
    fn label(self, lang: Lang) -> &'static str {
        match self {
            SubmoduleStatus::Synced => tr(lang, TextKey::SubmoduleStatusSynced),
            SubmoduleStatus::Uninitialized => tr(lang, TextKey::SubmoduleStatusUninitialized),
            SubmoduleStatus::Modified => tr(lang, TextKey::SubmoduleStatusModified),
            SubmoduleStatus::Conflict => tr(lang, TextKey::SubmoduleStatusConflict),
        }
    }

    /// 状態種別に応じたバッジの背景色を返します。
    fn badge_color(self, theme: crate::theme::ResolvedTheme) -> Color {
        match self {
            SubmoduleStatus::Synced => crate::theme::color(theme, crate::theme::ColorKey::BadgeSuccessBg),
            SubmoduleStatus::Uninitialized => crate::theme::color(theme, crate::theme::ColorKey::BadgeNeutralBg),
            SubmoduleStatus::Modified => crate::theme::color(theme, crate::theme::ColorKey::BadgeWarningBg),
            SubmoduleStatus::Conflict => crate::theme::color(theme, crate::theme::ColorKey::BadgeErrorBg),
        }
    }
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
struct ContextMenuState {
    /// メニューを表示するウィンドウ内の座標。
    position: Point,
    /// 右クリックされた行のインデックス（`entries` の添字）。
    entry_index: usize,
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
    working_dir: PathBuf,
    /// 現在の表示言語設定。
    lang: Lang,
    /// 読み込まれたサブモジュール一覧。
    entries: Vec<SubmoduleEntry>,
    /// 一覧のバックグラウンド読み込み中フラグ。
    loading: bool,
    /// `Init` / `Update` 実行時に `--recursive` を有効にするかどうか。
    recursive: bool,
    /// 行の選択状態管理（単一・Ctrl/Shift 複数選択対応）。
    sel: SelectionState,
    /// 現在の修飾キー押下状態。
    modifiers: Modifiers,
    /// 現在のマウスカーソル座標。
    cursor_position: Point,
    /// 現在のウィンドウサイズ（メニュー位置クランプ用）。
    window_size: Size,
    /// 表示中のコンテキストメニュー状態（非表示時は `None`）。
    context_menu: Option<ContextMenuState>,
    /// 表示中のエラーダイアログメッセージ（非表示時は `None`）。
    error_dialog: Option<String>,
    /// ダブルクリック判定用の前回クリック情報 `(行インデックス, クリック時刻)`。
    last_click: Option<(usize, std::time::Instant)>,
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

    /// バックグラウンドでサブモジュール一覧の再読み込みを開始します。
    fn trigger_refresh(&mut self) -> Task<Message> {
        self.loading = true;
        let dir = self.working_dir.clone();
        // 別スレッドで `load_submodules` を実行し、完了後に `Message::Loaded` を発火
        Task::perform(async move { load_submodules(&dir) }, Message::Loaded)
    }

    /// 自身の実行ファイルをサブアプリ（`submodule-update` / `changes` / `logs` 等）として起動します。
    ///
    /// * `args` - サブプロセスに渡すコマンドライン引数。
    /// * `wait_refresh` - `true` の場合はプロセス終了を待機し、終了時に `Message::DispatchExited` を発火して一覧を再読み込みする。
    fn dispatch_subapp(&self, args: Vec<String>, wait_refresh: bool) -> Task<Message> {
        let Ok(exe) = std::env::current_exe() else {
            return Task::none();
        };
        logger::log_line("DISPATCH", &format!("args={args:?}"));
        if wait_refresh {
            // サブアプリ終了を待機し、完了後に一覧をリフレッシュする
            Task::perform(
                async move {
                    match Command::new(exe).args(&args).spawn() {
                        Ok(mut child) => {
                            let _ = child.wait();
                        }
                        Err(e) => {
                            logger::log_line(
                                "ERROR",
                                &format!("Failed to spawn subapp ({args:?}): {e}"),
                            );
                        }
                    }
                },
                |_| Message::DispatchExited,
            )
        } else {
            // 起動のみ行い、終了は待機しない（Changes / Logs 画面など）
            if let Err(e) = Command::new(exe).args(&args).spawn() {
                logger::log_line(
                    "ERROR",
                    &format!("Failed to spawn subapp ({args:?}): {e}"),
                );
            }
            Task::none()
        }
    }

    /// 選択中のサブモジュールを対象に `submodule-update` コンソール画面（即時実行モード）を起動します。
    ///
    /// * `remote` - `true` の場合は `--remote` を付与（`Update` 動作）、`false` の場合は付与しない（`Init` 動作）。
    fn launch_submodule_update(&self, remote: bool) -> Task<Message> {
        // 選択中の行インデックスから対象サブモジュールの相対パス一覧を収集
        let selected_paths: Vec<String> = self
            .sel
            .sorted_indices()
            .into_iter()
            .filter_map(|i| self.entries.get(i).map(|e| e.path.clone()))
            .collect();
        if selected_paths.is_empty() {
            return Task::none();
        }
        // サブアプリ起動用の引数を組み立てる
        let mut args = vec![
            "submodule-update".to_string(),
            self.working_dir.to_string_lossy().into_owned(),
            "--exec".to_string(),
        ];
        if remote {
            args.push("--remote".to_string());
        }
        if !self.recursive {
            args.push("--no-recursive".to_string());
        }
        for p in selected_paths {
            args.push("--path".to_string());
            args.push(p);
        }
        // 更新完了後に一覧を再読み込みするため `wait_refresh = true` で起動
        self.dispatch_subapp(args, true)
    }

    /// 状態更新処理（Iced の Update フェーズ）。
    ///
    /// 各 `Message` に応じてビューの状態を更新し、必要に応じて非同期 `Task` を返します。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // 手動リフレッシュ：読み込み中でなければメニューを閉じて再読み込みを開始
            Message::Refresh => {
                if self.loading {
                    return Task::none();
                }
                self.context_menu = None;
                return self.trigger_refresh();
            }
            // サブモジュール一覧の読み込み完了：成功時は選択状態をクリアして一覧を更新、失敗時はエラーダイアログ表示
            Message::Loaded(res) => {
                self.loading = false;
                match res {
                    Ok(list) => {
                        self.sel.clear();
                        self.entries = list;
                    }
                    Err(e) => self.error_dialog = Some(e),
                }
            }
            // サブアプリ（submodule-update）終了時：最新の状態を反映するため一覧を再読み込み
            Message::DispatchExited => {
                return self.trigger_refresh();
            }
            // Recursive チェックボックスの状態切り替え
            Message::RecursiveToggled(val) => {
                self.recursive = val;
            }
            // リスト行の左クリック処理
            Message::RowClicked(idx) => {
                self.context_menu = None;
                let ctrl = self.modifiers.control() || self.modifiers.command();
                let shift = self.modifiers.shift();
                // 修飾キーが押されていない場合はダブルクリック判定（400ms以内の同一行連続クリック）を行う
                if !ctrl && !shift {
                    let now = std::time::Instant::now();
                    let is_double = self
                        .last_click
                        .is_some_and(|(prev, t)| prev == idx && now.duration_since(t).as_millis() < 400);
                    if is_double {
                        self.last_click = None;
                        return self.update(Message::RowDoubleClicked(idx));
                    }
                    self.last_click = Some((idx, now));
                } else {
                    self.last_click = None;
                }
                // 選択状態を更新（単一選択 / Ctrl トグル / Shift 範囲選択）
                self.sel.handle_left_click(idx, ctrl, shift);
            }
            // リスト行の右クリック処理：選択状態を更新し、現在のカーソル位置にコンテキストメニューを表示
            Message::RowRightClicked(idx) => {
                self.sel.handle_right_click(idx);
                self.context_menu = Some(ContextMenuState {
                    position: self.cursor_position,
                    entry_index: idx,
                });
            }
            // リスト行のダブルクリック処理：初期化済みサブモジュールであれば Changes 画面を開く
            Message::RowDoubleClicked(idx) => {
                self.context_menu = None;
                if let Some(entry) = self.entries.get(idx)
                    && entry.status != SubmoduleStatus::Uninitialized {
                        let sub_dir = self.working_dir.join(&entry.path);
                        return self.dispatch_subapp(
                            vec![
                                "changes".to_string(),
                                sub_dir.to_string_lossy().into_owned(),
                            ],
                            false,
                        );
                    }
            }
            // リストの空白領域クリック：コンテキストメニューと選択状態をすべて解除
            Message::ClearSelection => {
                self.context_menu = None;
                self.sel.clear();
                self.last_click = None;
            }
            // コンテキストメニュー「Open Changes」：対象サブモジュールの Changes 画面を起動
            Message::OpenSubmoduleChanges(rel_path) => {
                self.context_menu = None;
                let sub_dir = self.working_dir.join(&rel_path);
                return self.dispatch_subapp(
                    vec![
                        "changes".to_string(),
                        sub_dir.to_string_lossy().into_owned(),
                    ],
                    false,
                );
            }
            // コンテキストメニュー「Open Logs」：対象サブモジュールの Logs 画面を起動
            Message::OpenSubmoduleLogs(rel_path) => {
                self.context_menu = None;
                let sub_dir = self.working_dir.join(&rel_path);
                return self.dispatch_subapp(
                    vec![
                        "logs".to_string(),
                        sub_dir.to_string_lossy().into_owned(),
                    ],
                    false,
                );
            }
            // コンテキストメニュー外クリック等によるメニュー非表示
            Message::DismissContextMenu => {
                self.context_menu = None;
            }
            // `Init` ボタン押下：通常モード（remote=false）で submodule-update を起動
            Message::RunInit => {
                self.context_menu = None;
                return self.launch_submodule_update(false);
            }
            // `Update` ボタン押下：`--remote` モード（remote=true）で submodule-update を起動
            Message::RunUpdate => {
                self.context_menu = None;
                return self.launch_submodule_update(true);
            }
            // 修飾キー状態・カーソル位置・ウィンドウ位置/サイズの更新
            Message::ModifiersChanged(mods) => {
                self.modifiers = mods;
            }
            Message::CursorMoved(pos) => {
                self.cursor_position = pos;
            }
            Message::WindowResized(size) => {
                self.window_size = size;
            }
            // Ctrl+A / Cmd+A：エラーダイアログ非表示かつ一覧が空でなければ全行選択
            Message::SelectAll => {
                if self.error_dialog.is_none() && !self.entries.is_empty() {
                    self.sel.selected = (0..self.entries.len()).collect();
                }
            }
            // Escape キー：エラーダイアログ表示中ならダイアログを閉じ、そうでなければコンテキストメニューを閉じる
            Message::EscapePressed => {
                if self.error_dialog.is_some() {
                    self.error_dialog = None;
                } else {
                    self.context_menu = None;
                }
            }
            // エラーダイアログの「Copy」ボタン：エラー内容をクリップボードに書き込む
            Message::CopyError => {
                if let Some(err) = &self.error_dialog {
                    return iced::clipboard::write(err.clone());
                }
            }
            // エラーダイアログを閉じる
            Message::CloseErrorDialog => {
                self.error_dialog = None;
            }
            // 「Close」ボタン押下：ウィンドウを閉じる
            Message::CloseWindow => {
                return iced::window::latest().and_then(iced::window::close);
            }
        }
        Task::none()
    }

    /// キーボードショートカット・修飾キー・カーソル・ウィンドウイベント監視（Iced の Subscription フェーズ）。
    pub fn subscription(&self) -> Subscription<Message> {
        // キーボードショートカットの購読（Ctrl+A/Cmd+A で全選択、Escape でダイアログ/メニュー閉じ）
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: Key::Character(c),
                modifiers,
                ..
            } if c.as_str().eq_ignore_ascii_case("a")
                && (modifiers.control() || modifiers.command()) =>
            {
                Some(Message::SelectAll)
            }
            keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            } => Some(Message::EscapePressed),
            _ => None,
        });
        // 修飾キー変化、マウスカーソル移動、ウィンドウの移動・リサイズ・クローズイベントの購読
        let events = iced::event::listen_with(|event, _status, _id| match event {
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
                Some(Message::ModifiersChanged(m))
            }
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMoved(position))
            }
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            _ => None,
        });
        Subscription::batch([keys, events])
    }

    /// 画面全体の描画（Iced の View フェーズ）。
    ///
    /// レイアウト構成:
    /// 1. `top_bar`: 画面タイトル・リポジトリパス・Recursive チェックボックス・Refresh ボタン
    /// 2. `center`: サブモジュール一覧テーブル（Status / Path / Commit / Branch）または空メッセージ
    /// 3. `bottom_bar`: 選択件数・Init / Update / Close ボタン
    /// 4. オーバーレイ層（`stack`）: 右クリックコンテキストメニュー、エラーダイアログ
    pub fn view(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();

        // 1-a. ヘッダー行（アイコン + "Submodules" + "|" + リポジトリパス）
        let header_row = row![
            text(icons::SUBMODULES.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Submodules").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(self.working_dir.display().to_string())
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath))
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        // 1-b. Refresh ボタン（読み込み中は押下不可にする）
        let mut refresh_btn = button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(13))
            .padding([4, 8]);
        if !self.loading {
            refresh_btn = refresh_btn.on_press(Message::Refresh);
        }

        // 1. トップバー全体（ヘッダー行 + オプション/操作行）
        let top_bar = column![
            header_row,
            row![
                checkbox(self.recursive)
                    .label(tr(self.lang, TextKey::SubmoduleRecursiveLabel))
                    .on_toggle(Message::RecursiveToggled)
                    .size(15)
                    .text_size(13),
                space::horizontal(),
                if self.loading {
                    Element::from(
                        text(tr(self.lang, TextKey::LoadingLabel))
                            .size(12)
                            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
                    )
                } else {
                    Element::from(Space::new().width(0))
                },
                tooltip(
                    refresh_btn,
                    tooltip_box("Refresh"),
                    tooltip::Position::Bottom,
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        // 2. 中央エリア：サブモジュール一覧テーブル（空かつ読み込み完了時は案内テキストを表示）
        let center: Element<'_, Message> = if self.entries.is_empty() && !self.loading {
            mouse_area(
                container(
                    text(tr(self.lang, TextKey::NoSubmodules))
                        .size(13)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill),
            )
            .on_press(Message::ClearSelection)
            .into()
        } else {
            let bold_font = crate::fonts::ui_bold_font();
            // 2-a. テーブルヘッダー行（Status / Path / Commit / Branch）
            let header = container(
                row![
                    text("Status").size(13).font(bold_font).width(Length::Fixed(120.0)),
                    text("Path").size(13).font(bold_font).width(Length::Fill),
                    text("Commit").size(13).font(bold_font).width(Length::Fixed(90.0)),
                    text("Branch").size(13).font(bold_font).width(Length::Fixed(140.0)),
                ]
                .spacing(8)
                .padding([4, 10])
                .align_y(Alignment::Center),
            )
            .style(|theme| container::Style {
                background: Some(Background::Color(crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme))),
                ..Default::default()
            });

            // 2-b. テーブルデータ行の構築
            let mut rows_col = column![].spacing(1).width(Length::Fill);
            for (idx, entry) in self.entries.iter().enumerate() {
                let selected = self.sel.is_selected(idx);
                // 選択状態および奇数/偶数行に応じた背景色の決定（ゼブラストライプ）
                let bg = if selected {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::RowSelectedBg)
                } else if idx % 2 == 1 {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::SurfacePanelBg)
                } else {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::SurfaceCardBg)
                };

                // Status 列：状態に応じた色付きバッジ
                let status_badge = container(badge_container(
                    text(entry.status.label(self.lang))
                        .size(12)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                    entry.status.badge_color(resolved_theme),
                ))
                .width(Length::Fixed(120.0));

                // Path 列：サブモジュールの相対パス
                let path_cell = text(&entry.path)
                    .size(13)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fill);

                // Commit 列：短縮ハッシュ（等幅フォント）＋初期化済みならコミット詳細ツールチップ
                let commit_label = text(&entry.short_hash)
                    .font(crate::fonts::mono_font())
                    .size(13);
                let commit_cell: Element<'_, Message> = if let Some(tip) = &entry.commit_tooltip {
                    container(tooltip(
                        commit_label,
                        tooltip_box(tip.as_str()),
                        tooltip::Position::Top,
                    ))
                    .width(Length::Fixed(90.0))
                    .into()
                } else {
                    container(commit_label)
                        .width(Length::Fixed(90.0))
                        .into()
                };

                // Branch 列：追従ブランチ名（未設定時は "-"）
                let branch_cell = text(entry.branch.as_deref().unwrap_or("-"))
                    .size(13)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fixed(140.0));

                let row_content = container(
                    row![status_badge, path_cell, commit_cell, branch_cell]
                        .spacing(8)
                        .padding([0, 10])
                        .align_y(Alignment::Center),
                )
                .width(Length::Fill)
                .height(Length::Fixed(ROW_HEIGHT))
                .center_y(Length::Fixed(ROW_HEIGHT))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    ..Default::default()
                });

                // 行ごとの左クリック（選択/ダブルクリック）・右クリック（コンテキストメニュー）イベントを紐付け
                let interactive_row = mouse_area(row_content)
                    .on_press(Message::RowClicked(idx))
                    .on_right_press(Message::RowRightClicked(idx));

                rows_col = rows_col.push(interactive_row);
            }

            // スクロール可能なリスト本体（行以外の空白クリックで選択解除）
            let list_body = mouse_area(
                container(scrollable(rows_col).width(Length::Fill).height(Length::Fill))
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::ClearSelection);

            column![header, rule::horizontal(1), list_body]
                .height(Length::Fill)
                .into()
        };

        // 3. ボトムバー：選択件数表示と操作ボタン（Init / Update / Close）
        let selected_count = self.sel.sorted_indices().len();
        let can_run = selected_count > 0 && !self.loading;

        let mut init_btn = button(text(tr(self.lang, TextKey::InitButton)).size(13)).padding([6, 14]);
        let mut update_btn = button(text(tr(self.lang, TextKey::UpdateButton)).size(13)).padding([6, 14]);
        // 1件以上選択されており、かつ読み込み中でない場合のみ Init / Update を活性化
        if can_run {
            init_btn = init_btn.on_press(Message::RunInit);
            update_btn = update_btn.on_press(Message::RunUpdate);
        }

        let bottom_bar = row![
            text(tr_selected_count(self.lang, selected_count))
                .size(12)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            space::horizontal(),
            tooltip(
                init_btn,
                tooltip_box(tr(self.lang, TextKey::SubmoduleInitTooltip)),
                tooltip::Position::Top,
            ),
            tooltip(
                update_btn,
                tooltip_box(tr(self.lang, TextKey::SubmoduleUpdateTooltip)),
                tooltip::Position::Top,
            ),
            button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                .padding([6, 14])
                .on_press(Message::CloseWindow),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        // ベースレイヤーの組み立て
        let base = column![
            top_bar,
            rule::horizontal(1),
            center,
            rule::horizontal(1),
            bottom_bar,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        let mut layers: Vec<Element<'_, Message>> = vec![base.into()];

        // 4-a. コンテキストメニューオーバーレイ（右クリック時）
        if let Some(cm) = &self.context_menu
            && let Some(entry) = self.entries.get(cm.entry_index) {
                // 単一選択かつ初期化済みの場合のみ「Open Changes」「Open Logs」を活性化
                let single_initialized =
                    self.sel.selected.len() == 1 && entry.status != SubmoduleStatus::Uninitialized;
                let changes_item = menu_item(
                    icons::GIT_BRANCH_STAGED_CHANGES,
                    tr(self.lang, TextKey::OpenChangesButton),
                    single_initialized.then(|| Message::OpenSubmoduleChanges(entry.path.clone())),
                );
                let logs_item = menu_item(
                    icons::LOG,
                    tr(self.lang, TextKey::OpenLogsButton),
                    single_initialized.then(|| Message::OpenSubmoduleLogs(entry.path.clone())),
                );

                let menu_box = container(column![changes_item, logs_item].spacing(2).width(180.0))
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

                // ウィンドウ端からはみ出さないようにメニュー表示座標をクランプ
                let menu_w = 188.0_f32;
                let menu_h = 68.0_f32;
                let max_x = (self.window_size.width - menu_w - 8.0).max(0.0);
                let max_y = (self.window_size.height - menu_h - 8.0).max(0.0);
                let pos_x = cm.position.x.clamp(0.0, max_x);
                let pos_y = cm.position.y.clamp(0.0, max_y);

                let positioned = column![
                    Space::new().height(pos_y),
                    row![Space::new().width(pos_x), menu_box],
                ];

                // メニュー外の左・右クリックでメニューを閉じる透明オーバーレイ
                let overlay = mouse_area(
                    container(positioned)
                        .width(Length::Fill)
                        .height(Length::Fill),
                )
                .on_press(Message::DismissContextMenu)
                .on_right_press(Message::DismissContextMenu);

                layers.push(overlay.into());
            }

        // 4-b. エラーダイアログオーバーレイ（読み込み失敗時等）
        if let Some(err_msg) = &self.error_dialog {
            layers.push(crate::views::message_modal(
                crate::views::ModalSeverity::Error,
                "Operation Failed",
                scrollable(text(crate::git::output::sanitize_display_text(err_msg)).size(13))
                    .height(Length::Fixed(120.0)),
                460.0,
                Some(crate::views::ModalCopy {
                    tooltip_label: tr(self.lang, TextKey::CopyButton),
                    on_press: Message::CopyError,
                }),
                vec![
                    button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                        .padding([5, 12])
                        .on_press(Message::CloseErrorDialog)
                        .into(),
                ],
            ));
        }

        stack(layers).into()
    }
}

/// ツールチップ用の統一ダークスタイルコンテナを生成します。
fn tooltip_box<'a>(label: impl Into<String>) -> Element<'a, Message> {
    container(text(label.into()).size(12))
        .padding([4, 8])
        .style(|theme| container::Style {
            background: Some(Background::Color(crate::theme::ColorKey::TooltipBg.from_iced(theme))),
            border: Border {
                color: crate::theme::ColorKey::TooltipBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
}

/// コンテキストメニュー項目（非活性時はグレーアウト表示）。
fn menu_item<'a>(
    icon: char,
    label: impl Into<String>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    if let Some(msg) = on_press {
        icon_menu_button(icon, label, msg)
    } else {
        let resolved_theme = crate::theme::current_resolved_theme();
        let icon_box = container(
            text(icon.to_string())
                .font(ICON_FONT)
                .size(13)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextDisabled)),
        )
        .width(22.0)
        .center_x(22.0);
        let label_text = text(label.into())
            .size(13)
            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextDisabled));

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

/// `git submodule status` および `.gitmodules` からサブモジュール一覧を取得します。
pub fn load_submodules(working_dir: &Path) -> Result<Vec<SubmoduleEntry>, String> {
    // `git submodule status` を実行して全サブモジュールの状態・ハッシュ・パスを取得
    let out = GitRepo::new(working_dir).command(false)
        .args(["submodule", "status"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run git submodule status: {e}"))?;

    if !out.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &out,
            "git submodule status",
        ));
    }

    // `.gitmodules` から各サブモジュールの追従ブランチ設定を事前に読み込む
    let branch_map = load_gitmodules_branches(working_dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut entries = Vec::new();

    for (status, path, full_hash) in parse_submodule_status_lines(&stdout) {
        let short_hash = full_hash.chars().take(7).collect::<String>();
        let branch = branch_map.get(&path).cloned();
        // 初期化済みの場合のみ、サブモジュール内の git log からコミット詳細ツールチップを取得
        let commit_tooltip = if status != SubmoduleStatus::Uninitialized {
            load_submodule_commit_tooltip(&working_dir.join(&path), &full_hash)
        } else {
            None
        };

        entries.push(SubmoduleEntry {
            status,
            path,
            short_hash,
            branch,
            commit_tooltip,
        });
    }

    Ok(entries)
}

/// `git submodule status` の標準出力をパースし、`(状態, パス, フルハッシュ)` の一覧を返します。
fn parse_submodule_status_lines(stdout: &str) -> Vec<(SubmoduleStatus, String, String)> {
    let mut result = Vec::new();

    // 各行をパース（フォーマット例: ` 1234abcd... path/to/sub (v1.0)` / `-1234abcd... path/to/sub`）
    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut chars = line.chars();
        let Some(prefix) = chars.next() else {
            continue;
        };
        // 先頭1文字でサブモジュールの状態を判定
        let status = match prefix {
            '-' => SubmoduleStatus::Uninitialized,
            '+' => SubmoduleStatus::Modified,
            'U' => SubmoduleStatus::Conflict,
            _ => SubmoduleStatus::Synced,
        };
        let rest = chars.as_str().trim_start();
        let Some((full_hash, after_hash)) = rest.split_once(' ') else {
            continue;
        };
        // 末尾のブランチ/タグ表記 ` (...)` があれば取り除いてパスを抽出
        let path = if let Some(idx) = after_hash.rfind(" (") {
            if after_hash.ends_with(')') {
                after_hash[..idx].to_string()
            } else {
                after_hash.to_string()
            }
        } else {
            after_hash.to_string()
        };

        result.push((status, path, full_hash.to_string()));
    }

    result
}

/// `.gitmodules` から各サブモジュールパスに対応する追従ブランチ（`submodule.<name>.branch`）を取得します。
fn load_gitmodules_branches(working_dir: &Path) -> HashMap<String, String> {
    let gitmodules = working_dir.join(".gitmodules");
    if !gitmodules.is_file() {
        return HashMap::new();
    }
    // `git config --file .gitmodules --get-regexp` で path と branch を一括取得
    let Ok(out) = GitRepo::new(working_dir).command(false)
        .args([
            "config",
            "--file",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.(path|branch)$",
        ])
        .stdin(Stdio::null())
        .output()
    else {
        return HashMap::new();
    };
    if !out.status.success() {
        return HashMap::new();
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_gitmodules_branches(&stdout)
}

/// `git config --file .gitmodules --get-regexp` の標準出力をパースし、`path -> branch` のマップを返します。
fn parse_gitmodules_branches(stdout: &str) -> HashMap<String, String> {
    // サブモジュール名（`<name>`）をキーにして path と branch をそれぞれ収集
    let mut paths: HashMap<String, String> = HashMap::new();
    let mut branches: HashMap<String, String> = HashMap::new();
    for line in stdout.lines() {
        let Some((key, val)) = line.split_once(' ') else {
            continue;
        };
        if let Some(name) = key
            .strip_prefix("submodule.")
            .and_then(|s| s.strip_suffix(".path"))
        {
            paths.insert(name.to_string(), val.to_string());
        } else if let Some(name) = key
            .strip_prefix("submodule.")
            .and_then(|s| s.strip_suffix(".branch"))
        {
            branches.insert(name.to_string(), val.to_string());
        }
    }

    // path -> branch のマップに変換して返す
    let mut result = HashMap::new();
    for (name, path) in paths {
        if let Some(br) = branches.get(&name) {
            result.insert(path, br.clone());
        }
    }
    result
}

/// 初期化済みサブモジュールの指定コミットからホバー用ツールチップ文字列を生成します。
fn load_submodule_commit_tooltip(sub_dir: &Path, hash: &str) -> Option<String> {
    // ユニットセパレータ（`\x1f`）区切りで Author / Full Hash / Date / Subject を取得
    let out = GitRepo::new(sub_dir).command(false)
        .args([
            "log",
            "-1",
            "--date=format-local:%Y/%m/%d %H:%M:%S",
            "--format=%an%x1f%H%x1f%cd%x1f%s",
            hash,
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout);
    format_submodule_commit_tooltip(&line)
}

/// `git log -1 --format=%an%x1f%H%x1f%cd%x1f%s` の標準出力からツールチップ文字列を整形します。
fn format_submodule_commit_tooltip(stdout: &str) -> Option<String> {
    let mut parts = stdout.trim_end().split('\x1f');
    let author = crate::git::output::sanitize_display_text(parts.next()?).replace('\n', " ");
    let full_hash = parts.next()?;
    let date = parts.next()?;
    let subject =
        crate::git::output::sanitize_display_text(parts.next().unwrap_or("")).replace('\n', " ");
    // コミットメッセージが長すぎる場合は最大文字数で切り詰める
    let truncated_subject: String = if subject.chars().count() > TOOLTIP_MSG_MAX_CHARS {
        let s: String = subject.chars().take(TOOLTIP_MSG_MAX_CHARS).collect();
        format!("{s}...")
    } else {
        subject
    };
    Some(format!(
        "Author: {author}\nHash: {full_hash}\nDate: {date}\nMessage: {truncated_subject}"
    ))
}

/// Submodules 管理画面を起動します（Iced アプリケーションのエントリポイント）。
pub fn run_submodules_view(working_dir: PathBuf) {
    let win = iced::window::Settings {
        size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        icon: crate::load_app_icon(),
        ..Default::default()
    };

    // Iced アプリケーションの構築と実行
    let _ = iced::application(
        move || SubmodulesView::new(working_dir.clone()),
        SubmodulesView::update,
        SubmodulesView::view,
    )
    .title("CrustGit - Submodules")
    .subscription(SubmodulesView::subscription)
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
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &SubmodulesView| t.clone()
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `git submodule status` の全ステータス接頭辞（Synced / Uninitialized / Modified / Conflict）が正しくパースされることを検証する。
    #[test]
    fn parse_submodule_status_lines_all_statuses() {
        let stdout = concat!(
            " 1111111111111111111111111111111111111111 libs/synced (heads/main)\n",
            "-2222222222222222222222222222222222222222 libs/uninit\n",
            "+3333333333333333333333333333333333333333 libs/modified (v1.0.0-1-gabc1234)\n",
            "U4444444444444444444444444444444444444444 libs/conflict\n",
        );
        let parsed = parse_submodule_status_lines(stdout);
        assert_eq!(
            parsed,
            vec![
                (
                    SubmoduleStatus::Synced,
                    "libs/synced".to_string(),
                    "1111111111111111111111111111111111111111".to_string()
                ),
                (
                    SubmoduleStatus::Uninitialized,
                    "libs/uninit".to_string(),
                    "2222222222222222222222222222222222222222".to_string()
                ),
                (
                    SubmoduleStatus::Modified,
                    "libs/modified".to_string(),
                    "3333333333333333333333333333333333333333".to_string()
                ),
                (
                    SubmoduleStatus::Conflict,
                    "libs/conflict".to_string(),
                    "4444444444444444444444444444444444444444".to_string()
                ),
            ]
        );
    }

    /// パスに空白を含むサブモジュール行の解析と、空行・不正行のスキップを検証する。
    #[test]
    fn parse_submodule_status_lines_spaces_in_path_and_invalid_lines() {
        let stdout = "\n   \ninvalid_line_without_space\n 5555555555555555555555555555555555555555 libs/my sub (v1.0)\n+6666666666666666666666666666666666666666 libs/with space (heads/dev)\n";
        let parsed = parse_submodule_status_lines(stdout);
        assert_eq!(
            parsed,
            vec![
                (
                    SubmoduleStatus::Synced,
                    "libs/my sub".to_string(),
                    "5555555555555555555555555555555555555555".to_string()
                ),
                (
                    SubmoduleStatus::Modified,
                    "libs/with space".to_string(),
                    "6666666666666666666666666666666666666666".to_string()
                ),
            ]
        );
    }

    /// `.gitmodules` 出力からサブモジュールパスと追跡ブランチの対応マップを生成し、ブランチ未設定や不正行を除外することを検証する。
    #[test]
    fn parse_gitmodules_branches_maps_paths_and_handles_missing_branch() {
        let stdout = "\
submodule.alpha.path deps/alpha
submodule.alpha.branch main
submodule.beta-sub.v2.path deps/beta
submodule.beta-sub.v2.branch release/2.0
submodule.no-branch.path deps/no-branch
invalid-line-without-space
";
        let map = parse_gitmodules_branches(stdout);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get("deps/alpha").map(String::as_str), Some("main"));
        assert_eq!(
            map.get("deps/beta").map(String::as_str),
            Some("release/2.0")
        );
        assert!(!map.contains_key("deps/no-branch"));
    }

    /// サブモジュールコミットのツールチップ生成時に、タブのスペース展開や制御文字のサニタイズが行われることを検証する。
    #[test]
    fn format_submodule_commit_tooltip_basic_and_sanitize() {
        let stdout = "Alice\tDev\x1f0123456789abcdef\x1f2026/12/27 10:20:30\x1fInitial\x07\tcommit\n";
        let tip = format_submodule_commit_tooltip(stdout).expect("tooltip should be Some");
        assert_eq!(
            tip,
            "Author: Alice    Dev\nHash: 0123456789abcdef\nDate: 2026/12/27 10:20:30\nMessage: Initial    commit"
        );
    }

    /// 長すぎるコミットメッセージが `TOOLTIP_MSG_MAX_CHARS` で切り詰められ `...` が付与されることを検証する。
    #[test]
    fn format_submodule_commit_tooltip_truncates_long_message() {
        let long_msg = "a".repeat(TOOLTIP_MSG_MAX_CHARS + 10);
        let stdout = format!("Bob\x1fdeadbeef\x1f2026/12/27 10:20:30\x1f{long_msg}\n");
        let tip = format_submodule_commit_tooltip(&stdout).expect("tooltip should be Some");
        let expected_msg = format!("{}...", "a".repeat(TOOLTIP_MSG_MAX_CHARS));
        assert_eq!(
            tip,
            format!("Author: Bob\nHash: deadbeef\nDate: 2026/12/27 10:20:30\nMessage: {expected_msg}")
        );
    }
}

