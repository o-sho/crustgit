//! Sparse Checkout 管理画面 (`SparseCheckoutView`)。
//!
//! リポジトリのフォルダ・ファイルツリーを表示し、`git sparse-checkout` の
//! チェックアウト対象パスを Cone / Non-cone モードで管理します。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use iced::widget::{
    button, checkbox, column, container, operation, radio, row, rule, scrollable, space, text,
    text_input, Id, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git::repo::GitRepo;
use crate::i18n::{tr, Lang, TextKey};
use crate::settings::AppSettings;
use crate::theme::{color as theme_color, current_resolved_theme, ColorKey};
use crate::views::{badge_container, compute_fixed_virtual_window};

/// Sparse Checkout 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// Sparse Checkout 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 560.0;
/// リスト行の固定高さ。
const ROW_HEIGHT: f32 = 22.0;
/// 仮想スクロールでビューポート上下に余分に描画する行数。
const VIRTUAL_SCROLL_OVERSCAN: usize = 3;
/// インデント 1 階層あたりの幅。
const INDENT_WIDTH: f32 = 18.0;

/// アイコン文字を一度だけ `&'static str` 化して再利用する（毎フレームの `to_string()` を回避）。
fn cached_icon_str(slot: &'static OnceLock<String>, ch: char) -> &'static str {
    slot.get_or_init(|| ch.to_string()).as_str()
}

fn icon_caret_down() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::CARET_DOWN)
}

fn icon_caret_right() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::CARET_RIGHT)
}

fn icon_folder_open() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FOLDER_OPEN)
}

fn icon_folder() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FOLDER)
}

fn icon_file() -> &'static str {
    static S: OnceLock<String> = OnceLock::new();
    cached_icon_str(&S, icons::FILE)
}

/// 指定された作業ディレクトリで実行する `git` コマンドを構築する。
fn git_command(working_dir: &Path, args: &[&str]) -> std::process::Command {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(args);
    cmd
}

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
struct FlatTreeRow {
    full_path: String,
    display_name: String,
    is_dir: bool,
    depth: usize,
    is_expanded: bool,
    check_state: CheckState,
    parent_checked: bool,
}

/// 行描画で使用する解決済みテーマカラー一式。
#[derive(Debug, Clone, Copy)]
struct RowColors {
    folder_icon: Color,
    text_primary: Color,
    text_muted: Color,
    text_renamed: Color,
}

impl RowColors {
    fn from_theme(resolved: crate::theme::ResolvedTheme) -> Self {
        Self {
            folder_icon: theme_color(resolved, ColorKey::TextWarning),
            text_primary: theme_color(resolved, ColorKey::TextPrimary),
            text_muted: theme_color(resolved, ColorKey::TextMuted),
            text_renamed: theme_color(resolved, ColorKey::GitRenamed),
        }
    }
}

/// 非同期ロード結果。
#[derive(Debug, Clone)]
pub struct SparseLoadResult {
    enabled: bool,
    is_cone: bool,
    has_custom_patterns: bool,
    nodes: Vec<SparseTreeNode>,
    error: Option<String>,
}

/// 非同期ディスパッチ結果。
#[derive(Debug, Clone)]
pub struct DispatchResult {
    error: Option<String>,
}

/// Sparse Checkout 管理画面のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    Refresh,
    LoadFinished(SparseLoadResult),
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
    working_dir: PathBuf,
    lang: Lang,
    enabled: bool,
    repo_is_cone: bool,
    is_cone: bool,
    has_custom_patterns: bool,
    nodes: Vec<SparseTreeNode>,
    filter_text: String,
    cached_rows: Vec<FlatTreeRow>,
    selected_count: usize,
    scroll_id: Id,
    scroll_offset_y: f32,
    viewport_height: f32,
    is_loading: bool,
    is_dispatching: bool,
    error_message: Option<String>,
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
            error_message: None,
        };
        let task = view.trigger_refresh();
        (view, task)
    }

    /// 別スレッドでリポジトリの Sparse Checkout 状態とファイルツリーを再読み込みする。
    fn trigger_refresh(&mut self) -> Task<Message> {
        self.is_loading = true;
        self.error_message = None;
        let working_dir = self.working_dir.clone();

        Task::perform(
            async move { load_sparse_state(&working_dir) },
            Message::LoadFinished,
        )
    }

    /// コンソールプロセス（自身を `--exec` モードで起動）を別スレッドで実行し、
    /// Sparse Checkout の適用または無効化を行う。
    fn dispatch_console(&mut self, disable: bool, paths: Vec<String>) -> Task<Message> {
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

/// コンソールプロセス（自身を `--exec` モードで起動）を実行し、Sparse Checkout の適用または無効化を行う。
fn run_console_dispatch(
    working_dir: &PathBuf,
    disable: bool,
    no_cone: bool,
    paths: Vec<String>,
) -> DispatchResult {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            return DispatchResult {
                error: Some(format!("Failed to locate current executable: {e}")),
            };
        }
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("sparse-checkout").arg(working_dir).arg("--exec");
    let mut tmp_path_to_cleanup: Option<PathBuf> = None;
    if disable {
        cmd.arg("--disable");
    } else {
        if no_cone {
            cmd.arg("--no-cone");
        }
        if !paths.is_empty() {
            let tmp_path = crate::temp_files::sparse_paths_temp_path(std::process::id());
            if let Err(e) = std::fs::write(&tmp_path, paths.join("\n")) {
                return DispatchResult {
                    error: Some(format!("Failed to write temporary paths file: {e}")),
                };
            }
            cmd.arg("--paths-file").arg(&tmp_path);
            tmp_path_to_cleanup = Some(tmp_path);
        }
    }
    let result = match cmd.status() {
        Ok(status) if status.success() => DispatchResult { error: None },
        Ok(status) => DispatchResult {
            error: Some(format!("Console process exited with status: {status}")),
        },
        Err(e) => DispatchResult {
            error: Some(format!("Failed to launch console process: {e}")),
        },
    };
    if let Some(tmp_path) = tmp_path_to_cleanup {
        let _ = std::fs::remove_file(tmp_path);
    }
    result
}

impl SparseCheckoutView {
    /// 指定されたパスのノードの展開状態を切り替える。
    fn toggle_expand_node(nodes: &mut [SparseTreeNode], target_path: &str) -> bool {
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
    fn toggle_check_node(nodes: &mut [SparseTreeNode], target_path: &str, checked: bool) -> bool {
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


/// ツリーノードのチェック状態（Tri-state）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckState {
    Unchecked,
    Indeterminate,
    Checked,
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
    fn collect_checked_paths(nodes: &[SparseTreeNode], is_cone: bool, out: &mut Vec<String>) {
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
    fn rebuild_cached_rows(&mut self) {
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
    fn clamp_scroll_offset(&mut self) -> Task<Message> {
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
    fn append_ancestor_git_config_files(nodes: &[SparseTreeNode], paths: &mut Vec<String>) {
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

    /// フラットキャッシュ 1 行分を UI 要素へ変換する。
    fn render_flat_row<'a>(
        row_data: &'a FlatTreeRow,
        is_cone: bool,
        colors: &RowColors,
    ) -> Element<'a, Message> {
        let mut row_items: Vec<Element<'a, Message>> = Vec::with_capacity(5);
        if row_data.depth > 0 {
            row_items.push(Space::new().width((row_data.depth as f32) * INDENT_WIDTH).into());
        }

        if row_data.is_dir {
            let arrow = if row_data.is_expanded {
                icon_caret_down()
            } else {
                icon_caret_right()
            };
            let path_for_expand = row_data.full_path.clone();
            row_items.push(
                button(
                    container(text(arrow).font(ICON_FONT).size(11))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                )
                .width(Length::Fixed(22.0))
                .padding([2, 0])
                .style(|theme, status| button::Style {
                    background: if matches!(status, button::Status::Hovered) {
                        Some(Background::Color(ColorKey::FlatButtonHoverBg.from_iced(theme)))
                    } else {
                        None
                    },
                    text_color: ColorKey::TextSecondary.from_iced(theme),
                    border: Border {
                        radius: 3.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .on_press(Message::ToggleExpand(path_for_expand))
                .into(),
            );

            let is_indeterminate = row_data.check_state == CheckState::Indeterminate;
            let checked_bool = row_data.check_state == CheckState::Checked || is_indeterminate;
            let next_checked = if is_indeterminate {
                true
            } else {
                !checked_bool
            };
            let path_for_check = row_data.full_path.clone();
            let mut chk = checkbox(checked_bool)
                .size(15)
                .on_toggle(move |_| Message::ToggleCheck(path_for_check.clone(), next_checked));
            if is_indeterminate {
                chk = chk.icon(iced::widget::checkbox::Icon {
                    font: ICON_FONT,
                    code_point: icons::MINUS,
                    size: Some(iced::Pixels(12.0)),
                    line_height: iced::widget::text::LineHeight::Relative(1.0),
                    shaping: iced::widget::text::Shaping::Basic,
                });
            }
            row_items.push(chk.into());

            let folder_icon = if row_data.is_expanded {
                icon_folder_open()
            } else {
                icon_folder()
            };
            row_items.push(
                text(folder_icon)
                    .font(ICON_FONT)
                    .size(14)
                    .color(colors.folder_icon)
                    .into(),
            );
            let name_color = if is_indeterminate {
                colors.text_renamed
            } else {
                colors.text_primary
            };
            row_items.push(text(&row_data.display_name).size(13).color(name_color).into());
        } else {
            row_items.push(Space::new().width(22.0).into());
            if is_cone {
                row_items.push(
                    text(icon_file())
                        .font(ICON_FONT)
                        .size(13)
                        .color(colors.text_muted)
                        .into(),
                );
                let color = if row_data.parent_checked {
                    colors.text_primary
                } else {
                    colors.text_muted
                };
                row_items.push(text(&row_data.display_name).size(13).color(color).into());
            } else {
                let path_for_check = row_data.full_path.clone();
                row_items.push(
                    checkbox(row_data.check_state == CheckState::Checked)
                        .size(15)
                        .on_toggle(move |v| Message::ToggleCheck(path_for_check.clone(), v))
                        .into(),
                );
                row_items.push(
                    text(icon_file())
                        .font(ICON_FONT)
                        .size(13)
                        .color(colors.text_muted)
                        .into(),
                );
                row_items.push(text(&row_data.display_name).size(13).into());
            }
        }

        container(
            row(row_items)
                .spacing(4)
                .align_y(Alignment::Center)
                .width(Length::Fill),
        )
        .padding([0, 4])
        .width(Length::Fill)
        .height(Length::Fixed(ROW_HEIGHT))
        .center_y(Length::Fixed(ROW_HEIGHT))
        .into()
    }
}

impl SparseCheckoutView {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Refresh => self.trigger_refresh(),
            Message::LoadFinished(res) => {
                self.is_loading = false;
                self.enabled = res.enabled;
                self.repo_is_cone = res.is_cone;
                self.is_cone = res.is_cone;
                self.has_custom_patterns = res.has_custom_patterns;
                self.nodes = res.nodes;
                self.error_message = res.error;
                self.rebuild_cached_rows();
                self.clamp_scroll_offset()
            }
            Message::DispatchFinished(res) => {
                self.is_dispatching = false;
                if let Some(err) = res.error {
                    self.error_message = Some(err);
                    Task::none()
                } else {
                    self.trigger_refresh()
                }
            }
            Message::ModeChanged(is_cone) => {
                self.is_cone = is_cone;
                self.rebuild_cached_rows();
                Task::none()
            }
            Message::FilterChanged(val) => {
                self.filter_text = val;
                self.rebuild_cached_rows();
                self.clamp_scroll_offset()
            }
            Message::ToggleExpand(path) => {
                if Self::toggle_expand_node(&mut self.nodes, &path) {
                    self.rebuild_cached_rows();
                    return self.clamp_scroll_offset();
                }
                Task::none()
            }
            Message::ToggleCheck(path, checked) => {
                if Self::toggle_check_node(&mut self.nodes, &path, checked) {
                    self.rebuild_cached_rows();
                }
                Task::none()
            }
            Message::ListScrolled(vp) => {
                let new_offset = vp.absolute_offset().y.max(0.0);
                let new_height = vp.bounds().height;
                if (self.scroll_offset_y - new_offset).abs() < 1.0
                    && (self.viewport_height - new_height).abs() < 0.5
                {
                    return Task::none();
                }
                self.scroll_offset_y = new_offset;
                if new_height > 0.0 {
                    self.viewport_height = new_height;
                }
                Task::none()
            }
            Message::Apply => {
                let mut paths = Vec::new();
                Self::collect_checked_paths(&self.nodes, self.is_cone, &mut paths);
                if !self.is_cone && !paths.is_empty() {
                    Self::append_ancestor_git_config_files(&self.nodes, &mut paths);
                }
                self.dispatch_console(false, paths)
            }
            Message::Disable => self.dispatch_console(true, Vec::new()),
            Message::Close => iced::window::latest().and_then(iced::window::close),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let resolved_theme = current_resolved_theme();
        let row_colors = RowColors::from_theme(resolved_theme);
        let is_busy = self.is_loading || self.is_dispatching;

        let (status_text, status_bg) = if !self.enabled {
            ("Disabled", crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg))
        } else if self.repo_is_cone {
            ("Enabled (Cone)", crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeSuccessBg))
        } else {
            ("Enabled (Non-cone)", crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeInfoBg))
        };

        let mut refresh_btn = button(text(icons::REFRESH.to_string()).font(ICON_FONT).size(13))
            .padding([4, 8]);
        if !is_busy {
            refresh_btn = refresh_btn.on_press(Message::Refresh);
        }

        let header_row = row![
            text(icons::SPARSE_CHECKOUT.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Sparse Checkout").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(self.working_dir.display().to_string())
                .size(13)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderPath)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let status_row = row![
            text("Status:").size(13),
            badge_container(
                text(status_text)
                    .size(12)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                status_bg
            ),
            space::horizontal(),
            refresh_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mode_row = row![
            text("Mode:").size(13),
            radio(
                tr(self.lang, TextKey::SparseConeModeLabel),
                true,
                Some(self.is_cone),
                Message::ModeChanged,
            )
            .size(15)
            .text_size(13),
            radio(
                tr(self.lang, TextKey::SparseNonConeModeLabel),
                false,
                Some(self.is_cone),
                Message::ModeChanged,
            )
            .size(15)
            .text_size(13),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let filter_row = row![
            text("Filter:").size(13),
            text_input("Filter paths...", &self.filter_text)
                .on_input(Message::FilterChanged)
                .size(13)
                .padding([4, 8])
                .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let mut top_col =
            column![header_row, status_row, mode_row, filter_row].spacing(8);

        if self.has_custom_patterns {
            top_col = top_col.push(
                badge_container(
                    text(tr(self.lang, TextKey::SparseCustomPatternsWarning))
                        .size(12)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .width(Length::Fill),
            );
        }

        if let Some(err) = &self.error_message {
            top_col = top_col.push(
                badge_container(
                    text(err)
                        .size(12)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }

        let center_elem: Element<'_, Message> = if self.is_loading {
            container(
                text(tr(self.lang, TextKey::LoadingLabel))
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else if self.nodes.is_empty() {
            container(
                text(tr(self.lang, TextKey::SparseEmptyTree))
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if self.cached_rows.is_empty() {
            container(
                text(tr(self.lang, TextKey::SparseEmptyTree))
                    .size(13)
                    .color(row_colors.text_muted),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            let vp_h = self.viewport_height.max(100.0);
            let (start, end, top_spacer, bottom_spacer) = compute_fixed_virtual_window(
                self.cached_rows.len(),
                ROW_HEIGHT,
                self.scroll_offset_y,
                vp_h,
                VIRTUAL_SCROLL_OVERSCAN,
            );

            let mut items: Vec<Element<'_, Message>> = Vec::with_capacity((end - start) + 2);
            // スペーサーは高さ 0.0 でも常に配置し、先頭・末尾をまたいだ際の子インデックスズレを防ぐ。
            items.push(Space::new().height(top_spacer).into());
            for row_data in &self.cached_rows[start..end] {
                items.push(Self::render_flat_row(row_data, self.is_cone, &row_colors));
            }
            items.push(Space::new().height(bottom_spacer).into());

            scrollable(column(items).spacing(0).width(Length::Fill))
                .id(self.scroll_id.clone())
                .on_scroll(Message::ListScrolled)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let selected_count = self.selected_count;
        let mut disable_btn = button(text(tr(self.lang, TextKey::DisableButton)).size(13)).padding([6, 14]);
        if !is_busy && self.enabled {
            disable_btn = disable_btn.on_press(Message::Disable);
        }
        let mut apply_btn = button(text(tr(self.lang, TextKey::ApplyButton)).size(13)).padding([6, 14]);
        if !is_busy {
            apply_btn = apply_btn.on_press(Message::Apply);
        }
        let close_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(13))
            .padding([6, 14])
            .on_press(Message::Close);

        let footer = row![
            text(format!("{selected_count} paths selected")).size(13),
            space::horizontal(),
            disable_btn,
            apply_btn,
            close_btn,
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let content = column![
            top_col,
            rule::horizontal(1),
            center_elem,
            rule::horizontal(1),
            footer,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill);

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

/// Sparse Checkout 管理画面を起動します。
pub fn run_sparse_checkout_view(working_dir: PathBuf) {
    let _ = iced::application(
        move || SparseCheckoutView::new(working_dir.clone()),
        SparseCheckoutView::update,
        SparseCheckoutView::view,
    )
    .title("CrustGit - Sparse Checkout")
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &SparseCheckoutView| t.clone()
    })
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(iced::Size::new(560.0, 400.0)),
        ..Default::default()
    })
    .settings({
        let (app_fonts, default_font) = load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .run();
}

/// リポジトリの現在の Sparse Checkout 設定と HEAD のファイルツリーを取得し、
/// UI 表示用のツリー構造を構築する。
fn load_sparse_state(working_dir: &Path) -> SparseLoadResult {
    // 1. Sparse Checkout の有効状態と Cone モード設定を取得
    let enabled = git_command(working_dir, &["config", "--bool", "core.sparseCheckout"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false);

    let is_cone = git_command(working_dir, &["config", "--bool", "core.sparseCheckoutCone"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() != "false")
        .unwrap_or(true);

    // 2. 有効な場合、現在設定されている sparse-checkout パターン一覧を取得
    let mut active_paths = HashSet::new();
    let mut has_custom_patterns = false;

    if enabled
        && let Ok(out) = git_command(working_dir, &["sparse-checkout", "list"]).output()
            && out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed.contains('*')
                        || trimmed.contains('?')
                        || trimmed.starts_with('!')
                        || trimmed.contains('[')
                    {
                        has_custom_patterns = true;
                    }
                    let normalized = trimmed.trim_start_matches('/').trim_end_matches('/');
                    if !normalized.is_empty() {
                        active_paths.insert(normalized.to_string());
                    }
                }
            }

    // 3. HEAD の全エントリ（ディレクトリ・ファイル）を NUL 区切りで取得
    let ls_out = match git_command(working_dir, &["ls-tree", "-r", "-t", "-z", "HEAD"]).output() {
        Ok(o) => o,
        Err(e) => {
            return SparseLoadResult {
                enabled,
                is_cone,
                has_custom_patterns,
                nodes: Vec::new(),
                error: Some(format!("Failed to run git ls-tree: {e}")),
            };
        }
    };

    if !ls_out.status.success() {
        let stderr = crate::git::output::sanitize_display_text(
            &crate::git::output::decode_git_output(&ls_out.stderr),
        )
        .trim()
        .to_string();
        return SparseLoadResult {
            enabled,
            is_cone,
            has_custom_patterns,
            nodes: Vec::new(),
            error: if stderr.is_empty() {
                None
            } else {
                Some(stderr)
            },
        };
    }

    // 4. ls-tree 出力をパースしてツリー構造を構築
    let mut entries: Vec<(String, bool)> = Vec::new();
    for record in ls_out.stdout.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(record);
        if let Some((meta, path)) = s.split_once('\t') {
            let is_dir = meta.split_whitespace().nth(1) == Some("tree");
            entries.push((path.to_string(), is_dir));
        }
    }

    let nodes = build_tree(entries, &active_paths);
    SparseLoadResult {
        enabled,
        is_cone,
        has_custom_patterns,
        nodes,
        error: None,
    }
}

/// ツリー構築用の中間ノード（`BTreeMap` により名前順でソートされる）。
#[derive(Default)]
struct TempNode {
    is_dir: bool,
    children: BTreeMap<String, TempNode>,
}

/// `(パス, ディレクトリフラグ)` の一覧から階層構造の `SparseTreeNode` リストを構築する。
fn build_tree(entries: Vec<(String, bool)>, active_paths: &HashSet<String>) -> Vec<SparseTreeNode> {
    let mut root = TempNode::default();
    for (path, is_dir) in entries {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let mut cur = &mut root;
        for (idx, part) in parts.iter().enumerate() {
            let is_last = idx + 1 == parts.len();
            let entry = cur.children.entry((*part).to_string()).or_default();
            if !is_last || is_dir {
                entry.is_dir = true;
            }
            cur = entry;
        }
    }
    convert_temp_children(root.children, "", active_paths, false)
}

/// 中間ノードのマップを再帰的に `SparseTreeNode` へ変換する。
/// ディレクトリを先に、ファイルを後に並べて返す。
fn convert_temp_children(
    map: BTreeMap<String, TempNode>,
    prefix: &str,
    active_paths: &HashSet<String>,
    parent_checked: bool,
) -> Vec<SparseTreeNode> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for (name, temp) in map {
        let full_path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let checked = parent_checked || active_paths.contains(&full_path);
        let children = convert_temp_children(temp.children, &full_path, active_paths, checked);
        let full_path_lower = full_path.to_lowercase();
        let node = SparseTreeNode {
            name,
            full_path,
            full_path_lower,
            is_dir: temp.is_dir,
            checked,
            expanded: false,
            children,
        };
        if node.is_dir {
            dirs.push(node);
        } else {
            files.push(node);
        }
    }
    dirs.extend(files);
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_view(nodes: Vec<SparseTreeNode>, is_cone: bool) -> SparseCheckoutView {
        let mut view = SparseCheckoutView {
            working_dir: PathBuf::from("/tmp/repo"),
            lang: Lang::En,
            enabled: true,
            repo_is_cone: is_cone,
            is_cone,
            has_custom_patterns: false,
            nodes,
            filter_text: String::new(),
            cached_rows: Vec::new(),
            selected_count: 0,
            scroll_id: Id::new("test_sparse_checkout_scroll"),
            scroll_offset_y: 0.0,
            viewport_height: 220.0,
            is_loading: false,
            is_dispatching: false,
            error_message: None,
        };
        view.rebuild_cached_rows();
        view
    }

    fn sample_entries() -> Vec<(String, bool)> {
        vec![
            ("src".into(), true),
            ("src/App".into(), true),
            ("src/App/Main.rs".into(), false),
            ("src/lib".into(), true),
            ("src/lib/util.rs".into(), false),
            ("README.md".into(), false),
        ]
    }

    /// `build_tree` が全ノードに小文字化フルパス（`full_path_lower`）を正しく格納することを検証する。
    #[test]
    fn test_build_tree_populates_full_path_lower() {
        let active = HashSet::new();
        let nodes = build_tree(sample_entries(), &active);
        let src = nodes.iter().find(|n| n.name == "src").unwrap();
        assert_eq!(src.full_path_lower, "src");
        let app = src.children.iter().find(|n| n.name == "App").unwrap();
        assert_eq!(app.full_path, "src/App");
        assert_eq!(app.full_path_lower, "src/app");
        let main_rs = app.children.iter().find(|n| n.name == "Main.rs").unwrap();
        assert_eq!(main_rs.full_path_lower, "src/app/main.rs");
    }

    /// ツリーの初期折りたたみ状態、展開トグル、大文字小文字を区別しないフィルタ自動展開を検証する。
    #[test]
    fn test_rebuild_cached_rows_expand_and_filter() {
        let active = HashSet::new();
        let nodes = build_tree(sample_entries(), &active);
        let mut view = make_view(nodes, true);

        // 初期状態は折りたたまれているのでトップレベルの 2 行のみ
        let paths: Vec<&str> = view.cached_rows.iter().map(|r| r.full_path.as_str()).collect();
        assert_eq!(paths, vec!["src", "README.md"]);

        // src を展開すると直下の子が並ぶ
        let _ = view.update(Message::ToggleExpand("src".into()));
        let paths: Vec<&str> = view.cached_rows.iter().map(|r| r.full_path.as_str()).collect();
        assert_eq!(paths, vec!["src", "src/App", "src/lib", "README.md"]);

        // 大文字小文字を区別しないフィルタで自動展開される
        let _ = view.update(Message::FilterChanged("MAIN".into()));
        let paths: Vec<&str> = view.cached_rows.iter().map(|r| r.full_path.as_str()).collect();
        assert_eq!(paths, vec!["src", "src/App", "src/App/Main.rs"]);
        assert!(view.cached_rows[0].is_expanded);
        assert_eq!(view.cached_rows[0].display_name, "src/");
        assert_eq!(view.cached_rows[2].display_name, "Main.rs");
    }

    /// キャッシュ済み選択件数 `selected_count` が `collect_checked_paths` の結果と常に一致することを検証する（フィルタ中・non-cone 含む）。
    #[test]
    fn test_cached_selected_count_matches_collect_checked_paths() {
        let mut active = HashSet::new();
        active.insert("src/App".to_string());
        let nodes = build_tree(sample_entries(), &active);
        let mut view = make_view(nodes, true);

        let mut collected = Vec::new();
        SparseCheckoutView::collect_checked_paths(&view.nodes, true, &mut collected);
        assert_eq!(view.selected_count, collected.len());
        assert_eq!(view.selected_count, 1);

        let src_row = view.cached_rows.iter().find(|r| r.full_path == "src").unwrap();
        assert_eq!(src_row.check_state, CheckState::Indeterminate);

        // フィルタ中も selected_count はツリー全体の件数を保持する
        let _ = view.update(Message::FilterChanged("readme".into()));
        assert_eq!(view.selected_count, 1);

        // Non-cone モードでも collect_checked_paths と一致する
        let _ = view.update(Message::ModeChanged(false));
        let mut collected_non_cone = Vec::new();
        SparseCheckoutView::collect_checked_paths(&view.nodes, false, &mut collected_non_cone);
        assert_eq!(view.selected_count, collected_non_cone.len());
    }

    /// フィルタで表示行数が減った際に、スクロール位置が最大有効オフセットにクランプされることを検証する。
    #[test]
    fn test_clamp_scroll_offset_on_filter_shrink() {
        let entries: Vec<(String, bool)> = (0..50)
            .map(|i| (format!("dir_{i:02}"), true))
            .collect();
        let nodes = build_tree(entries, &HashSet::new());
        let mut view = make_view(nodes, true);
        view.viewport_height = 220.0;
        view.scroll_offset_y = 600.0;

        // 1 件だけ一致するフィルタへ変更すると最大オフセット 0.0 にクランプされる
        let _ = view.update(Message::FilterChanged("dir_49".into()));
        assert_eq!(view.cached_rows.len(), 1);
        assert_eq!(view.scroll_offset_y, 0.0);
    }

    /// アイコン文字列ヘルパーが `icons::*` 定数と一致することを検証する。
    #[test]
    fn test_cached_icon_helpers_match_constants() {
        assert_eq!(icon_caret_down(), icons::CARET_DOWN.to_string());
        assert_eq!(icon_caret_right(), icons::CARET_RIGHT.to_string());
        assert_eq!(icon_folder_open(), icons::FOLDER_OPEN.to_string());
        assert_eq!(icon_folder(), icons::FOLDER.to_string());
        assert_eq!(icon_file(), icons::FILE.to_string());
    }

    /// 選択パスの祖先ディレクトリにある `.gitignore` / `.gitattributes` / `.gitmodules` のみが重複なく追加されることを検証する。
    #[test]
    fn test_append_ancestor_git_config_files() {
        let entries = vec![
            (".gitignore".into(), false),
            (".gitattributes".into(), false),
            (".gitmodules".into(), false),
            ("src".into(), true),
            ("src/.gitignore".into(), false),
            ("src/app".into(), true),
            ("src/app/.gitattributes".into(), false),
            ("src/app/main.rs".into(), false),
            ("src/other".into(), true),
            ("src/other/.gitignore".into(), false),
            ("docs".into(), true),
            ("docs/.gitattributes".into(), false),
        ];
        let nodes = build_tree(entries, &HashSet::new());
        // すでにルート .gitignore が含まれている状態で重複しないことも検証する
        let mut paths = vec!["src/app/main.rs".to_string(), ".gitignore".to_string()];
        SparseCheckoutView::append_ancestor_git_config_files(&nodes, &mut paths);

        assert!(paths.contains(&"src/app/main.rs".to_string()));
        assert!(paths.contains(&".gitignore".to_string()));
        assert!(paths.contains(&".gitattributes".to_string()));
        assert!(paths.contains(&".gitmodules".to_string()));
        assert!(paths.contains(&"src/.gitignore".to_string()));
        assert!(paths.contains(&"src/app/.gitattributes".to_string()));

        // 無関係な兄弟ディレクトリ配下のものは追加されない
        assert!(!paths.contains(&"src/other/.gitignore".to_string()));
        assert!(!paths.contains(&"docs/.gitattributes".to_string()));

        // 重複がないこと
        assert_eq!(
            paths.iter().filter(|p| p.as_str() == ".gitignore").count(),
            1
        );
    }

    /// 一部選択状態（`Indeterminate`）のディレクトリをチェックすると、配下すべてが選択状態になることを検証する。
    #[test]
    fn test_toggle_check_indeterminate_dir_checks_all() {
        let mut active = HashSet::new();
        active.insert("src/App".to_string());
        let nodes = build_tree(sample_entries(), &active);
        let mut view = make_view(nodes, false);

        let src_row = view.cached_rows.iter().find(|r| r.full_path == "src").unwrap();
        assert_eq!(src_row.check_state, CheckState::Indeterminate);

        let _ = view.update(Message::ToggleCheck("src".into(), true));

        let src_row = view.cached_rows.iter().find(|r| r.full_path == "src").unwrap();
        assert_eq!(src_row.check_state, CheckState::Checked);
        let src_node = view.nodes.iter().find(|n| n.full_path == "src").unwrap();
        assert!(src_node.checked);
        assert!(src_node.children.iter().all(|c| c.checked));
    }
}