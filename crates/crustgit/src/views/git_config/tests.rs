//! Git Config 閲覧画面のユニットテスト・スモークテスト。

use std::path::PathBuf;

use super::data::{ConfigScope, GitConfigEntry, GitConfigSnapshot};
use super::{ConfigTab, GitConfigView, Message};

/// テスト用の `GitConfigEntry` を簡易生成します。
fn make_entry(
    scope: ConfigScope,
    scope_raw: &str,
    origin: &str,
    key: &str,
    value: Option<&str>,
) -> GitConfigEntry {
    GitConfigEntry {
        scope,
        scope_raw: scope_raw.to_string(),
        origin: origin.to_string(),
        origin_path: origin.strip_prefix("file:").map(PathBuf::from),
        key: key.to_string(),
        value: value.map(ToString::to_string),
        display_value: value.unwrap_or("").to_string(),
    }
}

/// テスト用の `GitConfigSnapshot` を生成します。
fn make_snapshot(is_git_repo: bool, entries: Vec<GitConfigEntry>) -> GitConfigSnapshot {
    GitConfigSnapshot {
        working_dir: PathBuf::from("/tmp/sample-repo"),
        is_git_repo,
        entries,
    }
}

/// スナップショットを読み込み済みのテスト用 `GitConfigView` を生成します。
fn make_view(is_git_repo: bool, entries: Vec<GitConfigEntry>) -> GitConfigView {
    let (mut view, _) = GitConfigView::new(PathBuf::from("/tmp/sample-repo"));
    let _ = view.update(Message::Loaded(Ok(make_snapshot(is_git_repo, entries))));
    view
}

/// Git リポジトリ環境での表示タブ一覧と、大文字小文字を無視したフィルタ件数・クリア動作を検証します。
#[test]
fn test_visible_tabs_and_filtering_counts_git_repo() {
    let entries = vec![
        make_entry(
            ConfigScope::System,
            "system",
            "file:/etc/gitconfig",
            "core.autocrlf",
            Some("true"),
        ),
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "user.name",
            Some("Taro"),
        ),
        make_entry(
            ConfigScope::Local,
            "local",
            "file:.git/config",
            "core.autocrlf",
            Some("input"),
        ),
        make_entry(
            ConfigScope::Local,
            "local",
            "file:.git/config",
            "user.email",
            Some("taro@example.com"),
        ),
    ];

    let mut view = make_view(true, entries);
    assert_eq!(
        view.visible_tabs(),
        vec![
            ConfigTab::Active,
            ConfigTab::Local,
            ConfigTab::Global,
            ConfigTab::System
        ]
    );
    assert_eq!(view.filtered_active.len(), 3);
    assert_eq!(view.filtered_local.len(), 2);
    assert_eq!(view.filtered_global.len(), 1);
    assert_eq!(view.filtered_system.len(), 1);

    let _ = view.update(Message::FilterChanged("AUTOCRLF".to_string()));
    assert_eq!(view.filtered_active.len(), 1);
    assert_eq!(view.filtered_local.len(), 1);
    assert_eq!(view.filtered_global.len(), 0);
    assert_eq!(view.filtered_system.len(), 1);

    let _ = view.update(Message::ClearFilter);
    assert_eq!(view.filtered_active.len(), 3);
}

/// 非 Git リポジトリ環境では Local タブが非表示となり、選択要求も無視されることを検証します。
#[test]
fn test_visible_tabs_non_git_repo_hides_local() {
    let entries = vec![
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "user.name",
            Some("Taro"),
        ),
        make_entry(
            ConfigScope::System,
            "system",
            "file:/etc/gitconfig",
            "core.editor",
            Some("vim"),
        ),
    ];

    let mut view = make_view(false, entries);
    assert_eq!(
        view.visible_tabs(),
        vec![ConfigTab::Active, ConfigTab::Global, ConfigTab::System]
    );
    let _ = view.update(Message::SelectTab(ConfigTab::Local));
    assert_eq!(view.active_tab, ConfigTab::Active);
}

/// タブ切替時に選択行とコンテキストメニューがクリアされることを検証します。
#[test]
fn test_tab_switch_clears_selection_and_context_menu() {
    let entries = vec![
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "user.name",
            Some("Taro"),
        ),
        make_entry(
            ConfigScope::Local,
            "local",
            "file:.git/config",
            "core.bare",
            Some("false"),
        ),
    ];
    let mut view = make_view(true, entries);
    let _ = view.update(Message::RowRightClicked(0));
    assert_eq!(view.selected_index, Some(0));
    assert!(view.context_menu.is_some());

    let _ = view.update(Message::SelectTab(ConfigTab::Local));
    assert_eq!(view.active_tab, ConfigTab::Local);
    assert_eq!(view.selected_index, None);
    assert!(view.context_menu.is_none());
}

/// 0 件・全タブ複数行あり・フィルタ一致 0 件の各状態で `view()` がパニックせず描画できることを検証します。
#[test]
fn test_view_smoke_empty_filtered_empty_and_populated() {
    // 0 件時
    let empty_view = make_view(true, vec![]);
    let _ = empty_view.view();

    // 複数行あり時（Active / Local / Global / System）
    let entries = vec![
        make_entry(
            ConfigScope::Worktree,
            "worktree",
            "file:.git/config.worktree",
            "extensions.worktreeConfig",
            Some("true"),
        ),
        make_entry(
            ConfigScope::Local,
            "local",
            "file:.git/config",
            "user.name",
            Some("Taro"),
        ),
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "user.email",
            Some("taro@example.com"),
        ),
        make_entry(
            ConfigScope::System,
            "system",
            "file:/etc/gitconfig",
            "core.autocrlf",
            Some("true"),
        ),
    ];
    let mut view = make_view(true, entries);
    for tab in [
        ConfigTab::Active,
        ConfigTab::Local,
        ConfigTab::Global,
        ConfigTab::System,
    ] {
        let _ = view.update(Message::SelectTab(tab));
        let _ = view.view();
    }

    // フィルタ一致 0 件時
    let _ = view.update(Message::FilterChanged("nonexistent_key_xyz".to_string()));
    let _ = view.view();
}
