//! Sparse Checkout 管理画面 (`SparseCheckoutView`)。
//!
//! リポジトリのフォルダ・ファイルツリーを表示し、`git sparse-checkout` の
//! チェックアウト対象パスを Cone / Non-cone モードで管理します。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use iced::widget::{
    button, checkbox, column, container, radio, row, rule, scrollable, space, text, text_input,
    Space,
};
use iced::{Alignment, Background, Border, Element, Length, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git_runner::new_git_command;
use crate::i18n::{tr, Lang, TextKey};
use crate::settings::AppSettings;
use crate::views::badge_container;

/// Sparse Checkout 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 760.0;
/// Sparse Checkout 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 560.0;
/// リスト行の固定高さ。
const ROW_HEIGHT: f32 = 22.0;

/// 指定された作業ディレクトリで実行する `git` コマンドを構築する。
fn git_command(working_dir: &Path, args: &[&str]) -> std::process::Command {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(args);
    cmd
}

/// ツリーノード（フォルダまたはファイル）。
#[derive(Debug, Clone)]
pub struct SparseTreeNode {
    pub name: String,
    pub full_path: String,
    pub is_dir: bool,
    pub checked: bool,
    pub expanded: bool,
    pub children: Vec<SparseTreeNode>,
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
            let tmp_path = std::env::temp_dir().join(format!(
                "crustgit_sparse_paths_{}.txt",
                std::process::id()
            ));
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

    /// ツリー内のチェック済みパス数を再帰的にカウントする。
    fn count_checked(nodes: &[SparseTreeNode], is_cone: bool) -> usize {
        let mut out = Vec::new();
        Self::collect_checked_paths(nodes, is_cone, &mut out);
        out.len()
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

    /// ノード自身またはその子孫がフィルタ文字列（小文字）に一致するかを判定する。
    fn node_matches_filter(node: &SparseTreeNode, filter_lower: &str) -> bool {
        if filter_lower.is_empty() {
            return true;
        }
        if node.full_path.to_lowercase().contains(filter_lower) {
            return true;
        }
        node.children
            .iter()
            .any(|c| Self::node_matches_filter(c, filter_lower))
    }

    /// ツリーノードを再帰的に UI 要素へ変換する。
    fn render_tree_nodes<'a>(
        nodes: &'a [SparseTreeNode],
        is_cone: bool,
        parent_checked: bool,
        filter_lower: &str,
        depth: usize,
        out: &mut Vec<Element<'a, Message>>,
    ) {
        let indent_width = 18.0_f32;

        for node in nodes {
            if !Self::node_matches_filter(node, filter_lower) {
                continue;
            }

            let state = Self::node_check_state(node, is_cone);
            let is_expanded = node.expanded || !filter_lower.is_empty();
            let path_for_expand = node.full_path.clone();
            let path_for_check = node.full_path.clone();

            let mut row_items: Vec<Element<'a, Message>> = Vec::new();
            if depth > 0 {
                row_items.push(Space::new().width((depth as f32) * indent_width).into());
            }

            if node.is_dir {
                let arrow = if is_expanded {
                    icons::CARET_DOWN
                } else {
                    icons::CARET_RIGHT
                };
                row_items.push(
                    button(
                        container(text(arrow.to_string()).font(ICON_FONT).size(11))
                            .width(Length::Fill)
                            .center_x(Length::Fill),
                    )
                    .width(Length::Fixed(22.0))
                    .padding([2, 0])
                        .style(|theme, status| button::Style {
                            background: if matches!(status, button::Status::Hovered) {
                                Some(Background::Color(crate::theme::ColorKey::FlatButtonHoverBg.from_iced(theme)))
                            } else {
                                None
                            },
                            text_color: crate::theme::ColorKey::TextSecondary.from_iced(theme),
                            border: Border {
                                radius: 3.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .on_press(Message::ToggleExpand(path_for_expand))
                        .into(),
                );

                let is_indeterminate = state == CheckState::Indeterminate;
                let checked_bool = state == CheckState::Checked || is_indeterminate;
                let next_checked = if is_indeterminate {
                    true
                } else {
                    !checked_bool
                };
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

                let folder_icon = if is_expanded {
                    icons::FOLDER_OPEN
                } else {
                    icons::FOLDER
                };
                let resolved_theme = crate::theme::current_resolved_theme();
                row_items.push(
                    text(folder_icon.to_string())
                        .font(ICON_FONT)
                        .size(14)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextWarning))
                        .into(),
                );
                let name_color = if state == CheckState::Indeterminate {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::GitRenamed)
                } else {
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary)
                };
                row_items.push(text(format!("{}/", node.name)).size(13).color(name_color).into());
            } else {
                let resolved_theme = crate::theme::current_resolved_theme();
                row_items.push(Space::new().width(22.0).into());
                if is_cone {
                    row_items.push(
                        text(icons::FILE.to_string())
                            .font(ICON_FONT)
                            .size(13)
                            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted))
                            .into(),
                    );
                    let color = if parent_checked {
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary)
                    } else {
                        crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)
                    };
                    row_items.push(text(&node.name).size(13).color(color).into());
                } else {
                    row_items.push(
                        checkbox(node.checked)
                            .size(15)
                            .on_toggle(move |v| Message::ToggleCheck(path_for_check.clone(), v))
                            .into(),
                    );
                    row_items.push(
                        text(icons::FILE.to_string())
                            .font(ICON_FONT)
                            .size(13)
                            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted))
                            .into(),
                    );
                    row_items.push(text(&node.name).size(13).into());
                }
            }

            let row_elem = container(
                row(row_items)
                    .spacing(4)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
            )
            .padding([0, 4])
            .width(Length::Fill)
            .height(Length::Fixed(ROW_HEIGHT))
            .center_y(Length::Fixed(ROW_HEIGHT));

            out.push(row_elem.into());

            if node.is_dir && is_expanded {
                let child_parent_checked = state == CheckState::Checked || parent_checked;
                Self::render_tree_nodes(
                    &node.children,
                    is_cone,
                    child_parent_checked,
                    filter_lower,
                    depth + 1,
                    out,
                );
            }
        }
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
                Task::none()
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
                Task::none()
            }
            Message::FilterChanged(val) => {
                self.filter_text = val;
                Task::none()
            }
            Message::ToggleExpand(path) => {
                Self::toggle_expand_node(&mut self.nodes, &path);
                Task::none()
            }
            Message::ToggleCheck(path, checked) => {
                Self::toggle_check_node(&mut self.nodes, &path, checked);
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
        let resolved_theme = crate::theme::current_resolved_theme();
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
        } else {
            let filter_lower = self.filter_text.trim().to_lowercase();
            let mut items = Vec::new();
            Self::render_tree_nodes(&self.nodes, self.is_cone, false, &filter_lower, 0, &mut items);
            scrollable(column(items).spacing(1).width(Length::Fill))
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };

        let selected_count = Self::count_checked(&self.nodes, self.is_cone);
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
            ..Default::default()
        }
    })
    .run();
}

/// リポジトリの現在の Sparse Checkout 設定と HEAD のファイルツリーを取得し、
/// UI 表示用のツリー構造を構築する。
fn load_sparse_state(working_dir: &PathBuf) -> SparseLoadResult {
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

    if enabled {
        if let Ok(out) = git_command(working_dir, &["sparse-checkout", "list"]).output() {
            if out.status.success() {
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
        let stderr = crate::git_runner::sanitize_display_text(
            &crate::git_runner::decode_git_output(&ls_out.stderr),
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
        let node = SparseTreeNode {
            name,
            full_path,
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