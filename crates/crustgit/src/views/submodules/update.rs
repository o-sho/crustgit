//! Submodules 画面の状態更新（update）・イベント購読（subscription）ロジック。

use iced::keyboard::{self, Key, key::Named};
use iced::{Subscription, Task};

use crate::logger;

use super::data::load_submodules;
use super::{ContextMenuState, Message, SubmoduleStatus, SubmodulesView};

impl SubmodulesView {
    /// バックグラウンドでサブモジュール一覧の再読み込みを開始します。
    pub(super) fn trigger_refresh(&mut self) -> Task<Message> {
        self.loading = true;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let dir = self.working_dir.clone();
        // 別スレッドで `load_submodules` を実行し、完了後に `Message::Loaded` を発火
        Task::perform(async move { load_submodules(&dir) }, move |result| {
            Message::Loaded { request_id, result }
        })
    }

    /// 自身の実行ファイルをサブアプリ（`submodule-update` / `changes` / `logs` 等）として起動します。
    ///
    /// * `args` - サブプロセスに渡すコマンドライン引数。
    /// * `wait_refresh` - `true` の場合はプロセス終了を待機し、終了時に `Message::DispatchExited` を発火して一覧を再読み込みする。
    fn dispatch_subapp(&self, args: Vec<String>, wait_refresh: bool) -> Task<Message> {
        logger::log_line("DISPATCH", &format!("args={args:?}"));
        if wait_refresh {
            // サブアプリ終了を待機し、完了後に一覧をリフレッシュする
            Task::perform(
                async move {
                    let _ = crate::process::spawn_self_and_wait(&args, None);
                },
                |_| Message::DispatchExited,
            )
        } else {
            // 起動のみ行い、終了は待機しない（Changes / Logs 画面など）
            let _ = crate::process::spawn_self_detached(&args, None);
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
            Message::Loaded { request_id, result } => {
                if request_id != self.request_id {
                    return Task::none();
                }
                self.loading = false;
                match result {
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
                    let is_double = self.last_click.is_some_and(|(prev, t)| {
                        prev == idx && now.duration_since(t).as_millis() < 400
                    });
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
                    position: crate::views::load_last_cursor().unwrap_or(iced::Point::ORIGIN),
                    entry_index: idx,
                });
            }
            // リスト行のダブルクリック処理：初期化済みサブモジュールであれば Changes 画面を開く
            Message::RowDoubleClicked(idx) => {
                self.context_menu = None;
                if let Some(entry) = self.entries.get(idx)
                    && entry.status != SubmoduleStatus::Uninitialized
                {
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
                    vec!["logs".to_string(), sub_dir.to_string_lossy().into_owned()],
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
            // 修飾キー状態・ウィンドウサイズの更新
            Message::ModifiersChanged(mods) => {
                self.modifiers = mods;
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
                crate::views::store_last_cursor(position);
                None
            }
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            _ => None,
        });
        Subscription::batch([keys, events])
    }
}
