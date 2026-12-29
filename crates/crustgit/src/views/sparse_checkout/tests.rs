//! Sparse Checkout ビューのユニットテスト。

use std::collections::HashSet;
use std::path::PathBuf;

use iced::widget::Id;

use crate::fonts::icons;
use crate::i18n::Lang;

use super::data::build_tree;
use super::view::{icon_caret_down, icon_caret_right, icon_file, icon_folder, icon_folder_open};
use super::{CheckState, Message, SparseCheckoutView, SparseTreeNode};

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
        request_id: 0,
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
    let paths: Vec<&str> = view
        .cached_rows
        .iter()
        .map(|r| r.full_path.as_str())
        .collect();
    assert_eq!(paths, vec!["src", "README.md"]);

    // src を展開すると直下の子が並ぶ
    let _ = view.update(Message::ToggleExpand("src".into()));
    let paths: Vec<&str> = view
        .cached_rows
        .iter()
        .map(|r| r.full_path.as_str())
        .collect();
    assert_eq!(paths, vec!["src", "src/App", "src/lib", "README.md"]);

    // 大文字小文字を区別しないフィルタで自動展開される
    let _ = view.update(Message::FilterChanged("MAIN".into()));
    let paths: Vec<&str> = view
        .cached_rows
        .iter()
        .map(|r| r.full_path.as_str())
        .collect();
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

    let src_row = view
        .cached_rows
        .iter()
        .find(|r| r.full_path == "src")
        .unwrap();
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
    let entries: Vec<(String, bool)> = (0..50).map(|i| (format!("dir_{i:02}"), true)).collect();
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

    let src_row = view
        .cached_rows
        .iter()
        .find(|r| r.full_path == "src")
        .unwrap();
    assert_eq!(src_row.check_state, CheckState::Indeterminate);

    let _ = view.update(Message::ToggleCheck("src".into(), true));

    let src_row = view
        .cached_rows
        .iter()
        .find(|r| r.full_path == "src")
        .unwrap();
    assert_eq!(src_row.check_state, CheckState::Checked);
    let src_node = view.nodes.iter().find(|n| n.full_path == "src").unwrap();
    assert!(src_node.checked);
    assert!(src_node.children.iter().all(|c| c.checked));
}

/// 古い `request_id` の `Message::LoadFinished` が破棄され、状態が更新されないことを検証する。
#[test]
fn test_stale_load_finished_is_ignored() {
    let mut view = make_view(Vec::new(), true);
    view.is_loading = true;
    view.request_id = 2;

    let stale_result = super::SparseLoadResult {
        enabled: true,
        is_cone: false,
        has_custom_patterns: true,
        nodes: build_tree(sample_entries(), &HashSet::new()),
        error: Some("stale error".to_string()),
    };
    let _ = view.update(Message::LoadFinished {
        request_id: 1,
        result: stale_result,
    });

    assert!(view.is_loading);
    assert!(view.is_cone);
    assert!(!view.has_custom_patterns);
    assert!(view.nodes.is_empty());
    assert!(view.error_message.is_none());

    // 最新の request_id は反映される
    let current_result = super::SparseLoadResult {
        enabled: true,
        is_cone: false,
        has_custom_patterns: false,
        nodes: build_tree(sample_entries(), &HashSet::new()),
        error: None,
    };
    let _ = view.update(Message::LoadFinished {
        request_id: 2,
        result: current_result,
    });

    assert!(!view.is_loading);
    assert!(!view.is_cone);
    assert!(!view.nodes.is_empty());
}

/// 読み込み中またはディスパッチ中の `Message::Refresh` が無視され、`request_id` が進まないことを検証する。
#[test]
fn test_refresh_is_ignored_while_loading_or_dispatching() {
    let mut view = make_view(Vec::new(), true);
    view.is_loading = true;
    view.request_id = 5;
    let _ = view.update(Message::Refresh);
    assert_eq!(view.request_id, 5);
    assert!(view.is_loading);

    view.is_loading = false;
    view.is_dispatching = true;
    let _ = view.update(Message::Refresh);
    assert_eq!(view.request_id, 5);
    assert!(!view.is_loading);
}
