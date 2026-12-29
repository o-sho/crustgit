//! Logs 画面の状態更新・非同期取得・Export / Diff 起動ロジック。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use iced::{Point, Task, keyboard, mouse};

use crate::i18n::{TextKey, tr, tr_copy_details_limit_exceeded};
use crate::settings::DiffMergeToolKind;
use crate::views::diff_view::{DiffRequest, launch_external_diff, spawn_builtin_diff};
use crate::views::{load_last_cursor, store_last_cursor};

use super::actions::{
    ActionResultStatus, ActionResultSummary, LogsActionOutcome, spawn_changes_window,
};
use super::data::{
    CommitEntry, RefBadge, fetch_branch_divergence_sets, fetch_commit_file_changes,
    fetch_commit_file_changes_batch, fetch_commit_logs, fetch_first_parent_hashes,
    fetch_logs_header_snapshot, fetch_merge_resolution_file_changes, fetch_merged_commit_entries,
    fetch_merged_subcommits, fetch_surrounding_commits, is_remote_ref, resolve_upstream_branch,
};
use super::view::{parse_ymd, today_ym};
use super::{
    COMMIT_ROW_HEIGHT, CommitSyncStatus, ContextMenuState, DEFAULT_LIMIT, DatePickerState,
    DatePickerTarget, DateRangeDialogState, DragTarget, ExportSummary, FileSortColumn,
    LogsLoadRestore, LogsViewApp, MAX_COPY_DETAILS_COMMITS, Message, ResultModalState,
    SavedLogFilters, SortDirection, SpecialViewMode,
};

impl LogsViewApp {
    /// 特殊表示モードへ切り替え、現在の検索・日付フィルタ・上限・選択・スクロール位置を一時退避します。
    pub(super) fn enter_special_view_mode(&mut self, mode: SpecialViewMode) {
        self.special_mode = mode;
        self.rebuild_target_options_cache();
        if self.saved_filters.is_none() {
            let (selected_hashes, last_clicked_hash) = self.capture_commit_selection();
            self.saved_filters = Some(SavedLogFilters {
                search_kind: self.search_kind,
                search_query: std::mem::take(&mut self.search_query),
                start_date: std::mem::take(&mut self.start_date),
                end_date: std::mem::take(&mut self.end_date),
                limit: self.limit,
                selected_hashes,
                last_clicked_hash,
                scroll_offset_y: self.commits_scroll_offset_y,
            });
        } else {
            self.search_query.clear();
            self.start_date.clear();
            self.end_date.clear();
        }
    }

    /// 特殊表示モード突入前に退避していた検索・日付フィルタと上限を復元し、退避情報を返します。
    fn restore_saved_filters(&mut self) -> Option<SavedLogFilters> {
        let saved = self.saved_filters.take()?;
        self.search_kind = saved.search_kind;
        self.search_query = saved.search_query.clone();
        self.start_date = saved.start_date.clone();
        self.end_date = saved.end_date.clone();
        self.limit = saved.limit;
        Some(saved)
    }

    /// 指定コミットの前後（周辺）コミット表示モードへ切り替え、非同期取得タスクを返します。
    fn show_surrounding_commits(&mut self, center_hash: String) -> Task<Message> {
        self.enter_special_view_mode(SpecialViewMode::Surrounding(center_hash.clone()));
        let scroll_reset_task = self.reset_commits_scroll();
        self.is_loading_logs = true;
        self.logs_req_id += 1;
        let req_id = self.logs_req_id;
        let wd = self.working_dir.clone();
        let target = self.target_ref.clone();
        let fetch_task = Task::perform(
            async move {
                let (entries, center_idx) = fetch_surrounding_commits(&wd, &target, &center_hash)
                    .unwrap_or_else(|_| (Vec::new(), None));
                let upstream = resolve_upstream_branch(&wd, &target);
                let is_remote = is_remote_ref(&wd, &target);
                let (unpushed, unpulled) =
                    fetch_branch_divergence_sets(&wd, &target, upstream.as_deref(), is_remote);
                let mut sync_map = HashMap::new();
                for h in unpushed {
                    sync_map.insert(h, CommitSyncStatus::Unpushed);
                }
                for h in unpulled {
                    sync_map.insert(h, CommitSyncStatus::Unpulled);
                }
                let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, None);
                (req_id, entries, sync_map, first_parent_hashes, center_idx)
            },
            |(req_id, entries, sync_map, first_parent_hashes, center_idx)| Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore: LogsLoadRestore::SelectIndex(center_idx),
            },
        );
        Task::batch([scroll_reset_task, fetch_task])
    }

    /// 通常モードへ戻し、ヘッダースナップショットとコミットログ全体を再取得します。
    pub(super) fn trigger_refresh_all(&mut self) -> Task<Message> {
        self.special_mode = SpecialViewMode::Normal;
        let _ = self.restore_saved_filters();
        self.rebuild_target_options_cache();
        self.ancestor_request_id += 1;
        self.action_ctrl.invalidate_cache();
        let wd = self.working_dir.clone();
        let header_task = Task::perform(
            async move { fetch_logs_header_snapshot(&wd) },
            Message::HeaderLoaded,
        );
        let logs_task = self.trigger_fetch_logs(true);
        Task::batch([header_task, logs_task])
    }

    /// 上段コミット一覧のスクロール位置を先頭へリセットします。
    fn reset_commits_scroll(&mut self) -> Task<Message> {
        self.commits_scroll_offset_y = 0.0;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
        )
    }

    /// 上段コミット一覧を指定した縦スクロールオフセット（範囲内クランプ済み）へ移動します。
    fn scroll_commits_to_offset(&mut self, offset_y: f32) -> Task<Message> {
        let vp_h = self
            .commits_viewport_height
            .max(self.top_pane_height)
            .max(100.0);
        let max_y = ((self.commits.len() as f32 * COMMIT_ROW_HEIGHT) - vp_h).max(0.0);
        let target_y = offset_y.clamp(0.0, max_y);
        self.commits_scroll_offset_y = target_y;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }

    /// 指定インデックスのコミットが可視範囲（中央付近）に入るようスクロールします。
    fn scroll_commits_to_index(&mut self, index: usize) -> Task<Message> {
        let vp_h = self
            .commits_viewport_height
            .max(self.top_pane_height)
            .max(100.0);
        let target_y =
            compute_commit_scroll_offset(index, self.commits.len(), COMMIT_ROW_HEIGHT, vp_h);
        self.commits_scroll_offset_y = target_y;
        iced::widget::operation::scroll_to(
            self.commits_scroll_id.clone(),
            iced::widget::operation::AbsoluteOffset {
                x: 0.0,
                y: target_y,
            },
        )
    }

    /// 下段変更ファイル一覧のスクロール位置を先頭へリセットします。
    fn reset_files_scroll(&mut self) -> Task<Message> {
        self.files_scroll_offset_y = 0.0;
        Task::batch([
            iced::widget::operation::scroll_to(
                self.files_scroll_id.clone(),
                iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
            ),
            self.files_table_cols.reset_scroll_x(),
        ])
    }

    /// 現在のフィルタ条件（Target・検索・日付・スコープ）でコミットログと同期状態を非同期取得します。
    fn trigger_fetch_logs(&mut self, reset_limit: bool) -> Task<Message> {
        self.trigger_fetch_logs_with_restore(
            reset_limit,
            reset_limit,
            LogsLoadRestore::SelectIndex(Some(0)),
        )
    }

    /// 復元方針を指定して、現在のフィルタ条件でコミットログと同期状態を非同期取得します。
    fn trigger_fetch_logs_with_restore(
        &mut self,
        reset_limit: bool,
        reset_scroll: bool,
        restore: LogsLoadRestore,
    ) -> Task<Message> {
        self.special_mode = SpecialViewMode::Normal;
        self.rebuild_target_options_cache();
        if reset_limit {
            self.limit = DEFAULT_LIMIT;
        }
        let scroll_reset_task = if reset_scroll {
            self.reset_commits_scroll()
        } else {
            Task::none()
        };
        self.is_loading_logs = true;
        // 世代 ID をインクリメントし、古い非同期レスポンスを無視できるようにする
        self.logs_req_id += 1;
        let req_id = self.logs_req_id;
        let wd = self.working_dir.clone();
        let target = self.target_ref.clone();
        // 「範囲外を表示」がオフかつ対象がサブパス指定の場合はパスフィルタを有効化
        let path_filter = if !self.show_out_of_scope && !self.rel_anchor.is_empty() {
            Some(self.rel_anchor.clone())
        } else {
            None
        };
        let search_kind = self.search_kind;
        let search_query = self.search_query.clone();
        let start_date = if self.start_date.is_empty() {
            None
        } else {
            Some(self.start_date.clone())
        };
        let end_date = if self.end_date.is_empty() {
            None
        } else {
            Some(self.end_date.clone())
        };
        let limit = self.limit;

        let show_out = self.show_out_of_scope;
        let fetch_task = Task::perform(
            async move {
                let entries = fetch_commit_logs(
                    &wd,
                    &target,
                    limit,
                    start_date.as_deref(),
                    end_date.as_deref(),
                    search_kind,
                    &search_query,
                    show_out,
                    path_filter.as_deref(),
                )
                .unwrap_or_default();
                // リモート追跡ブランチとの差分（未プッシュ / 未プル）を計算する
                let upstream = resolve_upstream_branch(&wd, &target);
                let is_remote = is_remote_ref(&wd, &target);
                let (unpushed, unpulled) =
                    fetch_branch_divergence_sets(&wd, &target, upstream.as_deref(), is_remote);
                let mut sync_map = HashMap::new();
                for h in unpushed {
                    sync_map.insert(h, CommitSyncStatus::Unpushed);
                }
                for h in unpulled {
                    sync_map.insert(h, CommitSyncStatus::Unpulled);
                }
                let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, Some(limit));
                (req_id, entries, sync_map, first_parent_hashes)
            },
            move |(req_id, entries, sync_map, first_parent_hashes)| Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore: restore.clone(),
            },
        );
        Task::batch([scroll_reset_task, fetch_task])
    }

    /// 選択中コミットの変更ファイル一覧（および単一マージ時はサブコミット一覧）を非同期取得します。
    fn trigger_fetch_selected_files(&mut self) -> Task<Message> {
        self.files_req_id += 1;
        let req_id = self.files_req_id;
        let selected = self.selected_commits_oldest_to_newest();
        if selected.is_empty() {
            self.is_loading_files = false;
            self.commit_files.clear();
            self.cached_filtered_files.clear();
            self.merged_sub_commits.clear();
            return Task::none();
        }
        let wd = self.working_dir.clone();
        let hashes: Vec<String> = selected.iter().map(|c| c.full_hash.clone()).collect();
        let is_single_merge = selected.len() == 1 && selected[0].is_merge();
        let manual_only = is_single_merge && self.merge_manual_only;
        let include_parent = self.multi_include_parent;
        let single_hash = selected[0].full_hash.clone();
        self.is_loading_files = true;

        Task::perform(
            async move {
                let files = if manual_only {
                    // マージコミットで「手動解決のみ」が有効な場合は remerge 差分を取得
                    fetch_merge_resolution_file_changes(&wd, &single_hash).unwrap_or_default()
                } else {
                    fetch_commit_file_changes(&wd, &hashes, include_parent).unwrap_or_default()
                };
                let merged_subs = if is_single_merge {
                    fetch_merged_subcommits(&wd, &single_hash).unwrap_or_default()
                } else {
                    Vec::new()
                };
                (req_id, files, merged_subs)
            },
            |(req_id, files, merged_subs)| Message::CommitFilesLoaded {
                req_id,
                files,
                merged_subs,
            },
        )
    }

    /// 選択中コミットに対する祖先・第1親本線判定キャッシュをバックグラウンドで非同期更新します。
    fn trigger_refresh_ancestor_cache(&mut self) -> Task<Message> {
        let key: Vec<String> = self
            .selected_commits_oldest_to_newest()
            .iter()
            .map(|c| c.full_hash.clone())
            .collect();
        if key.is_empty() {
            self.ancestor_request_id += 1;
            self.action_ctrl.invalidate_cache();
            return Task::none();
        }
        if self.action_ctrl.cached_ancestor_key() == key.as_slice() {
            return Task::none();
        }
        // 判定完了までは安全側（false）にリセットしておく
        self.action_ctrl.invalidate_cache();
        self.ancestor_request_id += 1;
        let request_id = self.ancestor_request_id;
        let wd = self.working_dir.clone();
        Task::perform(
            async move {
                let (all_ancestors, any_ancestor, single_on_first_parent) =
                    super::actions::compute_ancestor_cache(&wd, &key);
                (
                    request_id,
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                )
            },
            |(request_id, key, all_ancestors, any_ancestor, single_on_first_parent)| {
                Message::AncestorCacheLoaded {
                    request_id,
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                }
            },
        )
    }

    /// `commit_files` に現在の `file_filter` と `file_sort` を適用し、`cached_filtered_files` を再構築します。
    pub(super) fn rebuild_filtered_files_cache(&mut self) {
        let q = self.file_filter.trim().to_lowercase();
        self.cached_filtered_files = self
            .commit_files
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                if q.is_empty() {
                    return true;
                }
                f.path.to_lowercase().contains(&q)
                    || f.old_path
                        .as_deref()
                        .map(|o| o.to_lowercase().contains(&q))
                        .unwrap_or(false)
            })
            .map(|(idx, _)| idx)
            .collect();

        if let Some((col, dir)) = self.file_sort {
            let files = &self.commit_files;
            self.cached_filtered_files.sort_by(|&a_idx, &b_idx| {
                let (file_a, dir_a) = split_file_and_dir(&files[a_idx].path);
                let (file_b, dir_b) = split_file_and_dir(&files[b_idx].path);
                let ord = match col {
                    FileSortColumn::File => {
                        compare_ci(file_a, file_b).then_with(|| compare_ci(dir_a, dir_b))
                    }
                    FileSortColumn::Directory => {
                        compare_ci(dir_a, dir_b).then_with(|| compare_ci(file_a, file_b))
                    }
                };
                let ord = match dir {
                    SortDirection::Asc => ord,
                    SortDirection::Desc => ord.reverse(),
                };
                ord.then_with(|| a_idx.cmp(&b_idx))
            });
        }
    }

    /// すべての UI イベント・非同期完了イベントを処理して状態を更新します。
    pub(super) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // --- ヘッダー・ログ一覧の読み込み・フィルタ操作 ---
            Message::Refresh => {
                if self.is_busy() || self.has_open_modal() {
                    return Task::none();
                }
                return self.trigger_refresh_all();
            }
            Message::HeaderLoaded(snap) => {
                // 初回起動時（target_ref == "HEAD"）は非 Detached 時のみ現在のブランチ名へ自動解決する
                if self.target_ref == "HEAD" && !snap.is_detached && !snap.current_branch.is_empty()
                {
                    self.target_ref = snap.current_branch.clone();
                }
                self.header = snap;
                self.rebuild_target_options_cache();
            }
            Message::LogsLoaded {
                req_id,
                entries,
                sync_map,
                first_parent_hashes,
                restore,
            } => {
                // 古いリクエストの結果は無視する
                if req_id != self.logs_req_id {
                    return Task::none();
                }
                self.is_loading_logs = false;
                self.commits = entries;
                self.sync_map = sync_map;
                self.first_parent_hashes = first_parent_hashes;
                self.commit_selection.clear();
                self.file_selection.clear();
                self.commit_files.clear();
                self.cached_filtered_files.clear();
                self.files_scroll_offset_y = 0.0;
                self.files_table_cols.scroll_offset_x = 0.0;
                self.merged_sub_commits.clear();
                self.action_ctrl.invalidate_cache();
                // 取得結果が空でなければ復元方針に従って選択・スクロールし、詳細・ファイルを取得
                if !self.commits.is_empty() {
                    let mut scroll_task: Option<Task<Message>> = None;
                    match restore {
                        LogsLoadRestore::SelectIndex(auto_select_index) => {
                            let target_idx = auto_select_index
                                .filter(|&i| i < self.commits.len())
                                .unwrap_or(0);
                            self.commit_selection.selected.insert(target_idx);
                            self.commit_selection.last_clicked = Some(target_idx);
                            if target_idx > 0 {
                                scroll_task = Some(self.scroll_commits_to_index(target_idx));
                            }
                        }
                        LogsLoadRestore::RestoreSelection {
                            selected_hashes,
                            last_clicked_hash,
                            scroll_offset_y,
                        } => {
                            let wanted: std::collections::HashSet<&str> =
                                selected_hashes.iter().map(String::as_str).collect();
                            let mut restored_first: Option<usize> = None;
                            let mut restored_last_clicked: Option<usize> = None;
                            for (idx, entry) in self.commits.iter().enumerate() {
                                if wanted.contains(entry.full_hash.as_str()) {
                                    self.commit_selection.selected.insert(idx);
                                    if restored_first.is_none() {
                                        restored_first = Some(idx);
                                    }
                                }
                                if last_clicked_hash.as_deref() == Some(entry.full_hash.as_str()) {
                                    restored_last_clicked = Some(idx);
                                }
                            }
                            if self.commit_selection.selected.is_empty() {
                                // 復元対象が見つからない場合は先頭へフォールバック
                                self.commit_selection.selected.insert(0);
                                self.commit_selection.last_clicked = Some(0);
                                scroll_task = Some(self.reset_commits_scroll());
                            } else {
                                self.commit_selection.last_clicked =
                                    restored_last_clicked.or(restored_first);
                                scroll_task = Some(self.scroll_commits_to_offset(scroll_offset_y));
                            }
                        }
                    }
                    let mut tasks = vec![
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ];
                    if let Some(t) = scroll_task {
                        tasks.push(t);
                    }
                    return Task::batch(tasks);
                } else {
                    self.files_req_id += 1;
                    self.is_loading_files = false;
                    self.ancestor_request_id += 1;
                }
            }
            Message::TargetChanged(t) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.target_ref = t;
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::ShowOutOfScopeToggled(v) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.show_out_of_scope = v;
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::SearchKindChanged(k) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_kind = k;
                if !self.search_query.trim().is_empty() {
                    self.saved_filters = None;
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::SearchQueryChanged(q) => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_query = q;
            }
            Message::SearchSubmitted => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::ClearSearch => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.search_query.clear();
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::OpenDateDialog => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.date_dialog = Some(DateRangeDialogState {
                    start_date: self.start_date.clone(),
                    end_date: self.end_date.clone(),
                    picker: None,
                });
            }
            Message::DateDialogStartChanged(s) => {
                if let Some(d) = &mut self.date_dialog {
                    d.start_date = s;
                }
            }
            Message::DateDialogEndChanged(s) => {
                if let Some(d) = &mut self.date_dialog {
                    d.end_date = s;
                }
            }
            Message::DateDialogStartClear => {
                if let Some(d) = &mut self.date_dialog {
                    d.start_date.clear();
                }
            }
            Message::DateDialogEndClear => {
                if let Some(d) = &mut self.date_dialog {
                    d.end_date.clear();
                }
            }
            Message::DatePickerOpen(target) => {
                if let Some(d) = &mut self.date_dialog {
                    let raw = match target {
                        DatePickerTarget::Start => d.start_date.trim(),
                        DatePickerTarget::End => d.end_date.trim(),
                    };
                    let parsed = parse_ymd(raw);
                    let (year, month) = if let Some((y, m, _)) = parsed {
                        (y, m)
                    } else {
                        today_ym()
                    };
                    d.picker = Some(DatePickerState {
                        target,
                        year,
                        month,
                        selected: parsed,
                    });
                }
            }
            Message::DatePickerPrevMonth => {
                if let Some(d) = &mut self.date_dialog
                    && let Some(p) = &mut d.picker
                {
                    if p.month == 1 {
                        p.month = 12;
                        p.year -= 1;
                    } else {
                        p.month -= 1;
                    }
                }
            }
            Message::DatePickerNextMonth => {
                if let Some(d) = &mut self.date_dialog
                    && let Some(p) = &mut d.picker
                {
                    if p.month == 12 {
                        p.month = 1;
                        p.year += 1;
                    } else {
                        p.month += 1;
                    }
                }
            }
            Message::DatePickerSelectDay(y, m, day) => {
                if let Some(d) = &mut self.date_dialog {
                    let formatted = format!("{:04}/{:02}/{:02}", y, m, day);
                    if let Some(p) = d.picker.take() {
                        match p.target {
                            DatePickerTarget::Start => d.start_date = formatted,
                            DatePickerTarget::End => d.end_date = formatted,
                        }
                    }
                }
            }
            Message::DatePickerClose => {
                if let Some(d) = &mut self.date_dialog {
                    d.picker = None;
                }
            }
            Message::DateDialogApply => {
                if self.special_mode != SpecialViewMode::Normal {
                    self.date_dialog = None;
                    return Task::none();
                }
                if let Some(d) = self.date_dialog.take() {
                    self.start_date = d.start_date.trim().to_string();
                    self.end_date = d.end_date.trim().to_string();
                    self.saved_filters = None;
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::DateDialogClose => {
                self.date_dialog = None;
            }
            Message::ClearDateFilter => {
                if self.special_mode != SpecialViewMode::Normal {
                    return Task::none();
                }
                self.start_date.clear();
                self.end_date.clear();
                self.saved_filters = None;
                return self.trigger_fetch_logs(true);
            }
            Message::LoadMoreCommits => {
                let (selected_hashes, last_clicked_hash) = self.capture_commit_selection();
                let scroll_offset_y = self.commits_scroll_offset_y;
                self.limit += DEFAULT_LIMIT;
                return self.trigger_fetch_logs_with_restore(
                    false,
                    false,
                    LogsLoadRestore::RestoreSelection {
                        selected_hashes,
                        last_clicked_hash,
                        scroll_offset_y,
                    },
                );
            }
            Message::CommitClicked(idx) => {
                self.context_menu = None;
                self.commit_selection.handle_left_click(
                    idx,
                    self.modifiers.control() || self.modifiers.command(),
                    self.modifiers.shift(),
                );
                self.merge_manual_only = false;
                self.file_selection.clear();
                return Task::batch([
                    self.trigger_fetch_selected_files(),
                    self.trigger_refresh_ancestor_cache(),
                ]);
            }
            Message::CommitRightClicked(idx) => {
                self.commit_selection.handle_right_click(idx);
                self.context_menu = Some(ContextMenuState::Commit {
                    pos: load_last_cursor().unwrap_or(Point::ORIGIN),
                });
                return Task::batch([
                    self.trigger_fetch_selected_files(),
                    self.trigger_refresh_ancestor_cache(),
                ]);
            }
            Message::FileClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.context_menu = None;
                let now = Instant::now();
                let is_double = self
                    .last_file_click
                    .map(|(prev_idx, prev_t)| {
                        prev_idx == idx && now.duration_since(prev_t).as_millis() < 400
                    })
                    .unwrap_or(false);
                if is_double {
                    self.last_file_click = None;
                    self.open_diff_for_file(idx);
                } else {
                    self.last_file_click = Some((idx, now));
                    let ctrl = self.modifiers.control() || self.modifiers.command();
                    let shift = self.modifiers.shift();
                    if shift
                        && let Some(anchor_idx) = self.file_selection.last_clicked
                        && let (Some(pos_a), Some(pos_b)) = (
                            self.cached_filtered_files
                                .iter()
                                .position(|&i| i == anchor_idx),
                            self.cached_filtered_files.iter().position(|&i| i == idx),
                        )
                    {
                        if !ctrl {
                            self.file_selection.selected.clear();
                        }
                        let (start, end) = if pos_a <= pos_b {
                            (pos_a, pos_b)
                        } else {
                            (pos_b, pos_a)
                        };
                        for &orig_idx in &self.cached_filtered_files[start..=end] {
                            self.file_selection.selected.insert(orig_idx);
                        }
                    } else {
                        self.file_selection.handle_left_click(idx, ctrl, shift);
                    }
                }
            }
            Message::FilesSortClicked(col) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.file_sort = match self.file_sort {
                    Some((cur_col, SortDirection::Asc)) if cur_col == col => {
                        Some((col, SortDirection::Desc))
                    }
                    Some((cur_col, SortDirection::Desc)) if cur_col == col => None,
                    _ => Some((col, SortDirection::Asc)),
                };
                self.rebuild_filtered_files_cache();
                return self.reset_files_scroll();
            }
            Message::FileDoubleClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.context_menu = None;
                self.open_diff_for_file(idx);
            }
            Message::MergeManualOnlyToggled(v) => {
                self.merge_manual_only = v;
                return self.trigger_fetch_selected_files();
            }
            Message::MultiIncludeParentToggled(v) => {
                self.multi_include_parent = v;
                return self.trigger_fetch_selected_files();
            }
            Message::CommitFilesLoaded {
                req_id,
                files,
                merged_subs,
            } => {
                if req_id != self.files_req_id {
                    return Task::none();
                }
                self.is_loading_files = false;
                self.commit_files = files;
                self.rebuild_filtered_files_cache();
                self.merged_sub_commits = merged_subs;
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::AncestorCacheLoaded {
                request_id,
                key,
                all_ancestors,
                any_ancestor,
                single_on_first_parent,
            } => {
                if request_id != self.ancestor_request_id {
                    return Task::none();
                }
                let current_key: Vec<String> = self
                    .selected_commits_oldest_to_newest()
                    .iter()
                    .map(|c| c.full_hash.clone())
                    .collect();
                if current_key != key {
                    return Task::none();
                }
                self.action_ctrl.apply_ancestor_cache(
                    key,
                    all_ancestors,
                    any_ancestor,
                    single_on_first_parent,
                );
            }
            Message::CloseContextMenu => {
                self.context_menu = None;
            }
            Message::ShowSurrounding(center_hash) => {
                self.context_menu = None;
                return self.show_surrounding_commits(center_hash);
            }
            Message::MoveToParentCommit(parent_hash) => {
                self.context_menu = None;
                if let Some(idx) = self.commits.iter().position(|c| c.full_hash == parent_hash) {
                    self.commit_selection.clear();
                    self.commit_selection.selected.insert(idx);
                    self.commit_selection.last_clicked = Some(idx);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.scroll_commits_to_index(idx),
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
                return self.show_surrounding_commits(parent_hash);
            }
            Message::ShowMergedCommits(merge_hash) => {
                self.context_menu = None;
                self.enter_special_view_mode(SpecialViewMode::MergedCommits(merge_hash.clone()));
                let scroll_reset_task = self.reset_commits_scroll();
                self.is_loading_logs = true;
                self.logs_req_id += 1;
                let req_id = self.logs_req_id;
                let wd = self.working_dir.clone();
                let target = self.target_ref.clone();
                let fetch_task = Task::perform(
                    async move {
                        let entries =
                            fetch_merged_commit_entries(&wd, &merge_hash).unwrap_or_default();
                        let upstream = resolve_upstream_branch(&wd, &target);
                        let is_remote = is_remote_ref(&wd, &target);
                        let (unpushed, unpulled) = fetch_branch_divergence_sets(
                            &wd,
                            &target,
                            upstream.as_deref(),
                            is_remote,
                        );
                        let mut sync_map = HashMap::new();
                        for h in unpushed {
                            sync_map.insert(h, CommitSyncStatus::Unpushed);
                        }
                        for h in unpulled {
                            sync_map.insert(h, CommitSyncStatus::Unpulled);
                        }
                        let first_parent_hashes = fetch_first_parent_hashes(&wd, &target, None);
                        (req_id, entries, sync_map, first_parent_hashes)
                    },
                    |(req_id, entries, sync_map, first_parent_hashes)| Message::LogsLoaded {
                        req_id,
                        entries,
                        sync_map,
                        first_parent_hashes,
                        restore: LogsLoadRestore::SelectIndex(Some(0)),
                    },
                );
                return Task::batch([scroll_reset_task, fetch_task]);
            }
            Message::BackToNormalLogs => {
                self.special_mode = SpecialViewMode::Normal;
                if let Some(saved) = self.restore_saved_filters() {
                    return self.trigger_fetch_logs_with_restore(
                        false,
                        false,
                        LogsLoadRestore::RestoreSelection {
                            selected_hashes: saved.selected_hashes,
                            last_clicked_hash: saved.last_clicked_hash,
                            scroll_offset_y: saved.scroll_offset_y,
                        },
                    );
                } else {
                    return self.trigger_fetch_logs(true);
                }
            }
            Message::CopyHash(h) => {
                self.context_menu = None;
                return iced::clipboard::write(h);
            }
            Message::CopyDetailsSelected => {
                self.context_menu = None;
                if self.is_busy() {
                    return Task::none();
                }
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                if selected.is_empty() {
                    return Task::none();
                }
                if selected.len() > MAX_COPY_DETAILS_COMMITS {
                    self.notice_dialog = Some(tr_copy_details_limit_exceeded(
                        self.lang,
                        selected.len(),
                        MAX_COPY_DETAILS_COMMITS,
                    ));
                    return Task::none();
                }
                self.is_copying_details = true;
                let wd = self.working_dir.clone();
                let hashes: Vec<String> = selected.iter().map(|c| c.full_hash.clone()).collect();
                return Task::perform(
                    async move {
                        let batch_changes =
                            fetch_commit_file_changes_batch(&wd, &hashes).unwrap_or_default();
                        let details: Vec<String> = selected
                            .into_iter()
                            .map(|c| {
                                let message = if c.body.is_empty() {
                                    c.subject
                                } else {
                                    format!("{}\n\n{}", c.subject, c.body)
                                };
                                let files_section = match batch_changes.get(&c.full_hash) {
                                    Some(files) if !files.is_empty() => files
                                        .iter()
                                        .map(|f| {
                                            if let (Some(add), Some(del)) = (f.added, f.deleted) {
                                                format!(
                                                    "{} {} (+{}/-{})",
                                                    f.status, f.path, add, del
                                                )
                                            } else if f.is_binary {
                                                format!("{} {} (binary)", f.status, f.path)
                                            } else {
                                                format!("{} {}", f.status, f.path)
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n"),
                                    _ => String::new(),
                                };
                                if files_section.is_empty() {
                                    format!(
                                        "Commit: {}\nAuthor: {} <{}>\nDate: {}\nMessage:\n{}",
                                        c.full_hash, c.author_name, c.author_email, c.date, message
                                    )
                                } else {
                                    format!(
                                        "Commit: {}\nAuthor: {} <{}>\nDate: {}\nMessage:\n{}\nFiles:\n{}",
                                        c.full_hash,
                                        c.author_name,
                                        c.author_email,
                                        c.date,
                                        message,
                                        files_section
                                    )
                                }
                            })
                            .collect();
                        details.join("\n\n---\n\n")
                    },
                    Message::CopyDetails,
                );
            }
            Message::CopyDetails(details) => {
                self.context_menu = None;
                return iced::clipboard::write(details)
                    .chain(Task::done(Message::CopyDetailsFinished));
            }
            Message::CopyDetailsFinished => {
                self.is_copying_details = false;
            }
            Message::SelectAllCommits => {
                if !self.is_busy()
                    && !self.commits.is_empty()
                    && self.date_dialog.is_none()
                    && self.notice_dialog.is_none()
                    && !self.action_ctrl.has_open_modal()
                {
                    self.commit_selection.selected = (0..self.commits.len()).collect();
                    self.commit_selection.last_clicked = Some(0);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
            }
            Message::MoveCommitSelection(delta) => {
                if !self.is_busy()
                    && !self.commits.is_empty()
                    && self.date_dialog.is_none()
                    && self.notice_dialog.is_none()
                    && !self.action_ctrl.has_open_modal()
                    && self.context_menu.is_none()
                {
                    let len = self.commits.len();
                    let cur = self.commit_selection.last_clicked.unwrap_or(0) as isize;
                    let next = (cur + delta as isize).clamp(0, (len - 1) as isize) as usize;
                    self.commit_selection.handle_left_click(next, false, false);
                    self.merge_manual_only = false;
                    self.file_selection.clear();
                    return Task::batch([
                        self.trigger_fetch_selected_files(),
                        self.trigger_refresh_ancestor_cache(),
                    ]);
                }
            }
            Message::OpenActionRevert => {
                self.context_menu = None;
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                let refs: Vec<&CommitEntry> = selected.iter().collect();
                if !refs.is_empty() {
                    self.action_ctrl
                        .open_revert(&refs, &self.header.current_branch, self.lang);
                }
            }
            Message::OpenActionReset => {
                self.context_menu = None;
                if let Some(entry) = self
                    .selected_commits_oldest_to_newest()
                    .first()
                    .copied()
                    .cloned()
                {
                    return self
                        .action_ctrl
                        .open_reset(
                            &self.working_dir,
                            &entry,
                            &self.header.current_branch,
                            self.lang,
                        )
                        .map(Message::ActionMsg);
                }
            }
            Message::OpenActionCherryPick => {
                self.context_menu = None;
                let selected: Vec<CommitEntry> = self
                    .selected_commits_oldest_to_newest()
                    .into_iter()
                    .cloned()
                    .collect();
                let refs: Vec<&CommitEntry> = selected.iter().collect();
                if !refs.is_empty() {
                    self.action_ctrl.open_cherry_pick(
                        &refs,
                        &self.header.current_branch,
                        self.lang,
                    );
                }
            }
            Message::OpenActionCreateBranch => {
                self.context_menu = None;
                if let Some(entry) = self
                    .selected_commits_oldest_to_newest()
                    .first()
                    .copied()
                    .cloned()
                {
                    self.action_ctrl.open_create_branch(&entry);
                }
            }
            Message::OpenActionEditMessage => {
                self.context_menu = None;
                if let Some(entry) = self
                    .selected_commits_oldest_to_newest()
                    .first()
                    .copied()
                    .cloned()
                {
                    return self
                        .action_ctrl
                        .open_edit_message(&self.working_dir, &entry, self.lang)
                        .map(Message::ActionMsg);
                }
            }
            Message::FileRightClicked(idx) => {
                if self.is_loading_files {
                    return Task::none();
                }
                self.file_selection.handle_right_click(idx);
                self.context_menu = Some(ContextMenuState::File {
                    pos: load_last_cursor().unwrap_or(Point::ORIGIN),
                });
            }
            Message::FileFilterChanged(s) => {
                self.file_filter = s;
                self.rebuild_filtered_files_cache();
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::ClearFileFilter => {
                self.file_filter.clear();
                self.rebuild_filtered_files_cache();
                self.file_selection.clear();
                return self.reset_files_scroll();
            }
            Message::OpenActionCreateTag => {
                self.context_menu = None;
                if let Some(entry) = self
                    .selected_commits_oldest_to_newest()
                    .first()
                    .copied()
                    .cloned()
                {
                    self.action_ctrl
                        .open_create_tag(&self.working_dir, &entry, self.lang);
                }
            }
            Message::OpenActionDeleteTag => {
                self.context_menu = None;
                let selected = self.selected_commits_oldest_to_newest();
                if let Some(entry) = selected.first() {
                    let tags: Vec<String> = entry
                        .refs
                        .iter()
                        .filter_map(|r| match r {
                            RefBadge::Tag(t) => Some(t.clone()),
                            _ => None,
                        })
                        .collect();
                    self.action_ctrl.open_delete_tag(tags, self.lang);
                }
            }
            Message::OpenActionRestoreFiles => {
                self.context_menu = None;
                let selected_commits = self.selected_commits_oldest_to_newest();
                let is_multi_commit = selected_commits.len() > 1;
                if let Some(newest) = selected_commits.last().copied().cloned() {
                    let paths: Vec<String> = self
                        .file_selection
                        .selected
                        .iter()
                        .filter_map(|&idx| self.commit_files.get(idx))
                        .filter(|f| !f.is_deleted() && !f.is_submodule)
                        .map(|f| f.path.clone())
                        .collect();
                    if !paths.is_empty() {
                        self.action_ctrl.open_restore_files(
                            &newest,
                            paths,
                            is_multi_commit,
                            self.lang,
                        );
                    }
                }
            }
            Message::ExportSelectedFiles => {
                if self.is_busy() {
                    return Task::none();
                }
                self.context_menu = None;
                if let Some(newest) = self
                    .selected_commits_oldest_to_newest()
                    .last()
                    .copied()
                    .cloned()
                {
                    let mut indices: Vec<usize> =
                        self.file_selection.selected.iter().copied().collect();
                    indices.sort_unstable();
                    let paths: Vec<String> = indices
                        .into_iter()
                        .filter_map(|idx| self.commit_files.get(idx))
                        .filter(|f| !f.is_deleted() && !f.is_submodule)
                        .map(|f| f.path.clone())
                        .collect();
                    if !paths.is_empty() {
                        let initial_dir = crate::git::command::strip_unc_prefix(&self.working_dir);
                        let title = tr(self.lang, TextKey::ExportSelectFolderTitle).to_string();
                        let full_hash = newest.full_hash.clone();
                        return Task::perform(
                            async move { pick_export_folder(&initial_dir, &title) },
                            move |dest_dir| Message::ExportFolderPicked {
                                full_hash: full_hash.clone(),
                                paths: paths.clone(),
                                dest_dir,
                            },
                        );
                    }
                }
            }
            Message::ExportFolderPicked {
                full_hash,
                paths,
                dest_dir,
            } => {
                let Some(dest_dir) = dest_dir else {
                    return Task::none();
                };
                self.is_exporting = true;
                let wd = self.working_dir.clone();
                return Task::perform(
                    async move { export_commit_files_sync(&wd, &full_hash, &dest_dir, &paths) },
                    Message::ExportFinished,
                );
            }
            Message::ExportFinished(result) => {
                self.is_exporting = false;
                match result {
                    Ok(summary) => {
                        let dest_str = summary.dest_dir.display().to_string();
                        if summary.failed_count > 0 {
                            let detail = summary.first_error.as_deref().unwrap_or("Unknown error");
                            let log_msg = format!(
                                "Exported {} file(s) to {dest_str}.\nFailed: {} file(s).\nFirst error: {detail}",
                                summary.exported_count, summary.failed_count,
                            );
                            crate::logger::log_line("ERROR", &log_msg);
                            self.result_modal = Some(ResultModalState::new(ActionResultSummary {
                                status: ActionResultStatus::Partial,
                                title: tr(self.lang, TextKey::ExportResultTitle).to_string(),
                                summary_line: crate::i18n::tr_export_partial_failure(
                                    self.lang,
                                    summary.exported_count,
                                    &dest_str,
                                    summary.failed_count,
                                    detail,
                                ),
                                steps: Vec::new(),
                                detail_output: Some(log_msg),
                                offer_open_changes: false,
                            }));
                        } else {
                            self.result_modal = Some(ResultModalState::new(ActionResultSummary {
                                status: ActionResultStatus::Success,
                                title: tr(self.lang, TextKey::ExportResultTitle).to_string(),
                                summary_line: crate::i18n::tr_export_completed(
                                    self.lang,
                                    summary.exported_count,
                                    &dest_str,
                                ),
                                steps: Vec::new(),
                                detail_output: None,
                                offer_open_changes: false,
                            }));
                        }
                    }
                    Err(err) => {
                        crate::logger::log_line("ERROR", &err);
                        self.result_modal =
                            Some(ResultModalState::new(ActionResultSummary::error(
                                tr(self.lang, TextKey::ExportResultTitle),
                                err,
                                None,
                            )));
                    }
                }
            }
            Message::OpenContainingFolder => {
                self.context_menu = None;
                if let Some(&idx) = self.file_selection.selected.iter().next()
                    && let Some(f) = self.commit_files.get(idx)
                {
                    let full_path = self.working_dir.join(&f.path);
                    if full_path.exists() {
                        if let Err(e) =
                            crate::process::open_in_explorer(&full_path, full_path.is_file())
                        {
                            crate::logger::log_line(
                                "ERROR",
                                &format!(
                                    "Failed to open explorer for {}: {e}",
                                    full_path.display()
                                ),
                            );
                        }
                    } else {
                        self.notice_dialog =
                            Some(crate::i18n::tr_path_not_found(self.lang, &f.path));
                    }
                }
            }
            Message::OpenFileHistory(rel_path) => {
                self.context_menu = None;
                let full_path = self.working_dir.join(&rel_path);
                let args: [std::ffi::OsString; 3] = [
                    "logs".into(),
                    self.working_dir.as_os_str().to_os_string(),
                    full_path.as_os_str().to_os_string(),
                ];
                if let Err(e) = crate::process::spawn_self_detached(&args, None) {
                    self.notice_dialog = Some(e);
                }
            }
            Message::BlameSelectedFile(rel_path) => {
                self.context_menu = None;
                if let Some(newest) = self.selected_commits_oldest_to_newest().last().copied() {
                    let wd = self.working_dir.clone();
                    let full_hash = newest.full_hash.clone();
                    return Task::perform(
                        async move {
                            crate::git::repo::GitRepo::new(&wd)
                                .launch_blame(&rel_path, Some(&full_hash))
                        },
                        Message::BlameFinished,
                    );
                }
            }
            Message::BlameFinished(result) => {
                if let Err(err) = result {
                    crate::logger::log_line("ERROR", &err);
                    self.notice_dialog = Some(err);
                }
            }
            Message::ActionMsg(m) => {
                let (task, outcome) = self.action_ctrl.update(m, &self.working_dir, self.lang);
                let mut tasks = vec![task.map(Message::ActionMsg)];
                if let Some(out) = outcome {
                    match out {
                        LogsActionOutcome::SwitchBranchAndRefresh { branch, result } => {
                            self.target_ref = branch;
                            self.result_modal = Some(ResultModalState::new(result));
                            tasks.push(self.trigger_refresh_all());
                        }
                        LogsActionOutcome::RefreshWithResult(summary) => {
                            self.result_modal = Some(ResultModalState::new(summary));
                            tasks.push(self.trigger_refresh_all());
                        }
                        LogsActionOutcome::ShowResult(summary) => {
                            self.result_modal = Some(ResultModalState::new(summary));
                        }
                    }
                }
                return Task::batch(tasks);
            }
            Message::ToggleResultDetails => {
                if let Some(modal) = &mut self.result_modal {
                    modal.details_expanded = !modal.details_expanded;
                }
            }
            Message::CopyResultSummary => {
                if let Some(modal) = &mut self.result_modal {
                    modal.copied = true;
                    return iced::clipboard::write(modal.summary.to_clipboard_text(self.lang));
                }
            }
            Message::OpenChangesFromResult => {
                if let Err(err) = spawn_changes_window(&self.working_dir) {
                    self.notice_dialog = Some(err);
                }
            }
            Message::CloseResultModal => {
                self.result_modal = None;
            }
            // --- 通知ダイアログ・修飾キー・スプリッタードラッグ・リサイズ ---
            Message::CopyNotice => {
                if let Some(msg) = &self.notice_dialog {
                    return iced::clipboard::write(msg.clone());
                }
            }
            Message::CloseNotice => {
                self.notice_dialog = None;
            }
            Message::EscapePressed => {
                if self.is_busy() {
                    return Task::none();
                }
                if self.notice_dialog.is_some() {
                    self.notice_dialog = None;
                } else if self.result_modal.is_some() {
                    self.result_modal = None;
                } else if self.action_ctrl.has_open_modal() {
                    self.action_ctrl.close_modal();
                } else if let Some(d) = &mut self.date_dialog {
                    if d.picker.is_some() {
                        d.picker = None;
                    } else {
                        self.date_dialog = None;
                    }
                } else if self.context_menu.is_some() {
                    self.context_menu = None;
                }
            }
            Message::EnterPressed => {
                if self.is_busy() {
                    return Task::none();
                }
                if self.notice_dialog.is_some()
                    || self.action_ctrl.has_open_modal()
                    || self.date_dialog.is_some()
                {
                    return Task::none();
                }
                if self.result_modal.is_some() {
                    self.result_modal = None;
                }
            }
            Message::ModifiersChanged(m) => {
                self.modifiers = m;
            }
            Message::CursorMoved(p) => {
                if self.dragging.is_none() && self.files_table_cols.dragging.is_none() {
                    return Task::none();
                }
                // スプリッタードラッグ中であれば、カーソル座標から各ペイン高さを計算してクランプ
                if let Some(drag) = self.dragging {
                    match drag {
                        DragTarget::SplitTopMid => {
                            self.top_pane_height = (p.y - 150.0).clamp(100.0, 420.0);
                        }
                        DragTarget::SplitMidBottom => {
                            let mid = p.y - (150.0 + self.top_pane_height + 6.0);
                            self.mid_pane_height = mid.clamp(80.0, 320.0);
                        }
                    }
                }
                self.files_table_cols.on_cursor_moved(p.x);
            }
            Message::SplitterPressed(target) => {
                self.dragging = Some(target);
            }
            Message::MouseReleased => {
                if self.dragging.is_none() && self.files_table_cols.dragging.is_none() {
                    return Task::none();
                }
                self.dragging = None;
                self.files_table_cols.on_mouse_released();
            }
            Message::WindowResized(size) => {
                self.window_width = size.width;
                self.window_height = size.height;
                self.files_table_cols.on_window_resized(size.width);
                self.rebuild_target_options_cache();
            }
            Message::WindowCloseRequested(id) => {
                if !self.is_busy() {
                    return iced::window::close(id);
                }
            }
            Message::CommitsScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.commits_viewport_height
                };
                if (self.commits_scroll_offset_y - new_offset).abs() < 0.5
                    && (self.commits_viewport_height - effective_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.commits_scroll_offset_y = new_offset;
                self.commits_viewport_height = effective_height;
            }
            Message::FilesScrolled(vp) => {
                let new_offset = vp.absolute_offset().y;
                let new_height = vp.bounds().height;
                let effective_height = if new_height > 0.0 {
                    new_height
                } else {
                    self.files_viewport_height
                };
                let sync_task = self.files_table_cols.on_body_scrolled(&vp);
                if (self.files_scroll_offset_y - new_offset).abs() < 0.5
                    && (self.files_viewport_height - effective_height).abs() < 0.5
                    && sync_task.is_none()
                {
                    return Task::none();
                }
                self.files_scroll_offset_y = new_offset;
                self.files_viewport_height = effective_height;
                if let Some(task) = sync_task {
                    return task;
                }
            }
            Message::FilesColHandlePressed(target) => {
                let cursor_x = load_last_cursor().unwrap_or(Point::ORIGIN).x;
                let window_width = self.window_width;
                let max_w = self.measure_files_col_max_width(target);
                self.files_table_cols
                    .on_handle_pressed(target, cursor_x, window_width, |_| max_w);
            }
        }
        Task::none()
    }

    /// 指定インデックスの変更ファイルについて、組み込みまたは外部 Diff ビューアを起動します。
    fn open_diff_for_file(&mut self, idx: usize) {
        let Some(file) = self.commit_files.get(idx) else {
            return;
        };
        let selected = self.selected_commits_oldest_to_newest();
        let Some(revs) = resolve_log_diff_revisions(
            &selected,
            self.merge_manual_only,
            self.multi_include_parent,
        ) else {
            return;
        };
        // サブモジュールの場合は専用のサブモジュール Diff ビューアを起動
        if file.is_submodule {
            crate::views::submodule_diff::spawn_submodule_diff(
                &crate::views::submodule_diff::SubmoduleDiffRequest {
                    working_dir: self.working_dir.clone(),
                    path: file.path.clone(),
                    left_rev: revs.left_rev,
                    right_rev: revs.right_rev,
                    left_label: revs.left_label,
                    right_label: revs.right_label,
                },
            );
            return;
        }
        if file.is_binary && self.settings.tool_kind == DiffMergeToolKind::BuiltIn {
            self.notice_dialog = Some(tr(self.lang, TextKey::BinaryFileSkipMessage).to_string());
            return;
        }
        let req = DiffRequest {
            working_dir: self.working_dir.clone(),
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            left_rev: revs.left_rev,
            right_rev: revs.right_rev,
            left_label: revs.left_label,
            right_label: revs.right_label,
            remerge_diff: revs.remerge_diff,
        };
        if self.settings.tool_kind == DiffMergeToolKind::BuiltIn {
            spawn_builtin_diff(&req);
        } else if let Some(err) = launch_external_diff(&req, self.lang) {
            self.notice_dialog = Some(err);
        }
    }
}

/// Logs 画面の Diff 起動時に使用する比較リビジョン・ラベル情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LogDiffRevisions {
    pub(super) left_rev: String,
    pub(super) right_rev: String,
    pub(super) left_label: String,
    pub(super) right_label: String,
    pub(super) remerge_diff: bool,
}

/// 古い順→新しい順に並んだ選択コミット一覧から、Diff 比較リビジョンを解決します。
pub(super) fn resolve_log_diff_revisions(
    selected_oldest_to_newest: &[&CommitEntry],
    merge_manual_only: bool,
    multi_include_parent: bool,
) -> Option<LogDiffRevisions> {
    let oldest = selected_oldest_to_newest.first()?;
    let newest = selected_oldest_to_newest.last()?;
    let use_parent = selected_oldest_to_newest.len() == 1 || multi_include_parent;
    let (left_rev, left_label) = if use_parent {
        (
            oldest
                .parents
                .first()
                .cloned()
                .unwrap_or_else(|| crate::git::constants::EMPTY_TREE_HASH.to_string()),
            oldest
                .parents
                .first()
                .map(|p| p.chars().take(7).collect())
                .unwrap_or_else(|| "(Empty)".to_string()),
        )
    } else {
        (oldest.full_hash.clone(), oldest.short_hash.clone())
    };
    let right_rev = newest.full_hash.clone();
    let right_label = newest.short_hash.clone();
    let remerge_diff =
        selected_oldest_to_newest.len() == 1 && newest.is_merge() && merge_manual_only;
    Some(LogDiffRevisions {
        left_rev,
        right_rev,
        left_label,
        right_label,
        remerge_diff,
    })
}

/// OS ネイティブのフォルダ選択ダイアログを開き、ユーザが選択したフォルダを返します。
fn pick_export_folder(initial_dir: &std::path::Path, title: &str) -> Option<PathBuf> {
    #[cfg(not(target_os = "linux"))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if initial_dir.exists() {
            dialog = dialog.set_directory(initial_dir);
        }
        dialog.pick_folder()
    }
    #[cfg(target_os = "linux")]
    {
        let initial_str = initial_dir.to_string_lossy();
        let zenity_arg = format!("{}/", initial_str.trim_end_matches('/'));
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title",
                title,
                "--filename",
                &zenity_arg,
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getexistingdirectory", &initial_str, "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        crate::logger::log_line(
            "ERROR",
            "Failed to open folder picker: neither zenity nor kdialog is available",
        );
        None
    }
}

/// Export 時の保存先ファイルパスを決定します。
///
/// 相対パスに `..` や絶対パス要素が含まれる場合はパストラバーサル防止のためエラーを返します。
/// 単一・複数選択にかかわらず、常に `working_dir` からの相対ディレクトリ構造を保持して保存します。
pub(super) fn resolve_export_target_path(
    dest_dir: &std::path::Path,
    rel_path: &str,
) -> Result<PathBuf, String> {
    let safe_rel = crate::temp_files::validate_safe_rel_path(rel_path)?;
    Ok(dest_dir.join(safe_rel))
}

/// Windows ファイルシステムにおける予約デバイス名・禁止文字・末尾空白/ドット・セグメント長を検証します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn validate_windows_rel_path(rel_path: &std::path::Path) -> Result<(), String> {
    const RESERVED_NAMES: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    for comp in rel_path.components() {
        let std::path::Component::Normal(os_seg) = comp else {
            return Err(format!(
                "Invalid path component for Windows: {}",
                rel_path.display()
            ));
        };
        let seg = os_seg.to_string_lossy();
        if seg.encode_utf16().count() > 255 {
            return Err(format!(
                "Path segment exceeds Windows 255-character limit: {seg}"
            ));
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err(format!(
                "Path segment ends with trailing space or dot (invalid on Windows): '{seg}'"
            ));
        }
        if seg.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        }) {
            return Err(format!(
                "Path segment contains characters forbidden on Windows: '{seg}'"
            ));
        }
        let stem = seg.split('.').next().unwrap_or("");
        if RESERVED_NAMES.iter().any(|r| stem.eq_ignore_ascii_case(r)) {
            return Err(format!(
                "Path segment uses a Windows reserved device name: '{seg}'"
            ));
        }
    }
    Ok(())
}

/// 絶対パス文字列（`/` または `\` 区切り）を Windows 拡張長パス（`\\?\...` / `\\?\UNC\...`）形式へ変換します。
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn format_windows_long_path_str(abs_path: &str) -> String {
    let normalized = abs_path.replace('/', "\\");
    if normalized.starts_with(r"\\?\") {
        return normalized;
    }
    if let Some(unc_tail) = normalized.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc_tail}")
    } else {
        format!(r"\\?\{normalized}")
    }
}

/// Windows 上で `MAX_PATH` (260文字) 制限を回避するため、必要に応じて絶対化・`\\?\` プレフィックス付与を行います。
#[cfg(target_os = "windows")]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let clean = crate::git::command::strip_unc_prefix(&abs);
    PathBuf::from(format_windows_long_path_str(&clean.to_string_lossy()))
}

#[cfg(not(target_os = "windows"))]
fn to_windows_fs_path(path: &std::path::Path) -> PathBuf {
    path.to_path_buf()
}

/// Export 時の I/O エラー（`MAX_PATH`・共有違反・アクセス拒否・容量不足など）を判別して詳細メッセージを整形します。
pub(super) fn format_export_io_error_detail(
    display_path: &std::path::Path,
    action: &str,
    raw_os_error: Option<i32>,
    kind: std::io::ErrorKind,
    err_display: &str,
) -> String {
    let path_str = display_path.display().to_string();
    let path_char_len = path_str.encode_utf16().count();
    match raw_os_error {
        Some(206) => format!(
            "Path exceeds Windows MAX_PATH (260 chars) or filename length limit (255 chars) while attempting to {action} {path_str}: {err_display}"
        ),
        Some(3) | Some(123) if path_char_len >= 248 => format!(
            "Path may exceed Windows MAX_PATH (260 chars) limit (length={path_char_len}) while attempting to {action} {path_str}; try choosing a shallower destination folder: {err_display}"
        ),
        Some(32) | Some(33) => {
            format!("File is in use or locked by another process ({path_str}): {err_display}")
        }
        Some(112) | Some(39) => format!("Insufficient disk space at {path_str}: {err_display}"),
        Some(19) => format!("Destination drive is write-protected ({path_str}): {err_display}"),
        Some(5) => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ if kind == std::io::ErrorKind::PermissionDenied => format!(
            "Access denied (check folder permissions or read-only attribute) for {path_str}: {err_display}"
        ),
        _ => format!("Failed to {action} {path_str}: {err_display}"),
    }
}

fn format_export_io_error(
    display_path: &std::path::Path,
    action: &str,
    err: &std::io::Error,
) -> String {
    format_export_io_error_detail(
        display_path,
        action,
        err.raw_os_error(),
        err.kind(),
        &err.to_string(),
    )
}

/// 指定コミットから選択ファイルをエクスポート先ディレクトリへ書き出します（バックグラウンド実行用）。
pub(super) fn export_commit_files_sync(
    working_dir: &std::path::Path,
    full_hash: &str,
    dest_dir: &std::path::Path,
    paths: &[String],
) -> Result<ExportSummary, String> {
    let mut exported_count = 0usize;
    let mut failed_count = 0usize;
    let mut first_error: Option<String> = None;
    let mut seen_paths_ci: HashSet<String> = HashSet::new();

    let mut record_error = |rel: &str, err: String| {
        failed_count += 1;
        if first_error.is_none() {
            first_error = Some(format!("{rel}: {err}"));
        }
    };

    let clean_dest_dir = crate::git::command::strip_unc_prefix(dest_dir);

    let mut batch: Option<(
        std::process::Child,
        std::process::ChildStdin,
        std::io::BufReader<std::process::ChildStdout>,
    )> = None;
    let mut header_line = String::new();

    for rel in paths {
        let target_path = match resolve_export_target_path(&clean_dest_dir, rel) {
            Ok(p) => p,
            Err(e) => {
                record_error(rel, e);
                continue;
            }
        };

        #[cfg(target_os = "windows")]
        {
            if let Ok(safe_rel) = crate::temp_files::validate_safe_rel_path(rel)
                && let Err(e) = validate_windows_rel_path(&safe_rel)
            {
                record_error(rel, e);
                continue;
            }
            let normalized_ci = rel.replace('\\', "/").to_lowercase();
            if !seen_paths_ci.insert(normalized_ci) {
                record_error(
                    rel,
                    format!(
                        "Case-insensitive path collision on Windows (would overwrite earlier exported file): {rel}"
                    ),
                );
                continue;
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = &mut seen_paths_ci;
        }

        use std::io::{BufRead, Read, Write};
        use std::process::Stdio;

        if batch.is_none() {
            let mut child = match crate::git::repo::GitRepo::new(working_dir)
                .command(false)
                .args(["cat-file", "--batch"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    record_error(rel, format!("Failed to run git cat-file --batch: {e}"));
                    break;
                }
            };
            let Some(stdin) = child.stdin.take() else {
                let _ = child.wait();
                record_error(
                    rel,
                    "Failed to open stdin for git cat-file --batch".to_string(),
                );
                break;
            };
            let Some(stdout) = child.stdout.take() else {
                drop(stdin);
                let _ = child.wait();
                record_error(
                    rel,
                    "Failed to open stdout for git cat-file --batch".to_string(),
                );
                break;
            };
            batch = Some((child, stdin, std::io::BufReader::new(stdout)));
        }

        if rel.contains(['\n', '\r']) {
            record_error(
                rel,
                format!("Invalid path containing newline characters: {rel:?}"),
            );
            continue;
        }

        let Some((_, stdin, reader)) = batch.as_mut() else {
            record_error(
                rel,
                "git cat-file --batch process is not initialized".to_string(),
            );
            break;
        };
        if let Err(e) = writeln!(stdin, "{full_hash}:{rel}").and_then(|()| stdin.flush()) {
            record_error(rel, format!("Failed to write to git cat-file --batch: {e}"));
            break;
        }

        header_line.clear();
        let bytes_read = match reader.read_line(&mut header_line) {
            Ok(n) => n,
            Err(e) => {
                record_error(
                    rel,
                    format!("Failed to read header from git cat-file --batch: {e}"),
                );
                break;
            }
        };
        if bytes_read == 0 {
            record_error(rel, "Unexpected EOF from git cat-file --batch".to_string());
            break;
        }

        let header = header_line.trim_end_matches(&['\r', '\n'][..]);
        if header.ends_with(" missing") {
            record_error(
                rel,
                format!("Object not found in commit: {full_hash}:{rel}"),
            );
            continue;
        }

        let mut parts = header.split(' ');
        let (Some(_oid), Some(obj_type), Some(size_str), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            record_error(
                rel,
                format!("Malformed git cat-file --batch header: {header}"),
            );
            break;
        };

        let size = match size_str.parse::<u64>() {
            Ok(s) => s,
            Err(e) => {
                record_error(
                    rel,
                    format!("Invalid object size '{size_str}' in git cat-file --batch header: {e}"),
                );
                break;
            }
        };

        let discard_body_and_terminator = |reader: &mut std::io::BufReader<
            std::process::ChildStdout,
        >,
                                           size: u64,
                                           rel: &str,
                                           record_error: &mut dyn FnMut(&str, String)|
         -> bool {
            if let Err(e) = std::io::copy(&mut reader.by_ref().take(size), &mut std::io::sink()) {
                record_error(
                    rel,
                    format!("Failed to read object body from git cat-file --batch: {e}"),
                );
                return false;
            }
            let mut terminator = [0u8; 1];
            if let Err(e) = reader.read_exact(&mut terminator) {
                record_error(
                    rel,
                    format!("Failed to read object terminator from git cat-file --batch: {e}"),
                );
                return false;
            }
            true
        };

        if obj_type != "blob" {
            if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                break;
            }
            record_error(
                rel,
                format!("Unexpected git object type '{obj_type}' for {rel}"),
            );
            continue;
        }

        let fs_target_path = to_windows_fs_path(&target_path);
        if let Some(parent) = target_path.parent() {
            let fs_parent = fs_target_path.parent().unwrap_or(parent);
            if let Err(e) = std::fs::create_dir_all(fs_parent) {
                record_error(rel, format_export_io_error(parent, "create directory", &e));
                if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                    break;
                }
                continue;
            }
        }

        let mut out_file = match std::fs::File::create(&fs_target_path) {
            Ok(f) => f,
            Err(e) => {
                record_error(rel, format_export_io_error(&target_path, "write", &e));
                if !discard_body_and_terminator(reader, size, rel, &mut record_error) {
                    break;
                }
                continue;
            }
        };

        match std::io::copy(&mut reader.by_ref().take(size), &mut out_file) {
            Ok(copied) if copied == size => {}
            Ok(copied) => {
                drop(out_file);
                let _ = std::fs::remove_file(&fs_target_path);
                record_error(
                    rel,
                    format!(
                        "Truncated object body from git cat-file --batch for {rel}: expected {size} bytes, got {copied}"
                    ),
                );
                break;
            }
            Err(e) => {
                drop(out_file);
                let _ = std::fs::remove_file(&fs_target_path);
                record_error(rel, format!("Failed to write object body for {rel}: {e}"));
                break;
            }
        }
        let mut terminator = [0u8; 1];
        if let Err(e) = reader.read_exact(&mut terminator) {
            record_error(
                rel,
                format!("Failed to read object terminator from git cat-file --batch: {e}"),
            );
            break;
        }

        exported_count += 1;
    }

    if let Some((mut child, stdin, _reader)) = batch {
        drop(stdin);
        let _ = child.wait();
    }

    if exported_count == 0 && failed_count > 0 {
        let detail = first_error.unwrap_or_else(|| "Unknown error".to_string());
        return Err(format!(
            "Failed to export {failed_count} file(s).\nFirst error: {detail}"
        ));
    }

    Ok(ExportSummary {
        dest_dir: clean_dest_dir,
        exported_count,
        failed_count,
        first_error,
    })
}

/// 非ドラッグ時のグローバルイベントフィルタ。
///
/// `CursorMoved` は `store_last_cursor` への保存のみに留め、`ButtonReleased(Left)` も破棄して
/// 不要な `update()` / `view()` 再構築を抑止します。
pub(super) fn listen_events_idle(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            None
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// スプリッター / カラム境界ドラッグ中のグローバルイベントフィルタ。
pub(super) fn listen_events_dragging(
    event: iced::Event,
    _status: iced::event::Status,
    _id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
            store_last_cursor(position);
            Some(Message::CursorMoved(position))
        }
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            Some(Message::MouseReleased)
        }
        iced::Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => {
            Some(Message::ModifiersChanged(m))
        }
        iced::Event::Window(iced::window::Event::Resized(size)) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// 指定インデックスの行がビューポート中央付近に表示される縦スクロール位置を算出します。
pub(super) fn compute_commit_scroll_offset(
    index: usize,
    total_items: usize,
    row_height: f32,
    viewport_height: f32,
) -> f32 {
    if total_items == 0 || row_height <= 0.0 {
        return 0.0;
    }
    let vp_h = viewport_height.max(row_height);
    let total_h = total_items as f32 * row_height;
    let max_y = (total_h - vp_h).max(0.0);
    let clamped_idx = index.min(total_items - 1);
    (clamped_idx as f32 * row_height - (vp_h - row_height) * 0.5).clamp(0.0, max_y)
}

/// パス文字列を `(ファイル名, ディレクトリ部分)` に分割します（ディレクトリ区切りなし時は `""`）。
pub(super) fn split_file_and_dir(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((d, n)) => (n, d),
        None => (path, ""),
    }
}

/// 大文字・小文字を区別しない比較を優先し、同値時は元の文字列順で比較します。
fn compare_ci(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase()
        .cmp(&b.to_ascii_lowercase())
        .then_with(|| a.cmp(b))
}
