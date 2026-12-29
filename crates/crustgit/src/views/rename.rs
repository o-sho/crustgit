//! 単一ファイル/フォルダのリネームダイアログビュー。
//!
//! エクスプローラーの右クリックメニュー `Rename...` から起動され、
//! 追跡済みアイテムは `git mv -f`、未追跡アイテムは `std::fs::rename` でリネームします。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use iced::keyboard::{self, Key};
use iced::widget::{
    Id, button, column, container, operation, row, rule, space, text, text_input, tooltip,
};
use iced::{Alignment, Element, Length, Subscription, Task};

use crate::fonts::{ICON_FONT, icons};
use crate::git::command::strip_unc_prefix;
use crate::git::repo::GitRepo;
use crate::i18n::{TextKey, tr};
use crate::views::badge_container;

/// Rename ダイアログのデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 480.0;
/// Rename ダイアログのデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 180.0;
/// Rename ダイアログの最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 380.0;
/// Rename ダイアログの最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 180.0;
/// `From:` 表示で省略を開始する最大文字数。
const MAX_DISPLAY_PATH_CHARS: usize = 56;

/// リネームダイアログのメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// 新しいパスの入力変更。
    NewPathChanged(String),
    /// リネーム実行。
    Execute,
    /// 上書き確認ダイアログで上書きを確定。
    ConfirmOverwrite,
    /// 上書き確認ダイアログをキャンセル。
    CancelOverwrite,
    /// 非同期リネーム処理が完了。
    RenameFinished(Result<(), String>),
    /// ダイアログをキャンセルして閉じる。
    Cancel,
}

/// リネームダイアログビュー構造体。
pub struct RenameView {
    /// リポジトリのルート作業ディレクトリ（`\\?\` プレフィックス除去済み）。
    working_dir: PathBuf,
    /// リネーム元のリポジトリ相対パス（スラッシュ区切り）。
    old_rel_path: String,
    /// ユーザーが編集中の新しい相対パス。
    new_path: String,
    /// テキストボックスの ID（起動時自動フォーカス用）。
    input_id: Id,
    /// リネーム失敗時のエラーメッセージ。
    error_msg: Option<String>,
    /// 移動先に既存ファイルが存在する場合の上書き確認対象パス。
    confirm_overwrite_target: Option<String>,
    /// 非同期リネーム実行中フラグ（二重実行防止）。
    is_busy: bool,
    /// UI 表示言語（`AppSettings` から読み込み）。
    lang: crate::i18n::Lang,
}

impl RenameView {
    /// 作業ディレクトリと対象パスから相対パスを解決し、新しい `RenameView` を生成します。
    pub fn new(working_dir: PathBuf, anchor_path: PathBuf) -> Self {
        // UNC 拡張プレフィックス（\\?\）を除去してから相対パスを算出する
        let clean_wd = strip_unc_prefix(&working_dir);
        let clean_anchor = strip_unc_prefix(&anchor_path);
        let rel = clean_anchor
            .strip_prefix(&clean_wd)
            .ok()
            .and_then(|p| p.to_str())
            .map(|s| s.replace('\\', "/"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                clean_anchor
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });

        Self {
            working_dir: clean_wd,
            new_path: rel.clone(),
            old_rel_path: rel,
            input_id: Id::unique(),
            error_msg: None,
            confirm_overwrite_target: None,
            is_busy: false,
            lang: crate::settings::AppSettings::load().language,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::NewPathChanged(val) => {
                if !self.is_busy {
                    self.new_path = val;
                    self.error_msg = None;
                    self.confirm_overwrite_target = None;
                }
                Task::none()
            }
            Message::Execute => self.execute_rename(false),
            Message::ConfirmOverwrite => self.execute_rename(true),
            Message::CancelOverwrite => {
                self.confirm_overwrite_target = None;
                Task::none()
            }
            Message::RenameFinished(res) => {
                self.is_busy = false;
                match res {
                    Ok(()) => iced::window::latest().and_then(iced::window::close),
                    Err(e) => {
                        self.error_msg = Some(e);
                        Task::none()
                    }
                }
            }
            Message::Cancel => {
                if self.is_busy {
                    Task::none()
                } else if self.confirm_overwrite_target.is_some() {
                    self.confirm_overwrite_target = None;
                    Task::none()
                } else {
                    iced::window::latest().and_then(iced::window::close)
                }
            }
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed {
                key: Key::Named(keyboard::key::Named::Escape),
                ..
            } => Some(Message::Cancel),
            _ => None,
        })
    }

    /// リネーム前の同期バリデーションを行います。
    /// - 変更不要（空または同一パス）なら `Ok(None)`
    /// - 実行可能なら `Ok(Some((target, is_case_rename)))`
    /// - エラーまたは上書き確認待ちなら `Err(())`
    fn validate_rename_target(
        &mut self,
        confirmed_overwrite: bool,
    ) -> Result<Option<(String, bool)>, ()> {
        let target = self.new_path.trim().replace('\\', "/");
        if target.is_empty() || target == self.old_rel_path {
            return Ok(None);
        }

        if crate::temp_files::validate_safe_rel_path(&target).is_err() {
            self.error_msg = Some(tr(self.lang, TextKey::RenameTargetOutsideRepo).to_string());
            return Err(());
        }

        let dest_abs = self.working_dir.join(&target);
        if !is_within_working_dir(&self.working_dir, &dest_abs) {
            self.error_msg = Some(tr(self.lang, TextKey::RenameTargetOutsideRepo).to_string());
            return Err(());
        }
        let is_case_rename = target.to_lowercase() == self.old_rel_path.to_lowercase();
        if !is_case_rename && dest_abs.is_dir() {
            self.error_msg = Some(crate::i18n::tr_rename_dest_is_dir(self.lang, &target));
            return Err(());
        }
        if !confirmed_overwrite && !is_case_rename && dest_abs.exists() {
            self.confirm_overwrite_target = Some(target);
            return Err(());
        }
        self.confirm_overwrite_target = None;
        Ok(Some((target, is_case_rename)))
    }

    /// 入力された新しいパスへリネームを非同期実行し、完了時にウィンドウを閉じます。
    fn execute_rename(&mut self, confirmed_overwrite: bool) -> Task<Message> {
        if self.is_busy {
            return Task::none();
        }
        match self.validate_rename_target(confirmed_overwrite) {
            Ok(None) => iced::window::latest().and_then(iced::window::close),
            Err(()) => Task::none(),
            Ok(Some((target, is_case_rename))) => {
                self.is_busy = true;
                self.error_msg = None;
                let wd = self.working_dir.clone();
                let old_rel = self.old_rel_path.clone();
                Task::perform(
                    async move { perform_rename_sync(&wd, &old_rel, &target, is_case_rename) },
                    Message::RenameFinished,
                )
            }
        }
    }

    /// リネームの検証と実処理を同期実行します（テスト用）。ウィンドウを閉じるべき場合は `true` を返します。
    #[cfg(test)]
    fn execute_rename_inner(&mut self, confirmed_overwrite: bool) -> bool {
        match self.validate_rename_target(confirmed_overwrite) {
            Ok(None) => true,
            Err(()) => false,
            Ok(Some((target, is_case_rename))) => {
                match perform_rename_sync(
                    &self.working_dir,
                    &self.old_rel_path,
                    &target,
                    is_case_rename,
                ) {
                    Ok(()) => true,
                    Err(e) => {
                        self.error_msg = Some(e);
                        false
                    }
                }
            }
        }
    }
    fn view(&self) -> Element<'_, Message> {
        let display_old_path = truncate_middle(&self.old_rel_path, MAX_DISPLAY_PATH_CHARS);
        let mut content = column![
            text(format!("From: {display_old_path}")).size(13),
            row![
                text("To:").size(13),
                tooltip(
                    text(icons::HELP.to_string())
                        .font(ICON_FONT)
                        .size(14)
                        .color(crate::theme::color(
                            crate::theme::current_resolved_theme(),
                            crate::theme::ColorKey::TextMuted
                        )),
                    container(text(tr(self.lang, TextKey::RenamePathTooltip)).size(12))
                        .padding([6, 8])
                        .style(container::rounded_box),
                    tooltip::Position::Bottom,
                ),
                text_input("", &self.new_path)
                    .id(self.input_id.clone())
                    .on_input(Message::NewPathChanged)
                    .on_submit(Message::Execute)
                    .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10);

        if let Some(err) = &self.error_msg {
            let t = crate::theme::current_resolved_theme();
            content = content.push(
                badge_container(
                    text(err)
                        .size(12)
                        .color(crate::theme::color(t, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(t, crate::theme::ColorKey::BadgeErrorBg),
                )
                .width(Length::Fill),
            );
        }

        if let Some(target_path) = &self.confirm_overwrite_target {
            let t = crate::theme::current_resolved_theme();
            let prompt =
                tr(self.lang, TextKey::ConfirmOverwritePrompt).replace("{path}", target_path);
            content = content.push(
                badge_container(
                    text(prompt)
                        .size(12)
                        .color(crate::theme::color(t, crate::theme::ColorKey::TextOnBadge)),
                    crate::theme::color(t, crate::theme::ColorKey::BadgeWarningBg),
                )
                .width(Length::Fill),
            );
        }

        let footer = if self.confirm_overwrite_target.is_some() {
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::OverwriteButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::ConfirmOverwrite),
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::CancelOverwrite),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        } else {
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::RenameButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::Execute),
                button(text(tr(self.lang, TextKey::CancelButton)).size(13))
                    .padding([6, 14])
                    .on_press(Message::Cancel),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        };

        container(
            column![content, space::vertical(), rule::horizontal(1), footer,]
                .spacing(10)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .padding(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

/// 長いパス文字列の中央を `...` で省略します。
fn truncate_middle(s: &str, max_chars: usize) -> String {
    let char_count = s.chars().count();
    if char_count <= max_chars || max_chars <= 5 {
        return s.to_string();
    }
    let head_len = (max_chars - 3) / 2;
    let tail_len = max_chars - 3 - head_len;
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s
        .chars()
        .rev()
        .take(tail_len)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{head}...{tail}")
}

/// 指定ディレクトリ内で既存ファイルと衝突しない一時退避パスを生成します。
fn find_unique_temp_rename_path_in(dir: &Path, pid: u32) -> PathBuf {
    let base = format!(".crustgit_tmp_rename_{pid}");
    let candidate = dir.join(&base);
    if !candidate.exists() {
        return candidate;
    }
    let mut seq = 1u32;
    loop {
        let candidate = dir.join(format!("{base}_{seq}"));
        if !candidate.exists() {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

/// 大文字・小文字のみのリネーム時に既存ファイルと衝突しない一時退避パスを生成します。
fn find_unique_temp_rename_path(src_abs: &Path, pid: u32) -> PathBuf {
    let dir = src_abs.parent().unwrap_or_else(|| Path::new(""));
    find_unique_temp_rename_path_in(dir, pid)
}

/// スラッシュ区切り相対パスの親ディレクトリ部分を返します（ルート直下は空文字列）。
fn rel_parent(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

/// 親ディレクトリを `working_dir` 手前まで再帰的に作成し、新規作成したディレクトリ一覧を返します。
fn create_missing_parent_dirs(working_dir: &Path, dest_abs: &Path) -> Result<Vec<PathBuf>, String> {
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = dest_abs.parent()
        && !parent.exists()
    {
        let mut cur = Some(parent);
        while let Some(dir) = cur {
            if dir.exists() || dir == working_dir {
                break;
            }
            created_dirs.push(dir.to_path_buf());
            cur = dir.parent();
        }
        if let Err(e) = std::fs::create_dir_all(parent) {
            return Err(format!("Failed to create parent directory: {e}"));
        }
    }
    Ok(created_dirs)
}

/// 移動先の最も近い既存祖先ディレクトリを `canonicalize` し、
/// シンボリックリンク経由で `working_dir` 外へ出ないことを検証します。
/// `canonicalize` が利用できない環境・ケースでは安全側（`true`）にフォールバックします。
fn is_within_working_dir(working_dir: &Path, dest_abs: &Path) -> bool {
    let Ok(canon_wd) = std::fs::canonicalize(working_dir) else {
        return true;
    };
    let mut probe = dest_abs.parent();
    while let Some(dir) = probe {
        if let Ok(canon_dir) = std::fs::canonicalize(dir) {
            return canon_dir.starts_with(&canon_wd);
        }
        if dir == working_dir {
            break;
        }
        probe = dir.parent();
    }
    true
}

/// 親ディレクトリ部分の大文字・小文字変更を伴う未追跡アイテムの 2 段階リネームを実行します。
/// 一時退避先を `working_dir` 直下に取ることで、空になった元の親ディレクトリを削除してから
/// 新しい大文字・小文字の親ディレクトリを作成し、失敗時はロールバックを試みます。
fn rename_untracked_with_parent_case_change(
    working_dir: &Path,
    src_abs: &Path,
    dest_abs: &Path,
) -> Result<(), String> {
    let tmp_abs = find_unique_temp_rename_path_in(working_dir, std::process::id());
    std::fs::rename(src_abs, &tmp_abs).map_err(|e| format!("Failed to rename: {e}"))?;

    // 空になった元の親ディレクトリを下から順に削除する（他ファイルがある階層はそのまま残る）
    let mut removed_old_dirs: Vec<PathBuf> = Vec::new();
    let mut cur = src_abs.parent();
    while let Some(dir) = cur {
        if dir == working_dir {
            break;
        }
        match std::fs::remove_dir(dir) {
            Ok(()) => {
                removed_old_dirs.push(dir.to_path_buf());
                cur = dir.parent();
            }
            Err(_) => break,
        }
    }

    let created_dirs = match create_missing_parent_dirs(working_dir, dest_abs) {
        Ok(dirs) => dirs,
        Err(e) => {
            for dir in removed_old_dirs.iter().rev() {
                let _ = std::fs::create_dir(dir);
            }
            let _ = std::fs::rename(&tmp_abs, src_abs);
            return Err(e);
        }
    };

    match std::fs::rename(&tmp_abs, dest_abs) {
        Ok(()) => Ok(()),
        Err(e) => {
            for dir in created_dirs {
                let _ = std::fs::remove_dir(&dir);
            }
            for dir in removed_old_dirs.iter().rev() {
                let _ = std::fs::create_dir(dir);
            }
            let _ = std::fs::rename(&tmp_abs, src_abs);
            Err(format!("Failed to rename: {e}"))
        }
    }
}

/// 検証済みのリネーム処理（親ディレクトリ作成・`git mv` または `std::fs::rename`）を実行します。
fn perform_rename_sync(
    working_dir: &Path,
    old_rel_path: &str,
    target: &str,
    is_case_rename: bool,
) -> Result<(), String> {
    let dest_abs = working_dir.join(target);
    let is_parent_case_rename = is_case_rename && rel_parent(old_rel_path) != rel_parent(target);
    let tracked = is_path_tracked(working_dir, old_rel_path);

    if !tracked && is_parent_case_rename {
        let src_abs = working_dir.join(old_rel_path);
        return rename_untracked_with_parent_case_change(working_dir, &src_abs, &dest_abs);
    }

    let created_dirs = create_missing_parent_dirs(working_dir, &dest_abs)?;

    let result = if tracked {
        let mut cmd = GitRepo::new(working_dir).command(false);
        cmd.args(["mv", "-f", "--", old_rel_path, target])
            .stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(crate::git::output::format_git_command_error(&out, "git mv")),
            Err(e) => Err(format!("Failed to run git mv: {e}")),
        }
    } else {
        let src_abs = working_dir.join(old_rel_path);
        if is_case_rename {
            let tmp_abs = find_unique_temp_rename_path(&src_abs, std::process::id());
            match std::fs::rename(&src_abs, &tmp_abs) {
                Ok(()) => match std::fs::rename(&tmp_abs, &dest_abs) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        let _ = std::fs::rename(&tmp_abs, &src_abs);
                        Err(format!("Failed to rename: {e}"))
                    }
                },
                Err(e) => Err(format!("Failed to rename: {e}")),
            }
        } else {
            std::fs::rename(&src_abs, &dest_abs).map_err(|e| format!("Failed to rename: {e}"))
        }
    };

    if result.is_err() {
        for dir in created_dirs {
            let _ = std::fs::remove_dir(&dir);
        }
    }
    result
}

/// 指定パスが Git のインデックスで追跡されているかを `git ls-files --error-unmatch` で判定します。
fn is_path_tracked(working_dir: &Path, rel_path: &str) -> bool {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["ls-files", "--error-unmatch", "--", rel_path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

/// リネームダイアログを `iced` アプリケーションとして起動します。
pub fn run_rename_view(working_dir: PathBuf, anchor_path: PathBuf) {
    crate::app_runner::run_app_with_subscription(
        "CrustGit - Rename / Move",
        crate::app_runner::WindowConfig::new(iced::Size::new(
            DEFAULT_WINDOW_WIDTH,
            DEFAULT_WINDOW_HEIGHT,
        ))
        .min_size(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        move || {
            let view = RenameView::new(working_dir.clone(), anchor_path.clone());
            let focus_task = operation::focus(view.input_id.clone());
            (view, focus_task)
        },
        RenameView::update,
        RenameView::view,
        RenameView::subscription,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestTempDir;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = GitRepo::new(dir)
            .command(false)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("failed to execute git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// 文字列の中央省略（ASCII・マルチバイト文字・省略不要な短い文字列）が文字数境界で正しく行われることを検証する。
    #[test]
    fn test_truncate_middle() {
        // 省略不要な長さ（以下・一致）はそのまま返す
        assert_eq!(truncate_middle("short.txt", 20), "short.txt");
        assert_eq!(truncate_middle("exact_len", 9), "exact_len");
        assert_eq!(truncate_middle("abcdef", 5), "abcdef");

        // ASCII 文字列の中央省略
        let ascii = "abcdefghijklmnopqrstuvwxyz";
        let truncated = truncate_middle(ascii, 10);
        assert_eq!(truncated.chars().count(), 10);
        assert_eq!(truncated, "abc...wxyz");

        // マルチバイト文字列（日本語）の中央省略
        let jp = "あいうえおかきくけこさしすせそ";
        let truncated_jp = truncate_middle(jp, 9);
        assert_eq!(truncated_jp.chars().count(), 9);
        assert_eq!(truncated_jp, "あいう...すせそ");
    }

    /// パストラバーサル（`../`）や絶対パスへのリネームが拒否され、元ファイルが残ることを検証する。
    #[test]
    fn test_execute_rename_rejects_path_traversal_and_absolute_paths() {
        let dir = TestTempDir::new("crustgit_rename_traversal");
        let src = dir.join("foo.txt");
        std::fs::write(&src, "hello").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src.clone());

        let mut bad_paths = vec!["../outside.txt", "/etc/passwd", "foo\0.txt", "a//b"];
        if cfg!(windows) {
            bad_paths.push(r"C:\outside.txt");
        }

        for bad in bad_paths {
            let _ = view.update(Message::NewPathChanged(bad.to_string()));
            assert!(!view.execute_rename_inner(false), "should reject {bad}");
            assert!(view.error_msg.is_some(), "expected error_msg for {bad}");
            assert!(src.exists(), "source file should still exist for {bad}");
        }
    }

    /// 既存ディレクトリと同名へのリネームがエラーとなり、上書き確認に進まないことを検証する。
    #[test]
    fn test_execute_rename_rejects_existing_directory() {
        let dir = TestTempDir::new("crustgit_rename_dir_collision");
        let src = dir.join("foo.txt");
        let target_dir = dir.join("existing_dir");
        std::fs::write(&src, "hello").unwrap();
        std::fs::create_dir(&target_dir).unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src.clone());
        let _ = view.update(Message::NewPathChanged("existing_dir".to_string()));

        assert!(!view.execute_rename_inner(false));
        assert!(view.error_msg.is_some());
        assert!(view.confirm_overwrite_target.is_none());
        assert!(src.exists());
    }

    /// 既存ファイルへのリネーム時に、確認待ち → キャンセル → 再実行 → 上書き確定の一連のフローを検証する。
    #[test]
    fn test_execute_rename_overwrite_confirmation_flow() {
        let dir = TestTempDir::new("crustgit_rename_overwrite");
        let src = dir.join("src.txt");
        let dst = dir.join("dst.txt");
        std::fs::write(&src, "new content").unwrap();
        std::fs::write(&dst, "old content").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src.clone());
        let _ = view.update(Message::NewPathChanged("dst.txt".to_string()));

        // 初回 Execute で上書き確認状態になる
        let _ = view.update(Message::Execute);
        assert_eq!(view.confirm_overwrite_target.as_deref(), Some("dst.txt"));
        assert!(src.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "old content");

        // CancelOverwrite でキャンセルされる
        let _ = view.update(Message::CancelOverwrite);
        assert!(view.confirm_overwrite_target.is_none());
        assert!(src.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "old content");

        // 再度 Execute → ConfirmOverwrite で上書き完了
        let _ = view.update(Message::Execute);
        assert_eq!(view.confirm_overwrite_target.as_deref(), Some("dst.txt"));
        assert!(view.execute_rename_inner(true));
        assert!(view.confirm_overwrite_target.is_none());
        assert!(view.error_msg.is_none());
        assert!(!src.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "new content");
    }

    /// 未追跡ファイルを存在しないサブディレクトリへ移動する際、親ディレクトリが自動作成されることを検証する。
    #[test]
    fn test_execute_rename_untracked_creates_parent_dirs() {
        let dir = TestTempDir::new("crustgit_rename_untracked_nested");
        let src = dir.join("foo.txt");
        std::fs::write(&src, "content").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src.clone());
        let _ = view.update(Message::NewPathChanged("nested/dir/bar.txt".to_string()));

        assert!(view.execute_rename_inner(false));
        assert!(view.error_msg.is_none());
        assert!(!src.exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("nested/dir/bar.txt")).unwrap(),
            "content"
        );
    }

    /// 未追跡ファイルの大文字・小文字のみの変更（`foo.txt` → `Foo.txt`）が正しくリネームされることを検証する。
    #[test]
    fn test_execute_rename_untracked_case_rename() {
        let dir = TestTempDir::new("crustgit_rename_untracked_case");
        let src = dir.join("foo.txt");
        std::fs::write(&src, "case content").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src);
        let _ = view.update(Message::NewPathChanged("Foo.txt".to_string()));

        assert!(view.execute_rename_inner(false));
        assert!(view.error_msg.is_none());

        let dst = dir.join("Foo.txt");
        assert!(dst.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "case content");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["Foo.txt".to_string()]);
    }

    /// 未追跡ファイルの親ディレクトリ名を含む大文字・小文字のみの変更（`sub/foo.txt` → `Sub/foo.txt`）が
    /// 正しくリネームされ、空になった元の親ディレクトリが残らないことを検証する。
    #[test]
    fn test_execute_rename_untracked_parent_dir_case_rename() {
        let dir = TestTempDir::new("crustgit_rename_untracked_parent_case");
        let old_dir = dir.join("sub");
        std::fs::create_dir(&old_dir).unwrap();
        let src = old_dir.join("foo.txt");
        std::fs::write(&src, "parent case content").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src);
        let _ = view.update(Message::NewPathChanged("Sub/foo.txt".to_string()));

        assert!(view.execute_rename_inner(false));
        assert!(view.error_msg.is_none());

        let dst = dir.join("Sub/foo.txt");
        assert!(dst.exists());
        assert_eq!(
            std::fs::read_to_string(&dst).unwrap(),
            "parent case content"
        );
        let root_names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(root_names, vec!["Sub".to_string()]);
    }

    /// 親ディレクトリに別ファイルが存在する状態で大文字・小文字のみのリネームを行った場合でも、
    /// 別ファイルが失われず対象ファイルがリネームされることを検証する。
    #[test]
    fn test_execute_rename_untracked_parent_dir_case_rename_with_sibling() {
        let dir = TestTempDir::new("crustgit_rename_untracked_parent_case_sibling");
        let old_dir = dir.join("sub");
        std::fs::create_dir(&old_dir).unwrap();
        let src = old_dir.join("foo.txt");
        let sibling = old_dir.join("keep.txt");
        std::fs::write(&src, "moved").unwrap();
        std::fs::write(&sibling, "keep").unwrap();

        let mut view = RenameView::new(dir.to_path_buf(), src);
        let _ = view.update(Message::NewPathChanged("Sub/foo.txt".to_string()));

        assert!(view.execute_rename_inner(false));
        assert!(view.error_msg.is_none());

        let dst = dir.join("Sub/foo.txt");
        assert!(dst.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "moved");
        assert!(sibling.exists());
        assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "keep");
    }

    /// Git 追跡済みファイルのリネームが `git mv` で実行され、インデックス上の追跡パスも更新されることを検証する。
    #[test]
    fn test_execute_rename_tracked_file_with_git_mv() {
        let dir = TestTempDir::new("crustgit_rename_tracked");
        run_git(&dir, &["init"]);
        run_git(&dir, &["config", "user.name", "Test User"]);
        run_git(&dir, &["config", "user.email", "test@example.com"]);

        let src = dir.join("tracked.txt");
        std::fs::write(&src, "tracked content").unwrap();
        run_git(&dir, &["add", "tracked.txt"]);
        run_git(&dir, &["commit", "-m", "init"]);

        let mut view = RenameView::new(dir.to_path_buf(), src.clone());
        let _ = view.update(Message::NewPathChanged("sub/renamed.txt".to_string()));

        assert!(view.execute_rename_inner(false));
        assert!(view.error_msg.is_none());
        assert!(!src.exists());
        let dst = dir.join("sub/renamed.txt");
        assert!(dst.exists());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "tracked content");
        assert!(is_path_tracked(&dir, "sub/renamed.txt"));
        assert!(!is_path_tracked(&dir, "tracked.txt"));
    }

    /// 一時退避パス生成が既存ファイルと衝突した場合に連番を付与して未使用名を選ぶことを検証する。
    #[test]
    fn test_find_unique_temp_rename_path_avoids_collisions() {
        let dir = TestTempDir::new("crustgit_rename_tmp_collision");
        let src = dir.join("foo.txt");
        std::fs::write(&src, "data").unwrap();

        let pid = 12345;
        let first = find_unique_temp_rename_path(&src, pid);
        assert_eq!(first.file_name().unwrap(), ".crustgit_tmp_rename_12345");

        std::fs::write(&first, "occupied").unwrap();
        let second = find_unique_temp_rename_path(&src, pid);
        assert_eq!(second.file_name().unwrap(), ".crustgit_tmp_rename_12345_1");

        std::fs::write(&second, "occupied").unwrap();
        let third = find_unique_temp_rename_path(&src, pid);
        assert_eq!(third.file_name().unwrap(), ".crustgit_tmp_rename_12345_2");
    }

    /// `git mv` 失敗時に新規作成した親ディレクトリが残留せずクリーンアップされることを検証する。
    #[test]
    fn test_perform_rename_sync_cleans_up_created_dirs_on_git_mv_failure() {
        let dir = TestTempDir::new("crustgit_rename_cleanup_on_fail");
        run_git(&dir, &["init"]);
        run_git(&dir, &["config", "user.name", "Test User"]);
        run_git(&dir, &["config", "user.email", "test@example.com"]);

        let src = dir.join("tracked.txt");
        std::fs::write(&src, "tracked content").unwrap();
        run_git(&dir, &["add", "tracked.txt"]);
        run_git(&dir, &["commit", "-m", "init"]);

        // 追跡済みのまま作業ツリーから削除することで git mv を確実に失敗させる
        std::fs::remove_file(&src).unwrap();

        let err = perform_rename_sync(&dir, "tracked.txt", "new_dir/sub/moved.txt", false);
        assert!(err.is_err(), "expected git mv to fail for missing source");
        assert!(
            !dir.join("new_dir").exists(),
            "newly created parent directories should be cleaned up on failure"
        );
    }
}
