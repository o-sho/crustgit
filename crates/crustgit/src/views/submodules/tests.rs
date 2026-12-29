//! Submodules 画面のユニットテスト。

use super::data::{
    format_submodule_commit_tooltip, parse_gitmodules_branches, parse_submodule_status_lines,
};
use super::{SubmoduleStatus, TOOLTIP_MSG_MAX_CHARS};

/// `git submodule status` の全ステータス接頭辞（Synced / Uninitialized / Modified / Conflict）が正しくパースされることを検証する。
#[test]
fn parse_submodule_status_lines_all_statuses() {
    let stdout = concat!(
        " 1111111111111111111111111111111111111111 libs/synced (heads/main)\n",
        "-2222222222222222222222222222222222222222 libs/uninit\n",
        "+3333333333333333333333333333333333333333 libs/modified (v1.0.0-1-gabc1234)\n",
        "U4444444444444444444444444444444444444444 libs/conflict\n",
    );
    let parsed = parse_submodule_status_lines(stdout);
    assert_eq!(
        parsed,
        vec![
            (
                SubmoduleStatus::Synced,
                "libs/synced".to_string(),
                "1111111111111111111111111111111111111111".to_string()
            ),
            (
                SubmoduleStatus::Uninitialized,
                "libs/uninit".to_string(),
                "2222222222222222222222222222222222222222".to_string()
            ),
            (
                SubmoduleStatus::Modified,
                "libs/modified".to_string(),
                "3333333333333333333333333333333333333333".to_string()
            ),
            (
                SubmoduleStatus::Conflict,
                "libs/conflict".to_string(),
                "4444444444444444444444444444444444444444".to_string()
            ),
        ]
    );
}

/// パスに空白を含むサブモジュール行の解析と、空行・不正行のスキップを検証する。
#[test]
fn parse_submodule_status_lines_spaces_in_path_and_invalid_lines() {
    let stdout = "\n   \ninvalid_line_without_space\n 5555555555555555555555555555555555555555 libs/my sub (v1.0)\n+6666666666666666666666666666666666666666 libs/with space (heads/dev)\n";
    let parsed = parse_submodule_status_lines(stdout);
    assert_eq!(
        parsed,
        vec![
            (
                SubmoduleStatus::Synced,
                "libs/my sub".to_string(),
                "5555555555555555555555555555555555555555".to_string()
            ),
            (
                SubmoduleStatus::Modified,
                "libs/with space".to_string(),
                "6666666666666666666666666666666666666666".to_string()
            ),
        ]
    );
}

/// `.gitmodules` 出力からサブモジュールパスと追跡ブランチの対応マップを生成し、ブランチ未設定や不正行を除外することを検証する。
#[test]
fn parse_gitmodules_branches_maps_paths_and_handles_missing_branch() {
    let stdout = "\
submodule.alpha.path deps/alpha
submodule.alpha.branch main
submodule.beta-sub.v2.path deps/beta
submodule.beta-sub.v2.branch release/2.0
submodule.no-branch.path deps/no-branch
invalid-line-without-space
";
    let map = parse_gitmodules_branches(stdout);
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("deps/alpha").map(String::as_str), Some("main"));
    assert_eq!(
        map.get("deps/beta").map(String::as_str),
        Some("release/2.0")
    );
    assert!(!map.contains_key("deps/no-branch"));
}

/// サブモジュールコミットのツールチップ生成時に、タブのスペース展開や制御文字のサニタイズが行われることを検証する。
#[test]
fn format_submodule_commit_tooltip_basic_and_sanitize() {
    let stdout = "Alice\tDev\x1f0123456789abcdef\x1f2026/12/27 10:20:30\x1fInitial\x07\tcommit\n";
    let tip = format_submodule_commit_tooltip(stdout).expect("tooltip should be Some");
    assert_eq!(
        tip,
        "Author: Alice    Dev\nHash: 0123456789abcdef\nDate: 2026/12/27 10:20:30\nMessage: Initial    commit"
    );
}

/// 長すぎるコミットメッセージが `TOOLTIP_MSG_MAX_CHARS` で切り詰められ `...` が付与されることを検証する。
#[test]
fn format_submodule_commit_tooltip_truncates_long_message() {
    let long_msg = "a".repeat(TOOLTIP_MSG_MAX_CHARS + 10);
    let stdout = format!("Bob\x1fdeadbeef\x1f2026/12/27 10:20:30\x1f{long_msg}\n");
    let tip = format_submodule_commit_tooltip(&stdout).expect("tooltip should be Some");
    let expected_msg = format!("{}...", "a".repeat(TOOLTIP_MSG_MAX_CHARS));
    assert_eq!(
        tip,
        format!("Author: Bob\nHash: deadbeef\nDate: 2026/12/27 10:20:30\nMessage: {expected_msg}")
    );
}

fn make_view() -> super::SubmodulesView {
    use iced::Size;
    use iced::keyboard::Modifiers;
    use std::path::PathBuf;

    use crate::i18n::Lang;
    use crate::selection::SelectionState;

    super::SubmodulesView {
        working_dir: PathBuf::from("/tmp/repo"),
        lang: Lang::En,
        entries: Vec::new(),
        loading: false,
        request_id: 0,
        recursive: true,
        sel: SelectionState::default(),
        modifiers: Modifiers::empty(),
        window_size: Size::new(super::DEFAULT_WINDOW_WIDTH, super::DEFAULT_WINDOW_HEIGHT),
        context_menu: None,
        error_dialog: None,
        last_click: None,
    }
}

/// 古い `request_id` の `Message::Loaded` が受信された場合に破棄され、状態が更新されないことを検証する。
#[test]
fn stale_loaded_message_is_ignored() {
    let mut view = make_view();
    view.loading = true;
    view.request_id = 2;

    let stale_entry = super::SubmoduleEntry {
        status: SubmoduleStatus::Synced,
        path: "libs/stale".to_string(),
        short_hash: "1234567".to_string(),
        branch: None,
        commit_tooltip: None,
    };
    let _ = view.update(super::Message::Loaded {
        request_id: 1,
        result: Ok(vec![stale_entry]),
    });

    assert!(view.loading);
    assert!(view.entries.is_empty());
    assert!(view.error_dialog.is_none());

    // 最新の request_id は反映される
    let current_entry = super::SubmoduleEntry {
        status: SubmoduleStatus::Synced,
        path: "libs/current".to_string(),
        short_hash: "abcdef0".to_string(),
        branch: None,
        commit_tooltip: None,
    };
    let _ = view.update(super::Message::Loaded {
        request_id: 2,
        result: Ok(vec![current_entry]),
    });

    assert!(!view.loading);
    assert_eq!(view.entries.len(), 1);
    assert_eq!(view.entries[0].path, "libs/current");
}

/// 読み込み中の `Message::Refresh` が無視され、`request_id` が進まないことを検証する。
#[test]
fn refresh_is_ignored_while_loading() {
    let mut view = make_view();
    view.loading = true;
    view.request_id = 3;

    let _ = view.update(super::Message::Refresh);

    assert!(view.loading);
    assert_eq!(view.request_id, 3);
}
