//! Submodule（gitlink モード `160000`）専用の軽量 Diff ビューア UI モジュール。
//!
//! Settings の Diff ツール設定に依存せず、左右リビジョンの参照コミット（短縮7桁ハッシュ＋1行目メッセージ）と
//! Working Tree の dirty 件数（Modified / Untracked）、およびサブモジュール自身の Changes / Logs 画面への遷移を提供します。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use iced::keyboard::{self, key::Named, Key};
use iced::widget::{
    button, column, container, row, rule, scrollable, space, text, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};

use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git::command::strip_unc_prefix;
use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::output::decode_git_output;
use crate::git::repo::GitRepo;
use crate::i18n::{tr, Lang, TextKey};
use crate::views::{badge_container, WORKING_TREE_REV};

/// Submodule Diff 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 560.0;
/// Submodule Diff 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 320.0;
/// Submodule Diff 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 460.0;
/// Submodule Diff 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 280.0;

/// Submodule Diff 専用ビューアへの起動リクエスト。
#[derive(Debug, Clone)]
pub struct SubmoduleDiffRequest {
    /// 親リポジトリのルート作業ディレクトリ。
    pub working_dir: PathBuf,
    /// サブモジュールのリポジトリ相対パス。
    pub path: String,
    /// 比較元リビジョン（例: `"HEAD"`, `":0"`, `EMPTY_TREE_HASH`）。
    pub left_rev: String,
    /// 比較先リビジョン（例: `":0"`, `"WORKING_TREE"`）。
    pub right_rev: String,
    /// ヘッダー表示用の左側ラベル。
    pub left_label: String,
    /// ヘッダー表示用の右側ラベル。
    pub right_label: String,
}

/// 現在の実行バイナリを `--internal-submodule-diff` モードで別プロセス起動します。
pub fn spawn_submodule_diff(req: &SubmoduleDiffRequest) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let clean_dir = strip_unc_prefix(&req.working_dir);
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--internal-submodule-diff")
        .arg(&clean_dir)
        .arg(&req.path)
        .arg("--left-rev")
        .arg(&req.left_rev)
        .arg("--right-rev")
        .arg(&req.right_rev)
        .arg("--left-label")
        .arg(&req.left_label)
        .arg("--right-label")
        .arg(&req.right_label)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Err(e) = cmd.spawn() {
        crate::logger::log_line(
            "ERROR",
            &format!("Failed to spawn submodule diff viewer: {e}"),
        );
    }
}

/// コミット参照情報（フルハッシュ、短縮7桁ハッシュ、更新ユーザー、日時、1行目メッセージ）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleCommitInfo {
    /// コミットの完全な SHA-1 ハッシュ。
    pub full_hash: String,
    /// 表示用の短縮ハッシュ（先頭7文字）。
    pub short_hash: String,
    /// コミットの作成者（Author Name）。未初期化時などは空文字。
    pub author: String,
    /// コミットの作成日時（`yyyy/MM/dd HH:mm:ss`）。未初期化時などは空文字。
    pub date: String,
    /// コミットメッセージの1行目（件名）。未初期化時などは空文字。
    pub subject: String,
}

/// Working Tree の dirty 件数集計結果。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkingTreeCounts {
    /// 追跡対象ファイルの変更・ステージ済み件数。
    pub modified_count: usize,
    /// 未追跡ファイル（`??`）の件数。
    pub untracked_count: usize,
}

/// 非同期ワーカーから UI へ渡す Submodule Diff 読み込み結果。
#[derive(Debug, Clone)]
pub struct SubmoduleDiffData {
    /// サブモジュールがローカルに初期化済み（ディレクトリかつ `.git` 存在）かどうか。
    pub is_initialized: bool,
    /// 比較元リビジョンの参照コミット情報。
    pub left_commit: Option<SubmoduleCommitInfo>,
    /// 比較先リビジョンの参照コミット情報。
    pub right_commit: Option<SubmoduleCommitInfo>,
    /// サブモジュール内 Working Tree の dirty 件数。
    pub wt_counts: WorkingTreeCounts,
}

/// Submodule Diff 専用ビューアのメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Box<SubmoduleDiffData>),
    CopyText(String),
    OpenChanges,
    OpenLogs,
    Close,
}

/// Submodule Diff 専用ビューアアプリ。
pub struct SubmoduleDiffViewApp {
    /// 起動時に渡された比較リクエスト情報。
    req: SubmoduleDiffRequest,
    /// UI 表示言語設定。
    lang: Lang,
    /// バックグラウンドでのデータ取得中フラグ。
    loading: bool,
    /// 取得済みの Submodule Diff データ。
    data: Option<SubmoduleDiffData>,
}

impl SubmoduleDiffViewApp {
    /// 新規 `SubmoduleDiffViewApp` を構築し、バックグラウンドでデータ取得を開始します。
    pub fn new(req: SubmoduleDiffRequest) -> (Self, Task<Message>) {
        let req_clone = req.clone();
        let task = Task::perform(
            async move {
                let (tx, rx) = iced::futures::channel::oneshot::channel();
                std::thread::spawn(move || {
                    let data = load_submodule_diff_data(&req_clone);
                    let _ = tx.send(data);
                });
                rx.await.unwrap_or_else(|_| SubmoduleDiffData {
                    is_initialized: false,
                    left_commit: None,
                    right_commit: None,
                    wt_counts: WorkingTreeCounts::default(),
                })
            },
            |data| Message::Loaded(Box::new(data)),
        );

        let app = Self {
            req,
            lang: crate::settings::AppSettings::load().language,
            loading: true,
            data: None,
        };
        (app, task)
    }

    /// 親プロセスから独立したサブモジュール自身の `changes` / `logs` 画面を起動します。
    fn spawn_submodule_action(&self, action: &str) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let submod_dir = strip_unc_prefix(&self.req.working_dir.join(&self.req.path));
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(action).arg(&submod_dir);
        if action == "logs"
            && let Some(hash) = self
                .data
                .as_ref()
                .and_then(|d| d.right_commit.as_ref().map(|c| c.full_hash.as_str()))
                .filter(|h| !h.is_empty() && *h != EMPTY_TREE_HASH)
            {
                cmd.arg("--target").arg(hash);
            }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Err(e) = cmd.spawn() {
            crate::logger::log_line(
                "ERROR",
                &format!("Failed to spawn submodule {action} window: {e}"),
            );
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(data) => {
                self.data = Some(*data);
                self.loading = false;
                Task::none()
            }
            Message::CopyText(text) => iced::clipboard::write(text),
            Message::OpenChanges => {
                self.spawn_submodule_action("changes");
                Task::none()
            }
            Message::OpenLogs => {
                self.spawn_submodule_action("logs");
                Task::none()
            }
            Message::Close => iced::window::latest().and_then(iced::window::close),
        }
    }

    pub fn subscription(&self) -> Subscription<Message> {
        keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            } => Some(Message::Close),
            _ => None,
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        let resolved_theme = crate::theme::current_resolved_theme();

        let header = container(
            row![
                text(icons::DIFF.to_string())
                    .font(ICON_FONT)
                    .size(16)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
                text("Submodule Diff").size(16).font(crate::fonts::ui_bold_font()),
                text("|")
                    .size(14)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
                text(&self.req.path).size(14),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill);

        let body: Element<'_, Message> = if self.loading {
            container(
                text("Loading...")
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
            )
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else if let Some(data) = &self.data {
            let mut content = column![].spacing(8).width(Length::Fill);

            // サブモジュール未初期化時の警告バナー（削除されたサブモジュールは除く）
            if should_show_uninitialized_banner(data) {
                let warn_banner = badge_container(
                    text(tr(self.lang, TextKey::SubmoduleNotInitialized))
                        .size(12)
                        .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([4, 8]);
                content = content.push(warn_banner);
            }

            // 比較元・比較先で参照コミットが変化しているか判定
            let pointer_changed = data.left_commit.as_ref().map(|c| &c.full_hash)
                != data.right_commit.as_ref().map(|c| &c.full_hash);

            if pointer_changed {
                let (del_bg, del_fg, add_bg, add_fg) = (
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelBg),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelText),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddBg),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddText),
                );

                let mut from_row = row![text(format!("From ({}):", self.req.left_label)).size(13)]
                    .spacing(6)
                    .align_y(Alignment::Center);
                if let Some(c) = data.left_commit.as_ref().filter(|c| !c.full_hash.is_empty()) {
                    from_row = from_row.push(copy_icon_button(c.full_hash.clone()));
                }
                content = content.push(from_row);
                let left_text = format_commit_lines("-", data.left_commit.as_ref());
                content = content.push(render_full_width_band(del_bg, del_fg, left_text));

                content = content.push(Space::new().height(2));

                let mut to_row = row![text(format!("To ({}):", self.req.right_label)).size(13)]
                    .spacing(6)
                    .align_y(Alignment::Center);
                if let Some(c) = data.right_commit.as_ref().filter(|c| !c.full_hash.is_empty()) {
                    to_row = to_row.push(copy_icon_button(c.full_hash.clone()));
                }
                content = content.push(to_row);
                let right_text = format_commit_lines("+", data.right_commit.as_ref());
                content = content.push(render_full_width_band(add_bg, add_fg, right_text));
            } else {
                match &data.right_commit {
                    Some(c) => {
                        content = content.push(
                            row![
                                text(format!("Commit: {}", c.full_hash))
                                    .font(crate::fonts::mono_font())
                                    .size(13),
                                copy_icon_button(c.full_hash.clone()),
                                text(tr(self.lang, TextKey::SubmoduleNoPointerChange))
                                    .size(12)
                                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        );
                        let meta = format_meta_line(&c.date, &c.author);
                        if !meta.is_empty() {
                            content = content.push(
                                text(format!("  {meta}"))
                                    .font(crate::fonts::mono_font())
                                    .size(13),
                            );
                        }
                        if !c.subject.is_empty() {
                            content = content.push(
                                text(format!("  {}", c.subject))
                                    .font(crate::fonts::mono_font())
                                    .size(13),
                            );
                        }
                    }
                    None => {
                        content = content.push(
                            row![
                                text("Commit: (none)").font(crate::fonts::mono_font()).size(13),
                                text(tr(self.lang, TextKey::SubmoduleNoPointerChange))
                                    .size(12)
                                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextMuted)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                        );
                    }
                }
            }

            // 比較先が Working Tree の場合のみ、サブモジュール内の dirty 件数バッジを表示
            if self.req.right_rev == WORKING_TREE_REV
                && (data.wt_counts.modified_count > 0 || data.wt_counts.untracked_count > 0)
            {
                let badge_text = format_wt_badge_text(data.wt_counts);
                let wt_badge = badge_container(
                    row![
                        text(icons::WARNING.to_string())
                            .font(ICON_FONT)
                            .size(12)
                            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                        text(badge_text)
                            .size(12)
                            .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge)),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([2, 8]);

                content = content.push(Space::new().height(4));
                content = content.push(
                    row![text("Working Tree:").size(13), wt_badge]
                        .spacing(8)
                        .align_y(Alignment::Center),
                );
            }

            scrollable(content)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            Space::new().width(Length::Fill).height(Length::Fill).into()
        };

        let is_initialized = self.data.as_ref().is_some_and(|d| d.is_initialized);

        let mut changes_btn = button(
            row![
                text(icons::DIFF.to_string()).font(ICON_FONT).size(13),
                text(tr(self.lang, TextKey::SubmoduleChangesButton)).size(13),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 12]);

        let mut logs_btn = button(
            row![
                text(icons::LOG.to_string()).font(ICON_FONT).size(13),
                text(tr(self.lang, TextKey::SubmoduleLogsButton)).size(13),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([5, 12]);

        if is_initialized {
            changes_btn = changes_btn.on_press(Message::OpenChanges);
            logs_btn = logs_btn.on_press(Message::OpenLogs);
        }

        let close_btn = button(text(tr(self.lang, TextKey::CloseButton)).size(13))
            .padding([5, 12])
            .on_press(Message::Close);

        let footer = container(
            row![
                changes_btn,
                logs_btn,
                space::horizontal(),
                close_btn,
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill);

        column![
            header,
            body,
            rule::horizontal(1),
            footer,
        ]
        .spacing(10)
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

/// Submodule Diff 専用ビューアを起動します。
pub fn run_submodule_diff_view(req: SubmoduleDiffRequest) {
    let _ = iced::application(
        move || SubmoduleDiffViewApp::new(req.clone()),
        SubmoduleDiffViewApp::update,
        SubmoduleDiffViewApp::view,
    )
    .title(|state: &SubmoduleDiffViewApp| {
        format!("CrustGit - Submodule Diff ({})", state.req.path)
    })
    .subscription(SubmoduleDiffViewApp::subscription)
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &SubmoduleDiffViewApp| t.clone()
    })
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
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

/// アイコンフォントのみのクリップボードコピーボタンを生成します。
fn copy_icon_button<'a>(value: String) -> Element<'a, Message> {
    button(
        text(icons::CONTENT_COPY.to_string())
            .font(ICON_FONT)
            .size(12),
    )
    .padding([2, 6])
    .style(button::text)
    .on_press(Message::CopyText(value))
    .into()
}

/// パネル横幅いっぱいの背景色付き帯としてテキストを描画します。
fn render_full_width_band<'a>(bg: Color, fg: Color, content: String) -> Element<'a, Message> {
    container(text(content).font(crate::fonts::mono_font()).size(13).color(fg))
        .width(Length::Fill)
        .padding([4, 8])
        .style(move |_theme| container::Style {
            background: Some(Background::Color(bg)),
            border: Border {
                radius: 2.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}



/// 未初期化（またはディレクトリ不在）の警告バナーを表示すべきか判定します。
///
/// 削除されたサブモジュール（`left_commit` があり `right_commit` が `None`）では
/// ディレクトリ不在が正常な状態であるため、警告バナーを表示しません。
fn should_show_uninitialized_banner(data: &SubmoduleDiffData) -> bool {
    let is_deleted = data.left_commit.is_some() && data.right_commit.is_none();
    !data.is_initialized && !is_deleted
}

/// 日時と更新ユーザーを結合したメタ情報行を整形します。
fn format_meta_line(date: &str, author: &str) -> String {
    match (date.is_empty(), author.is_empty()) {
        (false, false) => format!("{date}  {author}"),
        (false, true) => date.to_string(),
        (true, false) => author.to_string(),
        (true, true) => String::new(),
    }
}

/// 接頭辞（`"-"` / `"+"`）付きのコミット表示（フルハッシュ / 日時＋更新ユーザー / 1行目メッセージの3行構成）を整形します。
fn format_commit_lines(prefix: &str, info: Option<&SubmoduleCommitInfo>) -> String {
    let Some(c) = info else {
        return format!("{prefix} (none)");
    };
    let mut lines = vec![format!("{prefix} {}", c.full_hash)];
    let meta = format_meta_line(&c.date, &c.author);
    if !meta.is_empty() {
        lines.push(format!("  {meta}"));
    }
    if !c.subject.is_empty() {
        lines.push(format!("  {}", c.subject));
    }
    lines.join("\n")
}

/// Working Tree の dirty 件数バッジ文字列を組み立てます。
pub fn format_wt_badge_text(counts: WorkingTreeCounts) -> String {
    match (counts.modified_count > 0, counts.untracked_count > 0) {
        (true, true) => format!(
            "Modified: {} / Untracked: {}",
            counts.modified_count, counts.untracked_count
        ),
        (true, false) => format!("Modified: {}", counts.modified_count),
        (false, true) => format!("Untracked: {}", counts.untracked_count),
        (false, false) => String::new(),
    }
}

/// `git -C <submod> status --porcelain` の出力から追跡変更件数と未追跡ファイル件数を集計します。
pub fn parse_porcelain_counts(stdout: &str) -> WorkingTreeCounts {
    let mut counts = WorkingTreeCounts::default();
    for line in stdout.lines() {
        if line.len() < 2 {
            continue;
        }
        if line.starts_with("??") {
            counts.untracked_count += 1;
        } else {
            counts.modified_count += 1;
        }
    }
    counts
}

/// バックグラウンドスレッドで Submodule Diff データを取得します。
fn load_submodule_diff_data(req: &SubmoduleDiffRequest) -> SubmoduleDiffData {
    let submod_dir = req.working_dir.join(&req.path);
    let is_initialized = submod_dir.is_dir() && submod_dir.join(".git").exists();

    let left_hash = resolve_gitlink_hash(&req.working_dir, &submod_dir, &req.path, &req.left_rev);
    let right_hash =
        resolve_gitlink_hash(&req.working_dir, &submod_dir, &req.path, &req.right_rev);

    let left_commit = left_hash.map(|h| fetch_commit_info(&submod_dir, is_initialized, h));
    let right_commit = right_hash.map(|h| fetch_commit_info(&submod_dir, is_initialized, h));

    let wt_counts = if is_initialized && req.right_rev == WORKING_TREE_REV {
        fetch_working_tree_counts(&submod_dir)
    } else {
        WorkingTreeCounts::default()
    };

    SubmoduleDiffData {
        is_initialized,
        left_commit,
        right_commit,
        wt_counts,
    }
}

/// 指定リビジョンにおけるサブモジュールの参照コミットハッシュを解決します。
fn resolve_gitlink_hash(
    repo_dir: &Path,
    submod_dir: &Path,
    path: &str,
    rev: &str,
) -> Option<String> {
    // 空リビジョンや空ツリーは参照コミットなしとして扱う
    if rev.is_empty() || rev == EMPTY_TREE_HASH {
        return None;
    }
    // Working Tree はサブモジュール自身の HEAD を参照
    if rev == WORKING_TREE_REV {
        if !submod_dir.is_dir() || !submod_dir.join(".git").exists() {
            return None;
        }
        let out = GitRepo::new(submod_dir).command(false)
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let hash = decode_git_output(&out.stdout).trim().to_string();
        return (!hash.is_empty()).then_some(hash);
    }
    // ステージ領域（インデックス）は親リポジトリの ls-files から取得
    if rev == ":0" {
        let out = GitRepo::new(repo_dir).command(false)
            .args(["ls-files", "-s", "--", path])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = decode_git_output(&out.stdout);
        return parse_ls_files_hash(&text);
    }
    // その他のリビジョンは親リポジトリの ls-tree から取得
    let out = GitRepo::new(repo_dir).command(false)
        .args(["ls-tree", rev, "--", path])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = decode_git_output(&out.stdout);
    parse_ls_tree_hash(&text)
}

/// `git ls-files -s` の出力から gitlink のコミットハッシュを抽出します。
fn parse_ls_files_hash(stdout: &str) -> Option<String> {
    // 例: "160000 <hash> 0\t<path>"
    let line = stdout.lines().next()?.trim();
    let mut parts = line.split_whitespace();
    let _mode = parts.next()?;
    let hash = parts.next()?;
    Some(hash.to_string())
}

/// `git ls-tree` の出力から gitlink のコミットハッシュを抽出します。
fn parse_ls_tree_hash(stdout: &str) -> Option<String> {
    // 例: "160000 commit <hash>\t<path>"
    let line = stdout.lines().next()?.trim();
    let mut parts = line.split_whitespace();
    let _mode = parts.next()?;
    let _kind = parts.next()?;
    let hash = parts.next()?;
    Some(hash.to_string())
}

/// ハッシュ値から表示用のコミット情報（短縮ハッシュ・更新ユーザー・日時・1行目メッセージ）を取得します。
fn fetch_commit_info(
    submod_dir: &Path,
    is_initialized: bool,
    full_hash: String,
) -> SubmoduleCommitInfo {
    let short_hash: String = full_hash.chars().take(7).collect();
    let (author, date, subject) = if is_initialized {
        GitRepo::new(submod_dir).command(false)
            .args([
                "log",
                "-1",
                "--date=format:%Y/%m/%d %H:%M:%S",
                "--format=%an%x00%ad%x00%s",
                &full_hash,
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| parse_commit_log_output(&decode_git_output(&o.stdout)))
            .unwrap_or_default()
    } else {
        (String::new(), String::new(), String::new())
    };
    SubmoduleCommitInfo {
        full_hash,
        short_hash,
        author,
        date,
        subject,
    }
}

/// `git log -1 --format=%an%x00%ad%x00%s` の出力を `(author, date, subject)` に分解します。
fn parse_commit_log_output(stdout: &str) -> (String, String, String) {
    let trimmed = stdout.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed.splitn(3, '\0');
    let author = crate::git::output::sanitize_display_text(parts.next().unwrap_or("").trim())
        .replace('\n', " ");
    let date = parts.next().unwrap_or("").trim().to_string();
    let subject = crate::git::output::sanitize_display_text(parts.next().unwrap_or("").trim())
        .replace('\n', " ");
    (author, date, subject)
}

/// サブモジュール内の Working Tree 変更件数（Modified / Untracked）を取得します。
fn fetch_working_tree_counts(submod_dir: &Path) -> WorkingTreeCounts {
    let Ok(out) = GitRepo::new(submod_dir).command(false)
        .args(["--no-optional-locks", "status", "--porcelain"])
        .output()
    else {
        return WorkingTreeCounts::default();
    };
    if !out.status.success() {
        return WorkingTreeCounts::default();
    }
    parse_porcelain_counts(&decode_git_output(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// サブモジュールコミット差分の表示フォーマット（変更あり / None / 未初期化）と `git log` 出力パースを検証する。
    #[test]
    fn test_pointer_changed_and_unchanged_formatting() {
        let left = SubmoduleCommitInfo {
            full_hash: "a1b2c3d4e5f60000000000000000000000000000".to_string(),
            short_hash: "a1b2c3d".to_string(),
            author: "Alice".to_string(),
            date: "2026/12/01 10:15:30".to_string(),
            subject: "Fix bug".to_string(),
        };
        let right = SubmoduleCommitInfo {
            full_hash: "e4f5g6h7i8j90000000000000000000000000000".to_string(),
            short_hash: "e4f5g6h".to_string(),
            author: "Bob".to_string(),
            date: "2026/12/07 14:30:05".to_string(),
            subject: "Add feature".to_string(),
        };

        // 変更前(-)・変更後(+)・存在しない(None)それぞれのフォーマット確認
        assert_ne!(left.full_hash, right.full_hash);
        assert_eq!(
            format_commit_lines("-", Some(&left)),
            "- a1b2c3d4e5f60000000000000000000000000000\n  2026/12/01 10:15:30  Alice\n  Fix bug"
        );
        assert_eq!(
            format_commit_lines("+", Some(&right)),
            "+ e4f5g6h7i8j90000000000000000000000000000\n  2026/12/07 14:30:05  Bob\n  Add feature"
        );
        assert_eq!(format_commit_lines("-", None), "- (none)");

        // 未初期化時などメタ情報・件名が空の場合
        let uninit = SubmoduleCommitInfo {
            full_hash: left.full_hash.clone(),
            short_hash: left.short_hash.clone(),
            author: String::new(),
            date: String::new(),
            subject: String::new(),
        };
        assert_eq!(
            format_commit_lines("-", Some(&uninit)),
            "- a1b2c3d4e5f60000000000000000000000000000"
        );

        // git log 出力パース確認（タブは4スペースに展開される）
        assert_eq!(
            parse_commit_log_output("Alice\x002026/12/01 10:15:30\0feat:\tinitial\n"),
            (
                "Alice".to_string(),
                "2026/12/01 10:15:30".to_string(),
                "feat:    initial".to_string()
            )
        );
    }

    /// サブモジュールの `git status --porcelain` 出力から変更件数・未追跡件数とバッジ文言が正しく生成されることを検証する。
    #[test]
    fn test_working_tree_dirty_counts() {
        // 変更・未追跡の両方がある場合
        let porcelain = " M src/lib.rs\nM  Cargo.toml\n?? temp.txt\n?? dir/\n";
        let counts = parse_porcelain_counts(porcelain);
        assert_eq!(counts.modified_count, 2);
        assert_eq!(counts.untracked_count, 2);
        assert_eq!(
            format_wt_badge_text(counts),
            "Modified: 2 / Untracked: 2"
        );

        // 変更のみの場合
        let only_mod = parse_porcelain_counts(" M src/lib.rs\n");
        assert_eq!(format_wt_badge_text(only_mod), "Modified: 1");

        // 未追跡のみの場合
        let only_untracked = parse_porcelain_counts("?? new.txt\n");
        assert_eq!(format_wt_badge_text(only_untracked), "Untracked: 1");

        // クリーンな場合は空文字
        let clean = parse_porcelain_counts("");
        assert_eq!(format_wt_badge_text(clean), "");
    }

    /// サブモジュールの初期化状態・追加/削除/更新に応じた未初期化バナーの表示条件を検証する。
    #[test]
    fn test_should_show_uninitialized_banner() {
        let make_commit = |hash: &str| SubmoduleCommitInfo {
            full_hash: hash.to_string(),
            short_hash: hash.chars().take(7).collect(),
            author: String::new(),
            date: String::new(),
            subject: String::new(),
        };

        // 削除されたサブモジュール（left のみ存在・right が None）は未初期化バナーを抑止
        let deleted = SubmoduleDiffData {
            is_initialized: false,
            left_commit: Some(make_commit("a1b2c3d4")),
            right_commit: None,
            wt_counts: WorkingTreeCounts::default(),
        };
        assert!(!should_show_uninitialized_banner(&deleted));

        // 未初期化で追加されたサブモジュール（left が None・right のみ存在）は表示
        let added_uninit = SubmoduleDiffData {
            is_initialized: false,
            left_commit: None,
            right_commit: Some(make_commit("e4f5g6h7")),
            wt_counts: WorkingTreeCounts::default(),
        };
        assert!(should_show_uninitialized_banner(&added_uninit));

        // 未初期化でポインタ更新されたサブモジュール（両方存在）は表示
        let modified_uninit = SubmoduleDiffData {
            is_initialized: false,
            left_commit: Some(make_commit("a1b2c3d4")),
            right_commit: Some(make_commit("e4f5g6h7")),
            wt_counts: WorkingTreeCounts::default(),
        };
        assert!(should_show_uninitialized_banner(&modified_uninit));

        // 初期化済みなら常に非表示
        let initialized = SubmoduleDiffData {
            is_initialized: true,
            left_commit: Some(make_commit("a1b2c3d4")),
            right_commit: Some(make_commit("e4f5g6h7")),
            wt_counts: WorkingTreeCounts::default(),
        };
        assert!(!should_show_uninitialized_banner(&initialized));
    }
}
