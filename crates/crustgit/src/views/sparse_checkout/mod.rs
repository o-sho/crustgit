//! Sparse Checkout 管理画面 (`SparseCheckoutView`)。
//!
//! リポジトリのフォルダ・ファイルツリーを表示し、`git sparse-checkout` の
//! チェックアウト対象パスを Cone / Non-cone モードで管理します。

mod data;
#[cfg(test)]
mod tests;
mod update;
mod view;

use std::collections::HashSet;
use std::path::PathBuf;

use iced::Task;
use iced::widget::{Id, operation, scrollable};

use crate::i18n::Lang;
use crate::settings::AppSettings;

use data::{load_sparse_state, run_console_dispatch};

/// Sparse Checkout 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// Sparse Checkout 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 560.0;
/// リスト行の固定高さ。
pub(super) const ROW_HEIGHT: f32 = 22.0;
/// 仮想スクロールでビューポート上下に余分に描画する行数。
pub(super) const VIRTUAL_SCROLL_OVERSCAN: usize = 3;
/// インデント 1 階層あたりの幅。
pub(super) const INDENT_WIDTH: f32 = 18.0;

/// ツリーノード（フォルダまたはファイル）。
#[derive(Debug, Clone)]
pub struct SparseTreeNode {
    pub name: String,
    pub full_path: String,
    /// フィルタ判定用の小文字化済みフルパス（バックグラウンド構築時に1回だけ算出）。
    pub full_path_lower: String,
    pub is_dir: bool,
    pub checked: bool,
    pub expanded: bool,
    pub children: Vec<SparseTreeNode>,
}

/// 仮想スクロール表示用のフラット化された1行分のキャッシュ。
#[derive(Debug, Clone)]
pub(super) struct FlatTreeRow {
    pub(super) full_path: String,
    pub(super) display_name: String,
    pub(super) is_dir: bool,
    pub(super) depth: usize,
    pub(super) is_expanded: bool,
    pub(super) check_state: CheckState,
    pub(super) parent_checked: bool,
}

/// 非同期ロード結果。
#[derive(Debug, Clone)]
pub struct SparseLoadResult {
    pub(super) enabled: bool,
    pub(super) is_cone: bool,
    pub(super) has_custom_patterns: bool,
    pub(super) nodes: Vec<SparseTreeNode>,
    pub(super) error: Option<String>,
}

/// 非同期ディスパッチ結果。
#[derive(Debug, Clone)]
pub struct DispatchResult {
    pub(super) error: Option<String>,
}

/// Sparse Checkout 管理画面のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    Refresh,
    LoadFinished {
        request_id: u64,
        result: SparseLoadResult,
    },
    DispatchFinished(DispatchResult),
    ModeChanged(bool),
    FilterChanged(String),
    ToggleExpand(String),
    ToggleCheck(String, bool),
    ListScrolled(scrollable::Viewport),
    Apply,
    Disable,
    Close,
}

/// Sparse Checkout 管理画面のビュー状態。
pub struct SparseCheckoutView {
    pub(super) working_dir: PathBuf,
    pub(super) lang: Lang,
    pub(super) enabled: bool,
    pub(super) repo_is_cone: bool,
    pub(super) is_cone: bool,
    pub(super) has_custom_patterns: bool,
    pub(super) nodes: Vec<SparseTreeNode>,
    pub(super) filter_text: String,
    pub(super) cached_rows: Vec<FlatTreeRow>,
    pub(super) selected_count: usize,
    pub(super) scroll_id: Id,
    pub(super) scroll_offset_y: f32,
    pub(super) viewport_height: f32,
    pub(super) is_loading: bool,
    pub(super) is_dispatching: bool,
    pub(super) request_id: u64,
    pub(super) error_message: Option<String>,
}

/// ツリーノードのチェック状態（Tri-state）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckState {
    Unchecked,
    Indeterminate,
    Checked,
}

impl SparseCheckoutView {
    /// `SparseCheckoutView` を初期化し、バックグラウンドで初期状態の読み込みを開始する。
    pub fn new(working_dir: PathBuf) -> (Self, Task<Message>) {
        let settings = AppSettings::load();
        let mut view = Self {
            working_dir,
            lang: settings.language,
            enabled: false,
            repo_is_cone: true,
            is_cone: true,
            has_custom_patterns: false,
            nodes: Vec::new(),
            filter_text: String::new(),
            cached_rows: Vec::new(),
            selected_count: 0,
            scroll_id: Id::new("sparse_checkout_tree_scroll"),
            scroll_offset_y: 0.0,
            viewport_height: 400.0,
            is_loading: false,
            is_dispatching: false,
            request_id: 0,
            error_message: None,
        };
        let task = view.trigger_refresh();
        (view, task)
    }

    /// 別スレッドでリポジトリの Sparse Checkout 状態とファイルツリーを再読み込みする。
    pub(super) fn trigger_refresh(&mut self) -> Task<Message> {
        self.is_loading = true;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.error_message = None;
        let working_dir = self.working_dir.clone();

        Task::perform(
            async move { load_sparse_state(&working_dir) },
            move |result| Message::LoadFinished { request_id, result },
        )
    }

    /// コンソールプロセス（自身を `--exec` モードで起動）を別スレッドで実行し、
    /// Sparse Checkout の適用または無効化を行う。
    pub(super) fn dispatch_console(&mut self, disable: bool, paths: Vec<String>) -> Task<Message> {
        self.is_dispatching = true;
        self.error_message = None;
        let working_dir = self.working_dir.clone();
        let no_cone = !self.is_cone;

        Task::perform(
            async move { run_console_dispatch(&working_dir, disable, no_cone, paths) },
            Message::DispatchFinished,
        )
    }
}

impl SparseCheckoutView {
    /// 指定されたパスのノードの展開状態を切り替える。
    pub(super) fn toggle_expand_node(nodes: &mut [SparseTreeNode], target_path: &str) -> bool {
        for node in nodes {
            if node.full_path == target_path {
                node.expanded = !node.expanded;
                return true;
            }
            if node.is_dir && Self::toggle_expand_node(&mut node.children, target_path) {
                return true;
            }
        }
        false
    }

    /// 指定されたパスのノード（およびディレクトリなら配下すべて）のチェック状態を切り替える。
    pub(super) fn toggle_check_node(
        nodes: &mut [SparseTreeNode],
        target_path: &str,
        checked: bool,
    ) -> bool {
        for node in nodes {
            if node.full_path == target_path {
                if node.is_dir {
                    Self::set_checked_recursive(node, checked);
                } else {
                    node.checked = checked;
                }
                return true;
            }
            if node.is_dir && Self::toggle_check_node(&mut node.children, target_path, checked) {
                return true;
            }
        }
        false
    }
}

impl SparseCheckoutView {
    /// ノードの現在の Tri-state チェック状態を再帰的に計算する。
    fn node_check_state(node: &SparseTreeNode, is_cone: bool) -> CheckState {
        if !node.is_dir || node.children.is_empty() {
            return if node.checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            };
        }

        let mut has_checked = false;
        let mut has_unchecked = false;
        let mut relevant_children = 0;

        for child in &node.children {
            if is_cone && !child.is_dir {
                continue;
            }
            relevant_children += 1;
            match Self::node_check_state(child, is_cone) {
                CheckState::Checked => has_checked = true,
                CheckState::Unchecked => has_unchecked = true,
                CheckState::Indeterminate => {
                    has_checked = true;
                    has_unchecked = true;
                }
            }
            if has_checked && has_unchecked {
                return CheckState::Indeterminate;
            }
        }

        if relevant_children == 0 {
            return if node.checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            };
        }

        if has_checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        }
    }

    /// ノードとその全子孫の `checked` 状態を一括設定する。
    fn set_checked_recursive(node: &mut SparseTreeNode, checked: bool) {
        node.checked = checked;
        for child in &mut node.children {
            Self::set_checked_recursive(child, checked);
        }
    }

    /// ツリーからチェック済みのパスを再帰的に収集する。
    /// ディレクトリが全選択 (`Checked`) の場合はそのディレクトリのみを収集し、配下は省略する。
    /// 一部選択 (`Indeterminate`) の場合は子を再帰的に収集する。
    pub(super) fn collect_checked_paths(
        nodes: &[SparseTreeNode],
        is_cone: bool,
        out: &mut Vec<String>,
    ) {
        for node in nodes {
            if is_cone && !node.is_dir {
                continue;
            }
            match Self::node_check_state(node, is_cone) {
                CheckState::Checked => {
                    out.push(node.full_path.clone());
                }
                CheckState::Indeterminate => {
                    if !node.children.is_empty() {
                        Self::collect_checked_paths(&node.children, is_cone, out);
                    }
                }
                CheckState::Unchecked => {}
            }
        }
    }

    /// ツリー全体から表示用のフラット行キャッシュ (`cached_rows`) と選択パス数 (`selected_count`) を
    /// 1 パス（ボトムアップ）で再構築する。
    pub(super) fn rebuild_cached_rows(&mut self) {
        let filter_lower = self.filter_text.trim().to_lowercase();
        let mut rows = Vec::new();
        let mut total_selected = 0;

        for node in &self.nodes {
            let (_matched, _state, count) = Self::build_flat_rows_node(
                node,
                self.is_cone,
                false,
                &filter_lower,
                0,
                true,
                &mut rows,
            );
            total_selected += count;
        }

        self.cached_rows = rows;
        self.selected_count = total_selected;
    }

    /// 1 ノード分を処理し、`(自身または子孫がフィルタ一致, CheckState, チェック済みパス数)` を返す。
    fn build_flat_rows_node(
        node: &SparseTreeNode,
        is_cone: bool,
        parent_checked: bool,
        filter_lower: &str,
        depth: usize,
        emit_rows: bool,
        out: &mut Vec<FlatTreeRow>,
    ) -> (bool, CheckState, usize) {
        let self_match = filter_lower.is_empty() || node.full_path_lower.contains(filter_lower);
        let is_expanded = node.expanded || !filter_lower.is_empty();

        // ファイルまたは空ディレクトリ（葉ノード）
        if !node.is_dir || node.children.is_empty() {
            let state = if node.checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            };
            let count = if is_cone && !node.is_dir {
                0
            } else if state == CheckState::Checked {
                1
            } else {
                0
            };

            if emit_rows && self_match {
                let display_name = if node.is_dir {
                    format!("{}/", node.name)
                } else {
                    node.name.clone()
                };
                out.push(FlatTreeRow {
                    full_path: node.full_path.clone(),
                    display_name,
                    is_dir: node.is_dir,
                    depth,
                    is_expanded,
                    check_state: state,
                    parent_checked,
                });
            }
            return (self_match, state, count);
        }

        // 子を持つディレクトリノード
        let row_idx = out.len();
        if emit_rows {
            out.push(FlatTreeRow {
                full_path: node.full_path.clone(),
                display_name: format!("{}/", node.name),
                is_dir: true,
                depth,
                is_expanded,
                check_state: CheckState::Unchecked,
                parent_checked,
            });
        }

        let emit_children = emit_rows && is_expanded;
        let mut any_child_match = false;
        let mut has_checked = false;
        let mut has_unchecked = false;
        let mut relevant_children = 0;
        let mut children_checked_count = 0;

        for child in &node.children {
            let (child_match, child_state, child_count) = Self::build_flat_rows_node(
                child,
                is_cone,
                parent_checked,
                filter_lower,
                depth + 1,
                emit_children,
                out,
            );
            if child_match {
                any_child_match = true;
            }
            if is_cone && !child.is_dir {
                continue;
            }
            relevant_children += 1;
            children_checked_count += child_count;
            match child_state {
                CheckState::Checked => has_checked = true,
                CheckState::Unchecked => has_unchecked = true,
                CheckState::Indeterminate => {
                    has_checked = true;
                    has_unchecked = true;
                }
            }
        }

        let state = if relevant_children == 0 {
            if node.checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            }
        } else if has_checked && has_unchecked {
            CheckState::Indeterminate
        } else if has_checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        };

        let count = match state {
            CheckState::Checked => 1,
            CheckState::Indeterminate => children_checked_count,
            CheckState::Unchecked => 0,
        };

        let matched = self_match || any_child_match;
        if emit_rows {
            if matched {
                out[row_idx].check_state = state;
                // 親ディレクトリが Checked と確定した場合、Cone モードの直下ファイル行の文字色を更新する。
                if is_cone && is_expanded && state == CheckState::Checked && !parent_checked {
                    for row in &mut out[row_idx + 1..] {
                        if row.depth == depth + 1 && !row.is_dir {
                            row.parent_checked = true;
                        }
                    }
                }
            } else {
                out.truncate(row_idx);
            }
        }

        (matched, state, count)
    }

    /// 現在の行数・ビューポート高さからスクロール位置をクランプし、`scroll_to` タスクを返す。
    pub(super) fn clamp_scroll_offset(&mut self) -> Task<Message> {
        let total_height = self.cached_rows.len() as f32 * ROW_HEIGHT;
        let max_y = (total_height - self.viewport_height.max(100.0)).max(0.0);
        let clamped = self.scroll_offset_y.clamp(0.0, max_y);
        if (self.scroll_offset_y - clamped).abs() >= 0.5 {
            self.scroll_offset_y = clamped;
            operation::scroll_to(
                self.scroll_id.clone(),
                operation::AbsoluteOffset { x: 0.0, y: clamped },
            )
        } else {
            self.scroll_offset_y = clamped;
            Task::none()
        }
    }

    /// Non-cone モード時、リポジトリルートおよび選択パスの各親ディレクトリ直下にある
    /// `.gitignore` / `.gitattributes` / `.gitmodules` を自動的にチェックアウト対象へ追加する。
    pub(super) fn append_ancestor_git_config_files(
        nodes: &[SparseTreeNode],
        paths: &mut Vec<String>,
    ) {
        let mut relevant_dirs = HashSet::new();
        relevant_dirs.insert(String::new()); // リポジトリルート

        for p in paths.iter() {
            let mut cur = p.as_str();
            while let Some((parent, _)) = cur.rsplit_once('/') {
                relevant_dirs.insert(parent.to_string());
                cur = parent;
            }
        }

        let mut existing: HashSet<String> = paths.iter().cloned().collect();
        Self::collect_git_config_files_in_dirs(nodes, "", &relevant_dirs, &mut existing, paths);
    }

    fn collect_git_config_files_in_dirs(
        nodes: &[SparseTreeNode],
        current_dir: &str,
        relevant_dirs: &HashSet<String>,
        existing: &mut HashSet<String>,
        out: &mut Vec<String>,
    ) {
        let dir_is_relevant = relevant_dirs.contains(current_dir);
        for node in nodes {
            if node.is_dir {
                if !node.children.is_empty() {
                    Self::collect_git_config_files_in_dirs(
                        &node.children,
                        &node.full_path,
                        relevant_dirs,
                        existing,
                        out,
                    );
                }
            } else if dir_is_relevant
                && matches!(
                    node.name.as_str(),
                    ".gitignore" | ".gitattributes" | ".gitmodules"
                )
                && existing.insert(node.full_path.clone())
            {
                out.push(node.full_path.clone());
            }
        }
    }
}

/// Sparse Checkout 管理画面を起動します。
pub fn run_sparse_checkout_view(working_dir: PathBuf) {
    crate::app_runner::run_app(
        "CrustGit - Sparse Checkout",
        crate::app_runner::WindowConfig::new(iced::Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(iced::Size::new(560.0, 400.0)),
        move || SparseCheckoutView::new(working_dir.clone()),
        SparseCheckoutView::update,
        SparseCheckoutView::view,
    );
}
