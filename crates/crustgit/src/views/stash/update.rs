//! Stash Manager の Elm `update` 実装およびイベント購読フィルタ。

use std::time::{Duration, Instant};

use iced::{Point, Task};

use crate::git::refs::RefTargetKind;
use crate::git::repo::GitRepo;
use crate::i18n::{Lang, TextKey, tr, tr_ref_conflict};
use crate::settings::{AppSettings, detect_external_tools};

use super::data::launch_stash_file_diff;
use super::{
    ApplyOutcome, StashBranchDialogState, StashContextMenu, StashContextTarget, StashDetailEntry,
    StashManagerApp, StashManagerAppMsg, StashManagerMsg, StashManagerOutcome, StashManagerState,
};

impl StashManagerState {
    /// メッセージを処理し、非同期タスクと結果（`StashManagerOutcome`）を返します。
    pub fn update(
        &mut self,
        msg: StashManagerMsg,
        lang: Lang,
    ) -> (Task<StashManagerMsg>, StashManagerOutcome) {
        match msg {
            StashManagerMsg::Refresh => {
                // 設定と外部ツール検出を再読み込みした上で Stash 一覧を更新
                self.tool_kind = AppSettings::load().tool_kind;
                self.detected_tools = detect_external_tools();
                (self.trigger_load_list(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ListLoaded(req_id, res) => {
                // 古いリクエストの結果は無視
                if req_id != self.list_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_list = false;
                match res {
                    Ok(list) => {
                        self.stashes = list;
                        if self.stashes.is_empty() {
                            // Stash が空になった場合は選択状態とファイル一覧もクリア
                            self.selected_stash_idx = None;
                            self.files.clear();
                            self.selected_file_idx = None;
                            (Task::none(), StashManagerOutcome::Open)
                        } else {
                            // 以前の選択位置を維持（範囲外なら末尾に丸める）、未選択なら先頭を選択
                            let idx = self
                                .selected_stash_idx
                                .map(|i| i.min(self.stashes.len() - 1))
                                .unwrap_or(0);
                            self.selected_stash_idx = Some(idx);
                            let sel = self.stashes[idx].selector.clone();
                            // 選択中 Stash の変更ファイル一覧を読み込む
                            (self.trigger_load_files(&sel), StashManagerOutcome::Open)
                        }
                    }
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::FilesLoaded(req_id, res) => {
                // 古いリクエストの結果は無視
                if req_id != self.files_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_files = false;
                match res {
                    Ok(files) => {
                        self.files = files;
                        // ファイルが1件以上あれば先頭を自動選択
                        self.selected_file_idx = if self.files.is_empty() { None } else { Some(0) };
                        (Task::none(), StashManagerOutcome::Open)
                    }
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::SelectStash(idx) => {
                self.context_menu = None;
                // 別の Stash が選択された場合のみ選択状態を更新し、変更ファイル一覧を再取得
                if idx < self.stashes.len() && self.selected_stash_idx != Some(idx) {
                    self.selected_stash_idx = Some(idx);
                    self.last_file_click = None;
                    let sel = self.stashes[idx].selector.clone();
                    (self.trigger_load_files(&sel), StashManagerOutcome::Open)
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::SelectFile(idx) => {
                self.context_menu = None;
                if idx < self.files.len() {
                    // 400ms 以内に同じファイル行が再クリックされた場合はダブルクリックと判定
                    let now = Instant::now();
                    let is_double = self.last_file_click.is_some_and(|(prev_idx, t)| {
                        prev_idx == idx && now.duration_since(t) <= Duration::from_millis(400)
                    });
                    self.selected_file_idx = Some(idx);
                    if is_double {
                        // ダブルクリック時は Diff ビューア（または外部 Diff ツール）を起動
                        self.last_file_click = None;
                        if let (Some(stash_entry), Some(file)) = (
                            self.selected_stash_idx.and_then(|i| self.stashes.get(i)),
                            self.files.get(idx),
                        ) && let Some(msg) = launch_stash_file_diff(
                            &self.working_dir,
                            &stash_entry.selector,
                            file,
                            self.tool_kind,
                            &self.detected_tools,
                            lang,
                        ) {
                            return (Task::none(), StashManagerOutcome::ShowError(msg));
                        }
                    } else {
                        // シングルクリック時は次回のダブルクリック判定用に時刻を記録
                        self.last_file_click = Some((idx, now));
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RightClickStash(idx) => {
                if idx < self.stashes.len() {
                    // 現在のカーソル位置に Stash 用コンテキストメニューを開く
                    self.context_menu = Some(StashContextMenu {
                        position: crate::views::load_last_cursor().unwrap_or(Point::ORIGIN),
                        target: StashContextTarget::Stash(idx),
                    });
                    // 未選択の Stash を右クリックした場合は選択状態も切り替えてファイルを読み込む
                    if self.selected_stash_idx != Some(idx) {
                        self.selected_stash_idx = Some(idx);
                        self.last_file_click = None;
                        let sel = self.stashes[idx].selector.clone();
                        return (self.trigger_load_files(&sel), StashManagerOutcome::Open);
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RightClickFile(idx) => {
                if idx < self.files.len() {
                    // 対象ファイルを選択状態にし、現在のカーソル位置に File 用コンテキストメニューを開く
                    self.selected_file_idx = Some(idx);
                    self.last_file_click = None;
                    self.context_menu = Some(StashContextMenu {
                        position: crate::views::load_last_cursor().unwrap_or(Point::ORIGIN),
                        target: StashContextTarget::File(idx),
                    });
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CloseContextMenu => {
                // コンテキストメニューを閉じる
                self.context_menu = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ClearStashSelection => {
                // 上ペイン余白クリック：Stash 選択と下ペインのファイル一覧をクリア
                self.context_menu = None;
                self.selected_stash_idx = None;
                self.files.clear();
                self.selected_file_idx = None;
                self.last_file_click = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ClearFileSelection => {
                // 下ペイン余白クリック：ファイル選択のみクリア
                self.context_menu = None;
                self.selected_file_idx = None;
                self.last_file_click = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ContextApply(idx) => {
                // メニューから Apply 選択：メニューを閉じて `git stash apply` を実行
                self.context_menu = None;
                if let Some(sel) = self.stashes.get(idx).map(|s| s.selector.clone()) {
                    (
                        self.trigger_apply_or_pop(&sel, false),
                        StashManagerOutcome::Open,
                    )
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::ContextPop(idx) => {
                // メニューから Pop 選択：メニューを閉じて `git stash pop` を実行
                self.context_menu = None;
                if let Some(sel) = self.stashes.get(idx).map(|s| s.selector.clone()) {
                    (
                        self.trigger_apply_or_pop(&sel, true),
                        StashManagerOutcome::Open,
                    )
                } else {
                    (Task::none(), StashManagerOutcome::Open)
                }
            }
            StashManagerMsg::ApplyOrPopFinished(req_id, _is_pop, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // 成功時はウィンドウを閉じ、コンフリクト時は通知バナー用メッセージを添えて閉じる
                match res {
                    Ok(ApplyOutcome::Success) => (
                        Task::none(),
                        StashManagerOutcome::Closed { info_notice: None },
                    ),
                    Ok(ApplyOutcome::Conflict) => (
                        Task::none(),
                        StashManagerOutcome::Closed {
                            info_notice: Some(tr(lang, TextKey::StashConflictBanner).to_string()),
                        },
                    ),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextCreateBranch(idx) => {
                // メニューから Create branch... 選択：ブランチ作成サブダイアログを開く
                self.context_menu = None;
                if let Some(entry) = self.stashes.get(idx) {
                    self.create_branch_dialog = Some(StashBranchDialogState {
                        selector: entry.selector.clone(),
                        tooltip: build_stash_tooltip(entry),
                        branch_name: String::new(),
                    });
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::BranchNameChanged(s) => {
                // ブランチ名入力時は ASCII ref 文字のみにフィルタリングして反映
                if let Some(dlg) = &mut self.create_branch_dialog {
                    dlg.branch_name = crate::views::filter_ascii_ref(&s);
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelCreateBranch => {
                self.create_branch_dialog = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::SubmitCreateBranch => {
                // ブランチ名が空でなければダイアログを閉じて `git stash branch` を実行
                if let Some(dlg) = &self.create_branch_dialog {
                    let branch = dlg.branch_name.trim().to_string();
                    if !branch.is_empty() {
                        if crate::git::validate::validate_git_ref_name(&branch).is_err() {
                            return (
                                Task::none(),
                                StashManagerOutcome::ShowError(
                                    tr(lang, TextKey::InvalidRefName).to_string(),
                                ),
                            );
                        }
                        if let Err(conflict) = GitRepo::new(&self.working_dir)
                            .check_ref_name_conflict(&branch, RefTargetKind::Branch, None)
                        {
                            return (
                                Task::none(),
                                StashManagerOutcome::ShowError(tr_ref_conflict(lang, &conflict)),
                            );
                        }
                        let selector = dlg.selector.clone();
                        self.create_branch_dialog = None;
                        let task = self.trigger_create_branch(&branch, &selector);
                        return (task, StashManagerOutcome::Open);
                    }
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CreateBranchFinished(req_id, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // ブランチ作成成功時は Stash Manager ウィンドウを閉じる
                match res {
                    Ok(()) => (
                        Task::none(),
                        StashManagerOutcome::Closed { info_notice: None },
                    ),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextDrop(idx) => {
                // メニューから Drop 選択：誤操作防止のため確認ダイアログを表示
                self.context_menu = None;
                if let Some(entry) = self.stashes.get(idx) {
                    self.drop_confirm = Some(entry.selector.clone());
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelDrop => {
                self.drop_confirm = None;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ConfirmDrop => {
                // Drop 確定：`git stash drop` を非同期実行
                if let Some(sel) = self.drop_confirm.take() {
                    let task = self.trigger_drop(&sel);
                    return (task, StashManagerOutcome::Open);
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::RequestClearAll => {
                // Clear All 押下：Stash が1件以上あれば確認ダイアログを表示
                if !self.stashes.is_empty() {
                    self.clear_confirm = true;
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::CancelClearAll => {
                self.clear_confirm = false;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::ConfirmClearAll => {
                // Clear All 確定：`git stash clear` を非同期実行
                self.clear_confirm = false;
                let task = self.trigger_clear_all();
                (task, StashManagerOutcome::Open)
            }
            StashManagerMsg::MutateListFinished(req_id, res) => {
                if req_id != self.action_request_id {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.loading_action = false;
                // `drop` / `clear` 完了後は Stash 一覧を再読み込みして画面を最新化
                match res {
                    Ok(()) => (self.trigger_load_list(), StashManagerOutcome::Open),
                    Err(e) => (Task::none(), StashManagerOutcome::ShowError(e)),
                }
            }
            StashManagerMsg::ContextDiff(idx) => {
                // ファイル用コンテキストメニューから Diff 選択：Diff ビューアまたは外部ツールを起動
                self.context_menu = None;
                if let (Some(stash_entry), Some(file)) = (
                    self.selected_stash_idx.and_then(|i| self.stashes.get(i)),
                    self.files.get(idx),
                ) && let Some(msg) = launch_stash_file_diff(
                    &self.working_dir,
                    &stash_entry.selector,
                    file,
                    self.tool_kind,
                    &self.detected_tools,
                    lang,
                ) {
                    return (Task::none(), StashManagerOutcome::ShowError(msg));
                }
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::StashListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.stash_viewport_height
                };
                if (self.stash_scroll_offset - new_offset).abs() < 0.5
                    && (self.stash_viewport_height - effective_height).abs() < 0.5
                {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.stash_scroll_offset = new_offset;
                self.stash_viewport_height = effective_height;
                (Task::none(), StashManagerOutcome::Open)
            }
            StashManagerMsg::FilesListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.files_viewport_height
                };
                if (self.files_scroll_offset - new_offset).abs() < 0.5
                    && (self.files_viewport_height - effective_height).abs() < 0.5
                {
                    return (Task::none(), StashManagerOutcome::Open);
                }
                self.files_scroll_offset = new_offset;
                self.files_viewport_height = effective_height;
                (Task::none(), StashManagerOutcome::Open)
            }
        }
    }
}

impl StashManagerApp {
    /// ウィンドウイベント（カーソル位置記録・ウィンドウリサイズ）を購読します。
    ///
    /// `CursorMoved` は最新座標を `views::store_last_cursor` へ保存するだけに留めて
    /// 不要な `update()` / `view()` 再構築を抑止します。
    pub(super) fn subscription(&self) -> iced::Subscription<StashManagerAppMsg> {
        iced::event::listen_with(listen_events)
    }

    /// アプリケーションレベルのメッセージ（ウィンドウ操作・ダイアログ・内部状態委譲）を処理します。
    pub(super) fn update(&mut self, msg: StashManagerAppMsg) -> Task<StashManagerAppMsg> {
        match msg {
            StashManagerAppMsg::Inner(inner) => {
                let (task, outcome) = self.state.update(inner, self.lang);
                match outcome {
                    StashManagerOutcome::Open => task.map(StashManagerAppMsg::Inner),
                    StashManagerOutcome::Closed { info_notice } => {
                        if let Some(notice) = info_notice {
                            self.notice_dialog = Some(notice);
                            Task::none()
                        } else {
                            iced::window::latest().and_then(iced::window::close)
                        }
                    }
                    StashManagerOutcome::ShowError(err) => {
                        self.error_dialog = Some(err);
                        Task::none()
                    }
                }
            }
            StashManagerAppMsg::WindowResized(size) => {
                self.state.set_window_size(size);
                Task::none()
            }
            StashManagerAppMsg::DismissError => {
                self.error_dialog = None;
                Task::none()
            }
            StashManagerAppMsg::CopyError(err) => iced::clipboard::write(err),
            StashManagerAppMsg::CopyNotice(notice) => iced::clipboard::write(notice),
            StashManagerAppMsg::DismissNotice => {
                self.notice_dialog = None;
                iced::window::latest().and_then(iced::window::close)
            }
            StashManagerAppMsg::EscapePressed => {
                if self.state.loading_action {
                    return Task::none();
                }
                if self.error_dialog.is_some() {
                    self.error_dialog = None;
                } else if self.notice_dialog.is_some() {
                    self.notice_dialog = None;
                    return iced::window::latest().and_then(iced::window::close);
                } else if self.state.create_branch_dialog.is_some() {
                    self.state.create_branch_dialog = None;
                } else if self.state.drop_confirm.is_some() {
                    self.state.drop_confirm = None;
                } else if self.state.clear_confirm {
                    self.state.clear_confirm = false;
                } else if self.state.context_menu.is_some() {
                    self.state.context_menu = None;
                }
                Task::none()
            }
            StashManagerAppMsg::Refresh => {
                let has_modal = self.error_dialog.is_some()
                    || self.notice_dialog.is_some()
                    || self.state.create_branch_dialog.is_some()
                    || self.state.drop_confirm.is_some()
                    || self.state.clear_confirm;
                if has_modal
                    || self.state.loading_list
                    || self.state.loading_files
                    || self.state.loading_action
                {
                    return Task::none();
                }
                let (task, _) = self.state.update(StashManagerMsg::Refresh, self.lang);
                task.map(StashManagerAppMsg::Inner)
            }
        }
    }
}

/// ツールチップ表示用に Stash の短縮ハッシュ・日時・1行目メッセージを整形します。
fn build_stash_tooltip(entry: &StashDetailEntry) -> Option<String> {
    let short_hash: String = entry.hash.chars().take(7).collect();
    let first_line = entry.message.lines().next().unwrap_or("").trim();
    let truncated = if first_line.chars().count() > 32 {
        let s: String = first_line.chars().take(32).collect();
        format!("{s}...")
    } else {
        first_line.to_string()
    };
    Some(format!(
        "Commit: {short_hash} ({})\nMessage: {truncated}",
        entry.date_formatted
    ))
}

/// `CursorMoved` を座標保存のみに留めて再描画を抑止するイベントフィルタ。
fn listen_events(
    event: iced::Event,
    status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<StashManagerAppMsg> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
            crate::views::store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) => Some(StashManagerAppMsg::EscapePressed),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::F5),
            ..
        }) if status == iced::event::Status::Ignored => Some(StashManagerAppMsg::Refresh),
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(StashManagerAppMsg::WindowResized(size))
        }
        _ => None,
    }
}
