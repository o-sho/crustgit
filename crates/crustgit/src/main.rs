//! CrustGit メインアプリケーションエントリポイント。
//!
//! CLI 引数や環境変数をパースし、指定された LaunchMode に従って各 View (Console, Branch/Tag, Changes, Settings, About, Askpass)
//! または外部 Git GUI (Blame) を起動します。

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod cli;
mod encoding;
mod fonts;
mod git_runner;
mod i18n;
mod logger;
mod selection;
mod settings;
mod temp_files;
mod theme;
mod views;

use cli::{parse_launch_mode, Action, LaunchMode};
use iced::widget::{button, column, container, text};
use iced::{Alignment, Element, Length, Size, Task};

/// アプリケーションメイン関数。ログの初期化、CLI解析、ビューポート起動を行います。
fn main() {
    logger::init_logger();
    // SAFETY: シングルスレッドの起動直後であり他スレッドによる環境変数アクセスはない
    unsafe {
        std::env::set_var("ICED_BACKEND", "tiny-skia");
    }

    let mode = match parse_launch_mode() {
        Ok(m) => m,
        Err(e) => {
            logger::log_line("CLI_ERROR", &e);
            return;
        }
    };

    logger::log_line("START", &format!("mode={mode:?}"));

    // --internal-* モード起動時は、親プロセスから継承した CRUSTGIT_ASKPASS を除去する
    if matches!(
        mode,
        LaunchMode::InternalRewordTodo { .. }
            | LaunchMode::InternalApplyMsg { .. }
            | LaunchMode::InternalDiff { .. }
            | LaunchMode::InternalSubmoduleDiff { .. }
            | LaunchMode::InternalMerge { .. }
    ) {
        // SAFETY: シングルスレッドの起動直後であり他スレッドによる環境変数アクセスはない
        unsafe {
            std::env::remove_var("CRUSTGIT_ASKPASS");
        }
    }

    match mode {
        // 通常のアクション実行モード（シェル拡張や他画面からのディスパッチ）
        LaunchMode::Action {
            action,
            working_dir,
            anchor_path,
            target,
            exec,
            remote,
            no_recursive,
            disable,
            no_cone,
            paths,
            ..
        } => match action {
            // Changes 画面（変更ファイル管理・Stash 連携・コミット）
            Action::Changes => {
                let win = build_window_settings(
                    Size::new(
                        views::changes::DEFAULT_WINDOW_WIDTH,
                        views::changes::DEFAULT_WINDOW_HEIGHT,
                    ),
                    Some(Size::new(
                        views::changes::MIN_WINDOW_WIDTH,
                        views::changes::MIN_WINDOW_HEIGHT,
                    )),
                );
                let (app_fonts, default_font) = fonts::load_app_fonts_with_default();
                let _ = iced::application(
                    move || views::changes::ChangesApp::new(working_dir.clone()),
                    views::changes::ChangesApp::update,
                    views::changes::ChangesApp::view,
                )
                .title("CrustGit - Changes")
                .settings(iced::Settings {
                    fonts: app_fonts,
                    default_font,
                    ..Default::default()
                })
                .window(win)
                .subscription(views::changes::ChangesApp::subscription)
                .theme({
                    let t = crate::theme::current_resolved_theme().iced_theme();
                    move |_: &views::changes::ChangesApp| t.clone()
                })
                .run();
            }
            // 外部 Git GUI (`git gui blame`) 起動（文字コード自動判定付き）
            Action::Blame => {
                run_blame(&working_dir, &anchor_path);
            }
            // Console 画面（Clone / Init / Fetch / Pull / Push / Cleanup / Switch / Merge / DeleteRemoteBranch / SubmoduleUpdate）
            Action::Clone
            | Action::Init
            | Action::Fetch
            | Action::Pull
            | Action::Push
            | Action::Cleanup
            | Action::Switch
            | Action::Merge
            | Action::DeleteRemoteBranch
            | Action::SubmoduleUpdate => {
                let title = format!("CrustGit - {action:?}");
                let (app_fonts, default_font) = fonts::load_app_fonts_with_default();
                let _ = iced::application(
                    move || {
                        let mut view = views::console::ConsoleView::new(
                            action,
                            working_dir.clone(),
                            anchor_path.clone(),
                            target.clone(),
                            exec,
                        );
                        if action == Action::SubmoduleUpdate {
                            view = view.with_submodule_opts(remote, !no_recursive, paths.clone());
                        }
                        view.into_started()
                    },
                    views::console::ConsoleView::update,
                    views::console::ConsoleView::view,
                )
                .title(move |_: &views::console::ConsoleView| title.clone())
                .subscription(views::console::ConsoleView::subscription)
                .settings(iced::Settings {
                    fonts: app_fonts,
                    default_font,
                    ..Default::default()
                })
                .window(build_window_settings(
                    Size::new(720.0, 520.0),
                    Some(Size::new(500.0, 360.0)),
                ))
                .theme({
                    let t = crate::theme::current_resolved_theme().iced_theme();
                    move |_: &views::console::ConsoleView| t.clone()
                })
                .run();
            }
            Action::SparseCheckout => {
                if exec {
                    let (app_fonts, default_font) = fonts::load_app_fonts_with_default();
                    let _ = iced::application(
                        move || {
                            views::console::ConsoleView::start_sparse(
                                working_dir.clone(),
                                anchor_path.clone(),
                                disable,
                                no_cone,
                                paths.clone(),
                            )
                        },
                        views::console::ConsoleView::update,
                        views::console::ConsoleView::view,
                    )
                    .title("CrustGit - Sparse Checkout")
                    .subscription(views::console::ConsoleView::subscription)
                    .settings(iced::Settings {
                        fonts: app_fonts,
                        default_font,
                        ..Default::default()
                    })
                    .window(build_window_settings(
                        Size::new(720.0, 520.0),
                        Some(Size::new(500.0, 360.0)),
                    ))
                    .theme({
                        let t = crate::theme::current_resolved_theme().iced_theme();
                        move |_: &views::console::ConsoleView| t.clone()
                    })
                    .run();
                } else {
                    views::sparse_checkout::run_sparse_checkout_view(working_dir);
                }
            }
            Action::BranchTag => {
                views::branch_tag::run_branch_tag_view(working_dir);
            }
            Action::Submodules => {
                views::submodules::run_submodules_view(working_dir);
            }
            Action::Rename => {
                views::rename::run_rename_view(working_dir, anchor_path);
            }
            Action::Settings => {
                views::settings::run_settings_view();
            }
            Action::About => {
                views::about::run_about_view();
            }
            Action::Logs => {
                views::logs::run_logs_view(working_dir, anchor_path, None);
            }
            Action::StashManager => {
                views::stash::run_stash_manager_view(working_dir);
            }
        },
        // GIT_ASKPASS / SSH_ASKPASS 認証プロンプトモード
        LaunchMode::Askpass { prompt } => {
            if let Some(secret) = views::askpass::run_askpass_view(prompt) {
                println!("{secret}");
            } else {
                std::process::exit(1);
            }
        }
        // 内蔵簡易 Diff ビューア（別プロセス独立ウィンドウ）
        LaunchMode::InternalDiff {
            working_dir,
            path,
            old_path,
            left_rev,
            right_rev,
            left_label,
            right_label,
            remerge_diff,
        } => {
            views::diff_view::run_diff_view(views::diff_view::DiffRequest {
                working_dir,
                path,
                old_path,
                left_rev,
                right_rev,
                left_label,
                right_label,
                remerge_diff,
            });
        }
        // 内蔵 Submodule Diff 専用ビューア（別プロセス独立ウィンドウ）
        LaunchMode::InternalSubmoduleDiff {
            working_dir,
            path,
            left_rev,
            right_rev,
            left_label,
            right_label,
        } => {
            views::submodule_diff::run_submodule_diff_view(
                views::submodule_diff::SubmoduleDiffRequest {
                    working_dir,
                    path,
                    left_rev,
                    right_rev,
                    left_label,
                    right_label,
                },
            );
        }
        // 内蔵簡易 Merge ビューア（別プロセス独立ウィンドウ）
        LaunchMode::InternalMerge { working_dir, path } => {
            views::merge_view::run_merge_view(working_dir, path);
        }
        // ヘッドレス rebase todo reword 置換モード
        LaunchMode::InternalRewordTodo { todo_file } => {
            match run_internal_reword_todo(&todo_file) {
                Ok(()) => {
                    logger::log_line("REWORD_TODO", &format!("updated {}", todo_file.display()));
                    std::process::exit(0);
                }
                Err(e) => {
                    logger::log_line("REWORD_TODO_ERROR", &e);
                    std::process::exit(1);
                }
            }
        }
        // ヘッドレス コミットメッセージ適用モード
        LaunchMode::InternalApplyMsg { target_msg_file } => {
            match run_internal_apply_msg(&target_msg_file) {
                Ok(()) => {
                    logger::log_line(
                        "APPLY_MSG",
                        &format!("applied to {}", target_msg_file.display()),
                    );
                    std::process::exit(0);
                }
                Err(e) => {
                    logger::log_line("APPLY_MSG_ERROR", &e);
                    std::process::exit(1);
                }
            }
        }
    }
}

/// `common/assets/crustgit.ico` から 64x64 アイコン（PNG エントリ）を読み込み、RGBA ピクセルデータとサイズを返します。
pub fn load_app_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let ico = include_bytes!("../../common/assets/crustgit.ico");
    if ico.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    for i in 0..count {
        let entry_offset = 6 + i * 16;
        if entry_offset + 16 > ico.len() {
            break;
        }
        let w = ico[entry_offset];
        let h = ico[entry_offset + 1];
        if w == 64 && h == 64 {
            let size = u32::from_le_bytes([
                ico[entry_offset + 8],
                ico[entry_offset + 9],
                ico[entry_offset + 10],
                ico[entry_offset + 11],
            ]) as usize;
            let offset = u32::from_le_bytes([
                ico[entry_offset + 12],
                ico[entry_offset + 13],
                ico[entry_offset + 14],
                ico[entry_offset + 15],
            ]) as usize;
            if offset + size <= ico.len() {
                let png_bytes = &ico[offset..offset + size];
                let decoder = png::Decoder::new(png_bytes);
                if let Ok(mut reader) = decoder.read_info() {
                    let mut buf = vec![0; reader.output_buffer_size()];
                    if let Ok(info) = reader.next_frame(&mut buf) {
                        let rgba = buf[..info.buffer_size()].to_vec();
                        return Some((rgba, info.width, info.height));
                    }
                }
            }
        }
    }
    None
}

/// `common/assets/crustgit.ico` から 64x64 アイコン（PNG エントリ）を読み込み、`iced::window::Icon` へ変換します。
pub fn load_app_icon() -> Option<iced::window::Icon> {
    let (rgba, width, height) = load_app_icon_rgba()?;
    iced::window::icon::from_rgba(rgba, width, height).ok()
}

/// 指定した初期サイズ・最小サイズで `iced::window::Settings` を構築します。
fn build_window_settings(size: Size, min_size: Option<Size>) -> iced::window::Settings {
    iced::window::Settings {
        size,
        position: iced::window::Position::Centered,
        min_size,
        icon: load_app_icon(),
        ..Default::default()
    }
}

/// 指定ファイルに対して `git gui blame` をバックグラウンドで起動します。
fn run_blame(working_dir: &std::path::Path, anchor_path: &std::path::Path) {
    let target = relative_repo_path(working_dir, anchor_path);
    let gui_encoding = std::fs::read(anchor_path)
        .ok()
        .and_then(|bytes| encoding::detect_and_decode(&bytes).format.git_gui_encoding());

    let mut args: Vec<String> = Vec::new();
    if let Some(enc) = gui_encoding {
        args.push("-c".to_string());
        args.push(format!("gui.encoding={enc}"));
    }
    args.push("gui".to_string());
    args.push("blame".to_string());
    args.push("--".to_string());
    args.push(target.clone());

    logger::log_line(
        "BLAME",
        &format!("cwd={:?} cmd=`git {}`", working_dir, args.join(" ")),
    );

    // 解決済みの git 絶対パスと CREATE_NO_WINDOW を使用して起動する
    let mut cmd = git_runner::new_bare_git_command();
    cmd.current_dir(git_runner::strip_unc_prefix(working_dir))
        .args(&args)
        .stdin(std::process::Stdio::null());

    if let Err(e) = cmd.spawn() {
        let msg = format!("Failed to launch 'git gui blame {target}': {e}");
        logger::log_line("ERROR", &msg);
        show_error_dialog("CrustGit - Blame Error", msg);
    }
}

/// 作業ディレクトリからの相対パスを取得し、スラッシュ (`/`) 区切りに正規化します。
fn relative_repo_path(working_dir: &std::path::Path, anchor_path: &std::path::Path) -> String {
    if let Ok(rel) = anchor_path.strip_prefix(working_dir) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() {
            return s;
        }
    }
    anchor_path.to_string_lossy().replace('\\', "/")
}

/// エラー表示用の独立ウィンドウモーダルダイアログを起動します。
fn show_error_dialog(title: &str, message: String) {
    let message = logger::mask_url_credentials(&message);
    struct ErrorDialogApp {
        message: String,
    }

    #[derive(Debug, Clone)]
    enum ErrorMsg {
        Copy,
        Close,
    }

    impl ErrorDialogApp {
        fn update(&mut self, msg: ErrorMsg) -> Task<ErrorMsg> {
            match msg {
                ErrorMsg::Copy => iced::clipboard::write(self.message.clone()),
                ErrorMsg::Close => iced::window::latest().and_then(iced::window::close),
            }
        }

        fn view(&self) -> Element<'_, ErrorMsg> {
            use iced::widget::{row, rule, scrollable, space};
            let lang = crate::settings::AppSettings::load().language;
            let header = row![
                crate::views::badge_container(
                    row![
                        text(fonts::icons::WARNING.to_string())
                            .font(fonts::ICON_FONT)
                            .size(13),
                        text(crate::i18n::tr(lang, crate::i18n::TextKey::ErrorLabel)).size(13),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                    theme::color(crate::theme::current_resolved_theme(), theme::ColorKey::BadgeErrorBg),
                ),
                space::horizontal(),
            ]
            .align_y(Alignment::Center);

            let body = scrollable(
                container(text(&self.message).size(13))
                    .width(Length::Fill)
                    .padding(8),
            )
            .height(Length::Fill);

            let footer = row![
                space::horizontal(),
                views::copy_icon_button(
                    crate::i18n::tr(lang, crate::i18n::TextKey::CopyButton),
                    ErrorMsg::Copy,
                ),
                button(text(crate::i18n::tr(lang, crate::i18n::TextKey::CloseButton)).size(13))
                    .padding([5, 12])
                    .on_press(ErrorMsg::Close),
            ]
            .spacing(8)
            .align_y(Alignment::Center);

            container(
                column![header, rule::horizontal(1), body, rule::horizontal(1), footer]
                    .spacing(8)
                    .padding(12)
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
    }

    let title_owned = title.to_string();
    let (app_fonts, default_font) = fonts::load_app_fonts_with_default();
    let _ = iced::application(
        move || {
            (
                ErrorDialogApp {
                    message: message.clone(),
                },
                Task::none(),
            )
        },
        ErrorDialogApp::update,
        ErrorDialogApp::view,
    )
    .title(move |_state: &ErrorDialogApp| title_owned.clone())
    .settings(iced::Settings {
        fonts: app_fonts,
        default_font,
        ..Default::default()
    })
    .window(build_window_settings(
        Size::new(480.0, 220.0),
        Some(Size::new(400.0, 180.0)),
    ))
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &ErrorDialogApp| t.clone()
    })
    .run();
}

/// rebase todo テキストの最初の有効行（空行・`#` コメント行を除く）が `pick ` または `p ` で始まっていれば `reword ` へ置換します。
fn reword_first_todo_line(content: &str) -> Result<String, String> {
    let mut result = String::with_capacity(content.len() + 8);
    let mut replaced = false;

    for segment in content.split_inclusive('\n') {
        if !replaced {
            let trimmed = segment.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                if let Some(rest) = segment.strip_prefix("pick ") {
                    result.push_str("reword ");
                    result.push_str(rest);
                    replaced = true;
                    continue;
                } else if let Some(rest) = segment.strip_prefix("p ") {
                    result.push_str("reword ");
                    result.push_str(rest);
                    replaced = true;
                    continue;
                } else {
                    return Err(format!(
                        "First active todo line does not start with 'pick ' or 'p ': {trimmed}"
                    ));
                }
            }
        }
        result.push_str(segment);
    }

    if !replaced {
        return Err("No active todo line found in todo file".to_string());
    }
    Ok(result)
}

/// `--internal-reword-todo` の実処理を実行します。
fn run_internal_reword_todo(todo_file: &std::path::Path) -> Result<(), String> {
    let content = std::fs::read_to_string(todo_file)
        .map_err(|e| format!("Failed to read todo file {}: {e}", todo_file.display()))?;
    let updated = reword_first_todo_line(&content)?;
    std::fs::write(todo_file, updated)
        .map_err(|e| format!("Failed to write todo file {}: {e}", todo_file.display()))?;
    Ok(())
}

/// `CRUSTGIT_EDIT_MSG_FILE` の内容を `target_msg_file` へ上書きコピーします。
fn run_internal_apply_msg(target_msg_file: &std::path::Path) -> Result<(), String> {
    let src_path_os = std::env::var_os("CRUSTGIT_EDIT_MSG_FILE")
        .ok_or_else(|| "CRUSTGIT_EDIT_MSG_FILE environment variable is not set".to_string())?;
    if src_path_os.is_empty() {
        return Err("CRUSTGIT_EDIT_MSG_FILE environment variable is empty".to_string());
    }
    let src_path = std::path::PathBuf::from(src_path_os);
    if !src_path.is_file() {
        return Err(format!(
            "CRUSTGIT_EDIT_MSG_FILE does not point to a regular file: {}",
            src_path.display()
        ));
    }
    apply_commit_msg_file(&src_path, target_msg_file)
}

/// 元メッセージファイルの内容をターゲットファイルへ上書きコピーします。
fn apply_commit_msg_file(
    src_msg_file: &std::path::Path,
    target_msg_file: &std::path::Path,
) -> Result<(), String> {
    let bytes = std::fs::read(src_msg_file).map_err(|e| {
        format!(
            "Failed to read source message file {}: {e}",
            src_msg_file.display()
        )
    })?;
    std::fs::write(target_msg_file, bytes).map_err(|e| {
        format!(
            "Failed to write target message file {}: {e}",
            target_msg_file.display()
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_relative_repo_path() {
        assert_eq!(
            relative_repo_path(Path::new("/projects/repo"), Path::new("/projects/repo/src/main.rs")),
            "src/main.rs"
        );
    }

    #[test]
    fn test_reword_first_todo_line_pick_and_short_p() {
        let input = "\n# comment\npick abc1234 first commit\npick def5678 second commit\n";
        let out = reword_first_todo_line(input).expect("should replace pick");
        assert_eq!(
            out,
            "\n# comment\nreword abc1234 first commit\npick def5678 second commit\n"
        );

        let input_short = "# header\r\np 1112223 short pick\r\n";
        let out_short = reword_first_todo_line(input_short).expect("should replace p");
        assert_eq!(out_short, "# header\r\nreword 1112223 short pick\r\n");

        let invalid = "# only comments\n\nedit abc1234 something\n";
        assert!(reword_first_todo_line(invalid).is_err());
    }

    #[test]
    fn test_apply_commit_msg_file() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "crustgit_test_apply_msg_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let src = tmp_dir.join("src.txt");
        let dst = tmp_dir.join("COMMIT_EDITMSG");
        std::fs::write(&src, "feat: new commit message\n").unwrap();
        std::fs::write(&dst, "old message\n").unwrap();

        apply_commit_msg_file(&src, &dst).expect("should copy commit message");
        assert_eq!(
            std::fs::read_to_string(&dst).unwrap(),
            "feat: new commit message\n"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
