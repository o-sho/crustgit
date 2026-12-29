//! Stash Manager のユニットテスト。

use std::collections::HashSet;

use super::*;

/// スタッシュ日時の表示フォーマット変換と、不正入力時のフォールバック（そのまま返す）を検証する。
#[test]
fn test_format_stash_date() {
    assert_eq!(
        format_stash_date("2026-11-22 15:30:45 +0900"),
        "2026/11/22 15:30:45"
    );
    assert_eq!(format_stash_date("invalid"), "invalid");
}

/// NUL 区切りの `git stash list` 出力（UTF-8 日本語メッセージ含む）のパース結果を検証する。
#[test]
fn test_parse_stash_list_z() {
    let raw = b"stash@{0}\x1f1234567890abcdef\x1fOn main: custom msg\x1f2026-11-22 10:20:30 +0900\x00stash@{1}\x1fdeadbeef\x1fWIP on dev: \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\x1f2026-11-21 09:00:00 +0900\x00";
    let list = parse_stash_list_z(raw);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].selector, "stash@{0}");
    assert_eq!(list[0].hash, "1234567890abcdef");
    assert_eq!(list[0].message, "On main: custom msg");
    assert_eq!(list[0].date_formatted, "2026/11/22 10:20:30");
    assert_eq!(list[1].selector, "stash@{1}");
    assert_eq!(list[1].message, "WIP on dev: 日本語");
    assert_eq!(list[1].date_formatted, "2026/11/21 09:00:00");
}

/// NUL 区切りの `git stash show --name-status` 出力から、リネーム（R100）・変更（M）・未追跡（A）が正しく解析されることを検証する。
#[test]
fn test_parse_stash_show_z_rename_and_untracked() {
    let raw = b"R100\x00src/old.rs\x00src/new.rs\x00M\x00README.md\x00A\x00untracked.txt\x00";
    let mut untracked = HashSet::new();
    untracked.insert("untracked.txt".to_string());
    let submodules = HashSet::new();

    let files = parse_stash_show_z(raw, &untracked, &submodules);
    assert_eq!(files.len(), 3);

    assert_eq!(files[0].status_code, "R100");
    assert_eq!(files[0].path, "src/new.rs");
    assert_eq!(files[0].orig_path.as_deref(), Some("src/old.rs"));
    assert!(!files[0].is_untracked);
    assert!(!files[0].is_submodule);

    assert_eq!(files[1].status_code, "M");
    assert_eq!(files[1].path, "README.md");
    assert_eq!(files[1].orig_path, None);
    assert!(!files[1].is_untracked);
    assert!(!files[1].is_submodule);

    assert_eq!(files[2].status_code, "A");
    assert_eq!(files[2].path, "untracked.txt");
    assert!(files[2].is_untracked);
    assert!(!files[2].is_submodule);
}

/// `git diff-tree --raw -z` から gitlink（モード 160000）のパスを抽出し、スタッシュ一覧で `is_submodule` フラグが立つことを検証する。
#[test]
fn test_parse_gitlink_paths_and_stash_submodule_flag() {
    let diff_raw = b":100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb M\x00README.md\x00:160000 160000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 M\x00libs/sub\x00";
    let submodules = parse_gitlink_paths_from_diff_tree_raw_z(diff_raw);
    assert_eq!(submodules.len(), 1);
    assert!(submodules.contains("libs/sub"));

    let show_raw = b"M\x00libs/sub\x00M\x00README.md\x00";
    let files = parse_stash_show_z(show_raw, &HashSet::new(), &submodules);
    assert_eq!(files.len(), 2);
    assert!(files[0].is_submodule);
    assert!(!files[1].is_submodule);
}

/// `EscapePressed` でエラーダイアログ → 確認モーダル → コンテキストメニューの順に 1 段階ずつ閉じることを検証する。
#[test]
fn test_escape_closes_overlay_step_by_step() {
    let (mut state, _) = StashManagerState::new(PathBuf::from("."));
    state.drop_confirm = Some("stash@{0}".to_string());
    state.context_menu = Some(StashContextMenu {
        position: Point::new(10.0, 20.0),
        target: StashContextTarget::Stash(0),
    });
    let mut app = StashManagerApp {
        state,
        lang: Lang::En,
        error_dialog: Some("err".to_string()),
        notice_dialog: None,
    };

    let _ = app.update(StashManagerAppMsg::EscapePressed);
    assert!(app.error_dialog.is_none());
    assert!(app.state.drop_confirm.is_some());
    assert!(app.state.context_menu.is_some());

    let _ = app.update(StashManagerAppMsg::EscapePressed);
    assert!(app.state.drop_confirm.is_none());
    assert!(app.state.context_menu.is_some());

    let _ = app.update(StashManagerAppMsg::EscapePressed);
    assert!(app.state.context_menu.is_none());
}

/// `git diff-tree --raw -z` における通常変更・サブモジュール変更・サブモジュールリネームから gitlink パスのみが抽出されることを検証する。
#[test]
fn test_parse_gitlink_paths_from_diff_tree_raw_z() {
    let raw = b":100644 100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb M\x00README.md\x00:160000 160000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 M\x00libs/sub\x00:160000 160000 3333333333333333333333333333333333333333 3333333333333333333333333333333333333333 R100\x00libs/old_sub\x00libs/new_sub\x00";
    let submodules = parse_gitlink_paths_from_diff_tree_raw_z(raw);
    assert_eq!(submodules.len(), 3);
    assert!(!submodules.contains("README.md"));
    assert!(submodules.contains("libs/sub"));
    assert!(submodules.contains("libs/old_sub"));
    assert!(submodules.contains("libs/new_sub"));
}
