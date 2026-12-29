//! Git Config 閲覧画面のユニットテスト・スモークテスト。

use std::path::PathBuf;
use std::process::Command;

use crate::test_support::TestTempDir;

use super::data::{
    ConfigScope, GitConfigEntry, GitConfigSnapshot, load_git_config, parse_git_config_z,
};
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
    let request_id = view.request_id;
    let _ = view.update(Message::Loaded {
        request_id,
        result: Ok(make_snapshot(is_git_repo, entries)),
    });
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

/// `Message::ClearSelection` で選択行とコンテキストメニューが解除されることを検証します。
#[test]
fn test_clear_selection_clears_selection_and_context_menu() {
    let entries = vec![make_entry(
        ConfigScope::Global,
        "global",
        "file:/home/user/.gitconfig",
        "user.name",
        Some("Taro"),
    )];
    let mut view = make_view(true, entries);
    let _ = view.update(Message::RowRightClicked(0));
    assert_eq!(view.selected_index, Some(0));
    assert!(view.context_menu.is_some());

    let _ = view.update(Message::ClearSelection);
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

/// `git config -z` 形式（NUL 区切り 3 トークン）のテスト用レコードを組み立てます。
fn make_z_record(scope: &[u8], origin: &[u8], kv: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(scope);
    buf.push(0);
    buf.extend_from_slice(origin);
    buf.push(0);
    buf.extend_from_slice(kv);
    buf.push(0);
    buf
}

/// 基本パース、bool フラグキー、Shift_JIS デコード、タブ展開、`command` スコープ除外を検証します。
#[test]
fn test_parse_git_config_z_basic_and_edge_cases() {
    let mut raw = Vec::new();
    raw.extend(make_z_record(
        b"global",
        b"file:C:/Users/foo/.gitconfig",
        b"user.name\nTaro Yamada",
    ));
    raw.extend(make_z_record(b"local", b"file:.git/config", b"core.bare"));
    raw.extend(make_z_record(
        b"global",
        b"file:C:/Users/foo/.gitconfig",
        b"custom.label\n\x83\x65\x83\x58\x83\x67",
    ));
    raw.extend(make_z_record(
        b"local",
        b"file:.git/config",
        b"core.comment\nline1\n\tline2",
    ));
    raw.extend(make_z_record(
        b"command",
        b"command line:",
        b"core.quotepath\nfalse",
    ));

    let entries = parse_git_config_z(&raw);
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].scope, ConfigScope::Global);
    assert_eq!(
        entries[0].origin_path,
        Some(PathBuf::from("C:/Users/foo/.gitconfig"))
    );
    assert_eq!(entries[0].key, "user.name");
    assert_eq!(entries[0].value.as_deref(), Some("Taro Yamada"));
    assert_eq!(entries[0].display_value, "Taro Yamada");
    assert_eq!(entries[1].scope, ConfigScope::Local);
    assert_eq!(entries[1].key, "core.bare");
    assert_eq!(entries[1].value, None);
    assert_eq!(entries[1].display_value, "");
    assert_eq!(entries[2].key, "custom.label");
    assert_eq!(entries[2].value.as_deref(), Some("テスト"));
    assert_eq!(entries[2].display_value, "テスト");
    assert_eq!(entries[3].key, "core.comment");
    assert_eq!(entries[3].value.as_deref(), Some("line1\n\tline2"));
    assert_eq!(entries[3].display_value, "line1     line2");
}

/// Active スコープ解決の優先順位と、同一スコープ内の複数値キー保持を検証します。
#[test]
fn test_resolve_active_entries_and_multi_value() {
    let mut raw = Vec::new();
    raw.extend(make_z_record(
        b"system",
        b"file:/etc/gitconfig",
        b"core.autocrlf\ntrue",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"core.autocrlf\ninput",
    ));
    raw.extend(make_z_record(
        b"local",
        b"file:.git/config",
        b"core.autocrlf\nfalse",
    ));
    raw.extend(make_z_record(
        b"system",
        b"file:/etc/gitconfig",
        b"core.editor\nvim",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"core.editor\ncode --wait",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"safe.directory\n/repo1",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"safe.directory\n/repo2",
    ));

    let entries = parse_git_config_z(&raw);
    let view = make_view(true, entries);
    let snapshot = view.snapshot.as_ref().unwrap();
    let active: Vec<&GitConfigEntry> = view
        .all_active
        .iter()
        .map(|&i| &snapshot.entries[i])
        .collect();

    assert_eq!(active.len(), 4);
    assert_eq!(active[0].key, "core.autocrlf");
    assert_eq!(active[0].scope, ConfigScope::Local);
    assert_eq!(active[0].value.as_deref(), Some("false"));
    assert_eq!(active[1].key, "core.editor");
    assert_eq!(active[1].scope, ConfigScope::Global);
    assert_eq!(active[1].value.as_deref(), Some("code --wait"));
    assert_eq!(active[2].key, "safe.directory");
    assert_eq!(active[2].value.as_deref(), Some("/repo1"));
    assert_eq!(active[3].key, "safe.directory");
    assert_eq!(active[3].value.as_deref(), Some("/repo2"));
}

/// `user.name` / `user.email` が先頭に固定され、その他がキー名昇順に並ぶことを検証します。
#[test]
fn test_sort_entries_user_name_email_first() {
    let mut raw = Vec::new();
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"zebra.key\n1",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"user.email\ntaro@example.com",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"alpha.key\n2",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"user.name\nTaro",
    ));
    raw.extend(make_z_record(
        b"global",
        b"file:~/.gitconfig",
        b"core.bare\ntrue",
    ));

    let entries = parse_git_config_z(&raw);
    let view = make_view(true, entries);
    let snapshot = view.snapshot.as_ref().unwrap();
    let keys: Vec<&str> = view
        .all_active
        .iter()
        .map(|&i| snapshot.entries[i].key.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "user.name",
            "user.email",
            "alpha.key",
            "core.bare",
            "zebra.key"
        ]
    );
}

/// パース後の値および表示用文字列で URL 認証情報がマスクされることを検証します。
#[test]
fn test_mask_url_credentials_in_parsed_value() {
    let raw = make_z_record(
        b"local",
        b"file:.git/config",
        b"remote.origin.url\nhttps://user:pass@example.com/repo.git",
    );
    let entries = parse_git_config_z(&raw);
    assert_eq!(entries.len(), 1);
    let value = entries[0].value.as_deref().unwrap();
    assert!(!value.contains("pass"));
    assert!(value.contains("example.com/repo.git"));
    assert_eq!(entries[0].display_value, value);
}

/// 実一時リポジトリに対して `load_git_config` を実行し、ローカル設定取得と `command` 除外を検証します。
#[test]
fn test_load_git_config_real_repo() {
    let tmp = TestTempDir::new("crustgit_git_config_test");
    let status = Command::new("git")
        .args(["init"])
        .current_dir(tmp.path())
        .status()
        .expect("git init should run");
    assert!(status.success());

    let status = Command::new("git")
        .args(["config", "--local", "user.name", "Test User"])
        .current_dir(tmp.path())
        .status()
        .expect("git config user.name should run");
    assert!(status.success());

    let status = Command::new("git")
        .args(["config", "--local", "custom.sample", "hello world"])
        .current_dir(tmp.path())
        .status()
        .expect("git config custom.sample should run");
    assert!(status.success());

    let snapshot = load_git_config(tmp.path()).expect("load_git_config should succeed");
    assert!(snapshot.is_git_repo);
    assert!(snapshot.entries.iter().all(|e| e.scope_raw != "command"));

    let locals: Vec<&GitConfigEntry> = snapshot
        .entries
        .iter()
        .filter(|e| matches!(e.scope, ConfigScope::Local | ConfigScope::Worktree))
        .collect();
    assert!(
        locals
            .iter()
            .any(|e| e.key == "user.name" && e.value.as_deref() == Some("Test User"))
    );
    assert!(
        locals
            .iter()
            .any(|e| e.key == "custom.sample" && e.value.as_deref() == Some("hello world"))
    );
    for entry in locals {
        let origin_path = entry
            .origin_path
            .as_ref()
            .expect("local entry should have origin_path");
        assert!(origin_path.is_absolute());
        assert!(origin_path.exists());
    }
}

/// 複数行の値（`\n` を含む）が `display_value` では単一行化され、`value` では元の改行が保持されることを検証します。
#[test]
fn test_parse_git_config_z_multiline_display_value() {
    let raw = make_z_record(
        b"global",
        b"file:/home/user/.gitconfig",
        b"alias.multi\n!f() {\n  echo hello\n}; f",
    );
    let entries = parse_git_config_z(&raw);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].value.as_deref(),
        Some("!f() {\n  echo hello\n}; f")
    );
    assert_eq!(entries[0].display_value, "!f() {   echo hello }; f");
    assert!(!entries[0].display_value.contains('\n'));
}

/// `ConfigScope::Worktree` エントリが `all_local` に含まれることを検証します。
#[test]
fn test_scope_entries_local_includes_worktree() {
    let view = make_view(
        true,
        vec![
            make_entry(
                ConfigScope::Worktree,
                "worktree",
                "file:.git/config.worktree",
                "core.worktreeOption",
                Some("enabled"),
            ),
            make_entry(
                ConfigScope::Local,
                "local",
                "file:.git/config",
                "core.bare",
                Some("false"),
            ),
            make_entry(
                ConfigScope::Global,
                "global",
                "file:/home/user/.gitconfig",
                "user.name",
                Some("Taro"),
            ),
        ],
    );

    let snapshot = view.snapshot.as_ref().unwrap();
    let keys: Vec<&str> = view
        .all_local
        .iter()
        .map(|&i| snapshot.entries[i].key.as_str())
        .collect();
    assert_eq!(keys, vec!["core.bare", "core.worktreeOption"]);
}

/// 古い `request_id` の `Message::Loaded` が無視され、`is_loading == true` の間は `Message::Refresh` が無視されることを検証します。
#[test]
fn test_refresh_guard_and_stale_loaded_ignored() {
    let (mut view, _) = GitConfigView::new(PathBuf::from("/tmp/sample-repo"));
    assert!(view.is_loading);
    let initial_id = view.request_id;

    // 読み込み中の Refresh は無視される
    let _ = view.update(Message::Refresh);
    assert_eq!(view.request_id, initial_id);
    assert!(view.is_loading);

    // 古い request_id の Loaded は無視される
    let stale_id = initial_id.saturating_sub(1);
    let _ = view.update(Message::Loaded {
        request_id: stale_id,
        result: Ok(make_snapshot(
            true,
            vec![make_entry(
                ConfigScope::Local,
                "local",
                "file:.git/config",
                "stale.key",
                Some("stale"),
            )],
        )),
    });
    assert!(view.is_loading);
    assert!(view.snapshot.is_none());

    // 現在の request_id の Loaded は反映される
    let _ = view.update(Message::Loaded {
        request_id: initial_id,
        result: Ok(make_snapshot(
            true,
            vec![make_entry(
                ConfigScope::Local,
                "local",
                "file:.git/config",
                "fresh.key",
                Some("fresh"),
            )],
        )),
    });
    assert!(!view.is_loading);
    assert_eq!(view.filtered_local.len(), 1);
    let snapshot = view.snapshot.as_ref().unwrap();
    assert_eq!(snapshot.entries[view.filtered_local[0]].key, "fresh.key");

    // 読み込み完了後の Refresh は request_id を進めて is_loading を true にする
    let _ = view.update(Message::Refresh);
    assert!(view.is_loading);
    assert_eq!(view.request_id, initial_id + 1);
}

/// エラーモーダル表示時に `view()` がパニックせず描画できることを検証します。
#[test]
fn test_view_smoke_error_modal() {
    let mut view = make_view(true, vec![]);
    view.error_message = Some("Sample git config error".to_string());
    let _ = view.view();
}

/// 日本語を含むフィルタ検索（ASCII 大文字小文字非区別と非 ASCII 部分一致）および `entry_at` を検証します。
#[test]
fn test_filter_unicode_and_case_insensitive() {
    let entries = vec![
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "user.name",
            Some("山田 太郎 (Taro)"),
        ),
        make_entry(
            ConfigScope::Local,
            "local",
            "file:.git/config",
            "custom.description",
            Some("リポジトリ設定"),
        ),
        make_entry(
            ConfigScope::System,
            "system",
            "file:/etc/gitconfig",
            "core.editor",
            Some("Code --wait"),
        ),
    ];

    let mut view = make_view(true, entries);

    // 非 ASCII（日本語）クエリでの一致
    let _ = view.update(Message::FilterChanged("太郎".to_string()));
    assert_eq!(view.filtered_active.len(), 1);
    assert_eq!(view.filtered_global.len(), 1);
    assert_eq!(view.filtered_local.len(), 0);
    assert_eq!(view.filtered_system.len(), 0);
    assert_eq!(view.entry_at(0).unwrap().key, "user.name");

    // タブ切替後も同じフィルタ結果が維持され、entry_at が正しく解決される
    let _ = view.update(Message::FilterChanged("リポジトリ".to_string()));
    let _ = view.update(Message::SelectTab(ConfigTab::Local));
    assert_eq!(view.current_entries().len(), 1);
    assert_eq!(view.entry_at(0).unwrap().key, "custom.description");

    // ASCII 大文字小文字非区別クエリでの一致
    let _ = view.update(Message::FilterChanged("CODE".to_string()));
    let _ = view.update(Message::SelectTab(ConfigTab::System));
    assert_eq!(view.current_entries().len(), 1);
    assert_eq!(view.entry_at(0).unwrap().key, "core.editor");
}

/// インデックス配列ベースの `measure_column_max_width` がフィルタ済みエントリ幅を計測できることを検証します。
#[test]
fn test_measure_column_max_width_uses_indices() {
    use super::ConfigColTarget;
    use super::update::measure_column_max_width;
    use crate::views::components::table_utils::app_default_font;

    let entries = vec![
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "a.b",
            Some("short"),
        ),
        make_entry(
            ConfigScope::Global,
            "global",
            "file:/home/user/.gitconfig",
            "very.long.configuration.key.name.for.testing",
            Some("very long configuration value text for width measurement"),
        ),
    ];
    let font = app_default_font();
    let short_key_w = measure_column_max_width(&entries, &[0], ConfigColTarget::Key, false, font);
    let long_key_w = measure_column_max_width(&entries, &[1], ConfigColTarget::Key, false, font);
    assert!(long_key_w > short_key_w);

    let no_badge_w = measure_column_max_width(&entries, &[1], ConfigColTarget::Value, false, font);
    let with_badge_w = measure_column_max_width(&entries, &[1], ConfigColTarget::Value, true, font);
    assert!(with_badge_w >= no_badge_w);
}
