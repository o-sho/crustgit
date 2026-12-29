//! Branch / Tag 画面のユニットテスト。

use std::borrow::Cow;
use std::path::PathBuf;

use iced::Size;

use crate::fonts::icons;
use crate::git::repo::GitRepo;
use crate::i18n::Lang;

use super::data::{
    BASE_TOOLTIP_MSG_MAX_CHARS, cmp_ref_name, detect_single_branch_remote, format_commit_info,
    format_commit_tooltip, format_git_failure_message, is_not_fully_merged_error,
    is_single_branch_fetch_spec, parse_for_each_ref, parse_track_counts, sort_snapshot_refs,
};
use super::view::middle_ellipsis;
use super::{
    ActiveTab, BranchTagSnapshot, BranchTagView, CreateBranchDialogState, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, DeleteConfirmKind, HEADER_ROW_HEIGHT, HEADER_TOP_MARGIN, ICON_CARET_DOWN,
    ICON_CARET_RIGHT, ICON_CHECK, ICON_CLOUD_DOWNLOAD, ICON_GIT_BRANCH, ICON_GLOBE, ICON_INFO,
    ICON_REFRESH, ICON_TAG, ICON_WARNING, Message, ROW_HEIGHT, RefItem, RefSection,
    RenameDialogState, contains_ignore_case,
};

fn make_test_view() -> BranchTagView {
    BranchTagView {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        lang: Lang::En,
        window_size: Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        search_query: String::new(),
        active_tab: ActiveTab::Branches,
        snapshot: BranchTagSnapshot::default(),
        loading: true,
        local_open: true,
        remote_open: true,
        request_id: 0,
        rename_dialog: None,
        create_dialog: None,
        delete_dialog: None,
        error_dialog: None,
        selected_ref: None,
        context_menu: None,
        branches_scroll_id: iced::widget::Id::unique(),
        tags_scroll_id: iced::widget::Id::unique(),
        branches_scroll_offset: 0.0,
        tags_scroll_offset: 0.0,
        list_viewport_height: 500.0,
        filtered_local: Vec::new(),
        filtered_remote: Vec::new(),
        filtered_tags: Vec::new(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
    }
}

/// ブランチ削除エラー文字列が「未マージ（not fully merged）」エラーかどうかを判定できることを検証する。
#[test]
fn test_is_not_fully_merged_error() {
    assert!(is_not_fully_merged_error(
        "error: the branch 'feature/foo' is not fully merged.\nIf you are sure you want to delete it, run 'git branch -D feature/foo'."
    ));
    assert!(is_not_fully_merged_error(
        "ERROR: Branch 'dev' is NOT FULLY MERGED."
    ));
    assert!(!is_not_fully_merged_error(
        "error: cannot delete branch 'feature/foo' used by worktree at '/tmp/wt'"
    ));
    assert!(!is_not_fully_merged_error(
        "fatal: Unable to create '.git/index.lock': File exists."
    ));
}

/// ブランチ削除完了時のエラー振り分け（未マージ確認モーダル vs 通常エラーダイアログ）を検証する。
#[test]
fn test_delete_branch_attempt_finished_error_routing() {
    let mut view = make_test_view();
    let _ = view.update(Message::DeleteBranchAttemptFinished {
        branch: "feature/unmerged".to_string(),
        result: Err("error: The branch 'feature/unmerged' is Not Fully Merged.".to_string()),
    });
    assert!(!view.loading);
    assert!(matches!(
        view.delete_dialog,
        Some(DeleteConfirmKind::LocalBranchForce(ref b)) if b == "feature/unmerged"
    ));
    assert!(view.error_dialog.is_none());

    let mut view2 = make_test_view();
    let worktree_err = "error: cannot delete branch 'main' used by worktree at '/tmp/wt'";
    let _ = view2.update(Message::DeleteBranchAttemptFinished {
        branch: "main".to_string(),
        result: Err(worktree_err.to_string()),
    });
    assert!(!view2.loading);
    assert!(view2.delete_dialog.is_none());
    assert_eq!(view2.error_dialog.as_deref(), Some(worktree_err));
}

/// fetch refspec が single-branch 設定かどうかを判定できることを検証する。
#[test]
fn test_is_single_branch_fetch_spec() {
    // 標準のワイルドカード refspec -> false
    assert!(!is_single_branch_fetch_spec(
        "+refs/heads/*:refs/remotes/origin/*"
    ));
    // 単一ブランチ -> true
    assert!(is_single_branch_fetch_spec(
        "+refs/heads/main:refs/remotes/origin/main"
    ));
    // 複数個別ブランチ（set-branches --add） -> true
    assert!(is_single_branch_fetch_spec(
        "+refs/heads/main:refs/remotes/origin/main\n+refs/heads/release/v1:refs/remotes/origin/release/v1"
    ));
    // 個別ブランチ + ワイルドカード混在 -> false
    assert!(!is_single_branch_fetch_spec(
        "+refs/heads/main:refs/remotes/origin/main\n+refs/heads/*:refs/remotes/origin/*"
    ));
    // タグのみ（--branch <tag> --single-branch） -> true
    assert!(is_single_branch_fetch_spec(
        "+refs/tags/v1.0.0:refs/tags/v1.0.0"
    ));
    // 個別タグ + ワイルドカード混在 -> false
    assert!(!is_single_branch_fetch_spec(
        "+refs/tags/v1.0.0:refs/tags/v1.0.0\n+refs/heads/*:refs/remotes/origin/*"
    ));
    // 空出力 -> false
    assert!(!is_single_branch_fetch_spec(""));
}

/// 実 Git リポジトリを用いて single-branch 設定リモートの検出を検証する。
#[test]
fn test_detect_single_branch_remote_with_git_repo() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_single_branch");

    let run_git = |args: &[&str]| {
        let mut cmd = GitRepo::new(&repo_dir).command(false);
        cmd.args(args);
        let out = cmd.output().expect("git command should run");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run_git(&["init"]);
    run_git(&["remote", "add", "origin", "https://example.com/repo.git"]);
    // `git remote add` が設定するデフォルトの fetch を削除し、
    // `remote.origin.url` あり・`remote.origin.fetch` 未設定の状態を作る
    run_git(&["config", "--unset-all", "remote.origin.fetch"]);

    // 1. remote.origin.url あり・remote.origin.fetch 未設定 -> Some("origin")
    assert_eq!(
        detect_single_branch_remote(&repo_dir, Some("origin")),
        Some("origin".to_string())
    );

    // 2. remote.origin.fetch = +refs/heads/*:refs/remotes/origin/* -> None
    run_git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    assert_eq!(detect_single_branch_remote(&repo_dir, Some("origin")), None);

    // 3. remote.origin.fetch = +refs/heads/main:refs/remotes/origin/main -> Some("origin")
    run_git(&[
        "config",
        "--replace-all",
        "remote.origin.fetch",
        "+refs/heads/main:refs/remotes/origin/main",
    ]);
    assert_eq!(
        detect_single_branch_remote(&repo_dir, Some("origin")),
        Some("origin".to_string())
    );
}

/// Git コマンド失敗メッセージの整形（stderr/stdout フォールバック）を検証する。
#[test]
fn test_format_git_failure_message() {
    assert_eq!(
        format_git_failure_message(
            "git push origin --delete refs/tags/v1.0",
            b"out",
            b"  err msg \n",
            Some(1)
        ),
        "err msg"
    );
    assert_eq!(
        format_git_failure_message(
            "git push origin --delete refs/tags/v1.0",
            b"  stdout fallback \n",
            b"   ",
            Some(1)
        ),
        "stdout fallback"
    );
    assert_eq!(
        format_git_failure_message("git tag -d v1.0", b"", b"", Some(128)),
        "git tag -d v1.0 failed with exit code 128"
    );
    assert_eq!(
        format_git_failure_message("git tag -d v1.0", b"", b"", None),
        "git tag -d v1.0 failed (terminated by signal)"
    );
}

/// upstream の track 文字列から ahead / behind 件数を正しくパースできることを検証する。
#[test]
fn test_parse_track_counts() {
    assert_eq!(parse_track_counts("[ahead 3]"), (3, 0));
    assert_eq!(parse_track_counts("[behind 2]"), (0, 2));
    assert_eq!(parse_track_counts("[ahead 1, behind 4]"), (1, 4));
    assert_eq!(parse_track_counts("[gone]"), (0, 0));
    assert_eq!(parse_track_counts(""), (0, 0));
}

/// `git for-each-ref` 出力からブランチ / リモート / タグ一覧が正しくパースされることを検証する。
#[test]
fn test_parse_for_each_ref() {
    let sample = concat!(
        "*\x1frefs/heads/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1forigin/main\x1f[ahead 2, behind 1]\x1f\n",
        " \x1frefs/remotes/origin/HEAD\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1forigin/main\n",
        " \x1frefs/remotes/origin/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1f\n",
        " \x1frefs/tags/v1.0.0\x1fe4f5g6h\x1f2026/11/17 09:15:40\x1f\x1f\x1f\n",
    );
    let snap = parse_for_each_ref(sample);
    assert_eq!(snap.local.len(), 1);
    assert!(snap.local[0].is_current);
    assert_eq!(snap.local[0].ahead, 2);
    assert_eq!(snap.local[0].behind, 1);
    assert_eq!(snap.remote.len(), 1);
    assert_eq!(snap.remote[0].name, "origin/main");
    assert!(snap.protected_remote_branches.contains("origin/main"));
    assert_eq!(snap.tags.len(), 1);
    assert_eq!(snap.tags[0].name, "v1.0.0");
    assert!(snap.tags[0].annotation.is_none());
}

/// `for-each-ref` パース時に完全修飾 upstream 名とシンボリック ref が正規化されることを検証する。
#[test]
fn test_parse_for_each_ref_normalizes_full_upstream_and_symref() {
    let sample = concat!(
        "*\x1frefs/heads/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1frefs/remotes/origin/main\x1f[ahead 1]\x1f\n",
        " \x1frefs/heads/local-track\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1frefs/heads/main\x1f\x1f\n",
        " \x1frefs/remotes/origin/HEAD\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1frefs/remotes/origin/main\n",
        " \x1frefs/remotes/origin/main\x1fa1b2c3d\x1f2026/11/18 14:30:12\x1f\x1f\x1f\n",
    );
    let snap = parse_for_each_ref(sample);
    let main_branch = snap.local.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main_branch.upstream.as_deref(), Some("origin/main"));
    let local_track = snap.local.iter().find(|b| b.name == "local-track").unwrap();
    assert_eq!(local_track.upstream.as_deref(), Some("main"));
    assert!(snap.protected_remote_branches.contains("origin/main"));
}

/// 注釈付きタグのメッセージ等に区切り文字（RS）が含まれても正しくパースされることを検証する。
#[test]
fn test_parse_for_each_ref_annotated_tag_with_rs() {
    let sample = concat!(
        " \x1frefs/tags/v2.0.0\x1fdeadbee\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1ftag\x1fAlice\x1f2026/12/01 10:05:00\x1fRelease v2.0.0\n\nSecond line\x1e",
        " \x1frefs/tags/light\x1fcafebabe\x1f2026/11/30 09:00:00\x1f\x1f\x1f\x1fcommit\x1f\x1f\x1f\x1e",
    );
    let snap = parse_for_each_ref(sample);
    assert_eq!(snap.tags.len(), 2);
    // タグは自然順・降順でソートされる
    assert_eq!(snap.tags[0].name, "v2.0.0");
    assert_eq!(snap.tags[0].short_hash, "deadbee");
    assert_eq!(snap.tags[0].date, "2026/12/01 10:00:00");
    let ann = snap.tags[0].annotation.as_deref().unwrap();
    assert!(ann.contains("Tagger: Alice (2026/12/01 10:05:00)"));
    assert!(ann.contains("Release v2.0.0"));
    assert!(ann.contains("Second line"));
    assert_eq!(snap.tags[1].name, "light");
    assert!(snap.tags[1].annotation.is_none());
}

/// デフォルトブランチを先頭に配置し、残りを名前順でソートすることを検証する。
#[test]
fn test_parse_for_each_ref_sorts_default_branch_first_then_by_name() {
    // 1. リモート HEAD (origin/develop) がある場合はカレントブランチ (topic) ではなく develop が先頭
    let sample = concat!(
        " \x1frefs/heads/zeta\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/Alpha\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
        "*\x1frefs/heads/topic\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/develop\x1f4444444\x1f2026/12/04 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/beta\x1f5555555\x1f2026/12/05 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/remotes/origin/HEAD\x1f4444444\x1f2026/12/04 10:00:00\x1f\x1f\x1forigin/develop\x1e",
        " \x1frefs/remotes/origin/z-branch\x1f5555555\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/remotes/origin/Alpha\x1f6666666\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/tags/v2.0\x1f7777777\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/tags/Release-1\x1f8888888\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
    );
    let snap = parse_for_each_ref(sample);
    let local_names: Vec<&str> = snap.local.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        local_names,
        vec!["develop", "Alpha", "beta", "topic", "zeta"]
    );

    let remote_names: Vec<&str> = snap.remote.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(remote_names, vec!["origin/Alpha", "origin/z-branch"]);

    let tag_names: Vec<&str> = snap.tags.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(tag_names, vec!["v2.0", "Release-1"]);

    // 2. リモート HEAD が無く init_default_branch がある場合はそちらが先頭
    let mut snap2 = parse_for_each_ref(concat!(
        "*\x1frefs/heads/feature\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/trunk\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/alpha\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
    ));
    snap2.init_default_branch = Some("trunk".to_string());
    sort_snapshot_refs(&mut snap2);
    let local_names2: Vec<&str> = snap2.local.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(local_names2, vec!["trunk", "alpha", "feature"]);

    // 3. いずれも無い場合は main (または master) が先頭
    let snap3 = parse_for_each_ref(concat!(
        "*\x1frefs/heads/feature\x1f1111111\x1f2026/12/01 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/main\x1f2222222\x1f2026/12/02 10:00:00\x1f\x1f\x1f\x1e",
        " \x1frefs/heads/alpha\x1f3333333\x1f2026/12/03 10:00:00\x1f\x1f\x1f\x1e",
    ));
    let local_names3: Vec<&str> = snap3.local.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(local_names3, vec!["main", "alpha", "feature"]);
}

fn make_dummy_item(name: &str) -> RefItem {
    RefItem {
        name: name.to_string(),
        short_hash: "abc1234".to_string(),
        date: "2026/12/01 10:00:00".to_string(),
        is_current: false,
        upstream: None,
        is_gone: false,
        ahead: 0,
        behind: 0,
        is_unpushed_tag: false,
        annotation: None,
    }
}

/// タブごとのスクロール位置保持と、表示件数減少時のクランプ処理を検証する。
#[test]
fn test_tab_scroll_offsets_and_clamp() {
    let mut view = make_test_view();
    view.list_viewport_height = 220.0; // 10 rows visible
    for i in 0..40 {
        view.snapshot
            .local
            .push(make_dummy_item(&format!("feat/{i}")));
    }
    for i in 0..40 {
        view.snapshot
            .tags
            .push(make_dummy_item(&format!("v1.0.{i}")));
    }
    view.rebuild_filtered_indices();

    view.branches_scroll_offset = 240.0;
    let _ = view.update(Message::SwitchTab(ActiveTab::Tags));
    assert_eq!(view.active_tab, ActiveTab::Tags);
    assert_eq!(view.branches_scroll_offset, 240.0);

    view.tags_scroll_offset = 180.0;
    let _ = view.update(Message::SwitchTab(ActiveTab::Branches));
    assert_eq!(view.active_tab, ActiveTab::Branches);
    assert_eq!(view.branches_scroll_offset, 240.0);
    assert_eq!(view.tags_scroll_offset, 180.0);

    // SearchChanged resets only current tab's scroll offset
    let _ = view.update(Message::SearchChanged("feat/1".to_string()));
    assert_eq!(view.branches_scroll_offset, 0.0);
    assert_eq!(view.tags_scroll_offset, 180.0);

    // ClearSearch resets current tab's scroll offset
    view.branches_scroll_offset = 100.0;
    let _ = view.update(Message::ClearSearch);
    assert_eq!(view.branches_scroll_offset, 0.0);

    // ToggleLocal clamps scroll offset when total height shrinks
    view.branches_scroll_offset = 500.0;
    let _ = view.update(Message::ToggleLocal);
    // Only 2 section headers remain (2 * 22 = 44 < viewport 220 -> max_y = 0)
    assert_eq!(view.branches_scroll_offset, 0.0);
}

/// 行右クリックによるコンテキストメニューの表示・クローズのライフサイクルを検証する。
#[test]
fn test_row_right_click_and_context_menu_lifecycle() {
    let mut view = make_test_view();
    let mut tag_item = make_dummy_item("v1.0.0");
    tag_item.annotation = Some("tag note".to_string());
    view.snapshot.tags.push(tag_item);

    let _ = view.update(Message::RowRightClicked(RefSection::Tag, 0));
    assert_eq!(
        view.selected_ref,
        Some((RefSection::Tag, "v1.0.0".to_string()))
    );
    assert_eq!(
        view.context_menu.as_ref().map(|m| m.item_name.as_str()),
        Some("v1.0.0")
    );

    let _ = view.update(Message::SwitchTab(ActiveTab::Tags));
    assert!(view.context_menu.is_none());

    let _ = view.update(Message::RowRightClicked(RefSection::Tag, 0));
    assert!(view.context_menu.is_some());
    let _ = view.update(Message::SearchChanged("v1".to_string()));
    assert!(view.context_menu.is_none());
}

/// アイコン文字列定数が `icons` モジュールの定数と一致することを検証する。
#[test]
fn test_icon_str_constants_match_icons_mod() {
    assert_eq!(ICON_GIT_BRANCH.chars().next(), Some(icons::GIT_BRANCH));
    assert_eq!(
        ICON_CLOUD_DOWNLOAD.chars().next(),
        Some(icons::CLOUD_DOWNLOAD)
    );
    assert_eq!(ICON_REFRESH.chars().next(), Some(icons::REFRESH));
    assert_eq!(ICON_WARNING.chars().next(), Some(icons::WARNING));
    assert_eq!(ICON_TAG.chars().next(), Some(icons::TAG));
    assert_eq!(ICON_CHECK.chars().next(), Some(icons::CHECK));
    assert_eq!(ICON_GLOBE.chars().next(), Some(icons::GLOBE));
    assert_eq!(ICON_INFO.chars().next(), Some(icons::INFO));
    assert_eq!(ICON_CARET_DOWN.chars().next(), Some(icons::CARET_DOWN));
    assert_eq!(ICON_CARET_RIGHT.chars().next(), Some(icons::CARET_RIGHT));
}

/// 大文字小文字を区別しない部分一致検索 `contains_ignore_case` を検証する。
#[test]
fn test_contains_ignore_case() {
    assert!(contains_ignore_case("Feature/Login-UI", ""));
    assert!(contains_ignore_case("Feature/Login-UI", "login"));
    assert!(contains_ignore_case("Feature/Login-UI", "feature/login-ui"));
    assert!(!contains_ignore_case("main", "feature"));
    assert!(!contains_ignore_case("a", "ab"));
    // 非 ASCII フォールバック
    assert!(contains_ignore_case("リリース-Alpha", "リリース-alpha"));
}

/// 長い ref 名の中央省略 `middle_ellipsis` を検証する。
#[test]
fn test_middle_ellipsis() {
    assert_eq!(middle_ellipsis("main", 10), Cow::Borrowed("main"));
    assert_eq!(
        middle_ellipsis("feature/abc", 4),
        Cow::Borrowed("feature/abc")
    );
    // マルチバイト文字でも文字数ベースで高速パス・省略が動作すること
    assert_eq!(
        middle_ellipsis("日本語ブランチ", 7),
        Cow::Borrowed("日本語ブランチ")
    );
    assert_eq!(
        middle_ellipsis("abcdefghijklmnop", 11),
        Cow::Owned::<str>("abcd...mnop".to_string())
    );
    assert_eq!(
        middle_ellipsis("日本語ブランチテスト長い名前", 9),
        Cow::Owned::<str>("日本語...い名前".to_string())
    );
}

/// ref 名の自然順ソート（数値部分を数値として比較）を検証する。
#[test]
fn test_cmp_ref_name_natural_sort() {
    use std::cmp::Ordering;

    // セマンティックバージョン / 数値列の自然順比較
    let mut versions = vec!["v1.10.0", "v2.0", "v1.2.0", "v1.2.10", "v1.2.2"];
    versions.sort_by(|a, b| cmp_ref_name(a, b));
    assert_eq!(
        versions,
        vec!["v1.2.0", "v1.2.2", "v1.2.10", "v1.10.0", "v2.0"]
    );

    // ハイフン区切りブランチ名
    let mut features = vec!["feature-10", "feature-2", "feature-1", "feature-20"];
    features.sort_by(|a, b| cmp_ref_name(a, b));
    assert_eq!(
        features,
        vec!["feature-1", "feature-2", "feature-10", "feature-20"]
    );

    // 先頭ゼロの扱い（数値として同値、タイブレークで元の文字列順）
    assert_eq!(cmp_ref_name("v01", "v1"), Ordering::Less);
    assert_eq!(cmp_ref_name("v1", "v01"), Ordering::Greater);
    assert_eq!(cmp_ref_name("v0", "v00"), Ordering::Less);
    assert_eq!(cmp_ref_name("v01", "v2"), Ordering::Less);
    assert_eq!(cmp_ref_name("v010", "v2"), Ordering::Greater);

    // 大文字・小文字混在（非数値は大文字・小文字非区別、同値時は元の文字列順）
    let mut mixed = vec!["release-10", "Release-2", "release-2", "RELEASE-1"];
    mixed.sort_by(|a, b| cmp_ref_name(a, b));
    assert_eq!(
        mixed,
        vec!["RELEASE-1", "Release-2", "release-2", "release-10"]
    );

    // u128 を超える巨大数字列でもパニックせず桁数・値で安全に比較
    let huge_small = "rel-9999999999999999999999999999999999999999"; // 40桁
    let huge_large = "rel-10000000000000000000000000000000000000000"; // 41桁
    let huge_zero_padded = "rel-00009999999999999999999999999999999999999999";
    assert_eq!(cmp_ref_name(huge_small, huge_large), Ordering::Less);
    assert_eq!(cmp_ref_name(huge_zero_padded, huge_small), Ordering::Less);
    assert_eq!(cmp_ref_name(huge_zero_padded, huge_large), Ordering::Less);

    // 推移律の検証（全ペアで矛盾がないこと）
    let samples = [
        "v01", "v1", "v01a", "v1a", "v1b", "v2", "v10", "v-1", "va", "V1",
    ];
    for &x in &samples {
        assert_eq!(cmp_ref_name(x, x), Ordering::Equal);
        for &y in &samples {
            assert_eq!(cmp_ref_name(x, y), cmp_ref_name(y, x).reverse());
            for &z in &samples {
                if cmp_ref_name(x, y) == Ordering::Less && cmp_ref_name(y, z) == Ordering::Less {
                    assert_eq!(cmp_ref_name(x, z), Ordering::Less, "{x} < {y} < {z}");
                }
            }
        }
    }
}

/// スナップショット内の ref ソート（自然順、タグ降順）を検証する。
#[test]
fn test_sort_snapshot_refs_natural_and_tag_descending() {
    let mut snap = BranchTagSnapshot::default();
    for name in ["feature-10", "feature-2", "main", "alpha"] {
        snap.local.push(make_dummy_item(name));
    }
    for name in ["origin/release-10", "origin/release-2", "origin/main"] {
        snap.remote.push(make_dummy_item(name));
    }
    for name in ["v1.2.0", "v1.10.0", "v2.0", "v0.9.0", "v1.2.1"] {
        snap.tags.push(make_dummy_item(name));
    }

    sort_snapshot_refs(&mut snap);

    let local_names: Vec<&str> = snap.local.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        local_names,
        vec!["main", "alpha", "feature-2", "feature-10"]
    );

    let remote_names: Vec<&str> = snap.remote.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        remote_names,
        vec!["origin/main", "origin/release-2", "origin/release-10"]
    );

    let tag_names: Vec<&str> = snap.tags.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        tag_names,
        vec!["v2.0", "v1.10.0", "v1.2.1", "v1.2.0", "v0.9.0"]
    );
}

/// 作成・リネームモーダル表示中にエラーダイアログが前面に重なって表示・制御されることを検証する。
#[test]
fn test_error_dialog_overlays_create_and_rename_modals() {
    let mut view = make_test_view();
    view.create_dialog = Some(CreateBranchDialogState {
        name: "-bad".to_string(),
        base_ref: "refs/heads/main".to_string(),
        base_tooltip: None,
        switch_after_create: true,
        behind_upstream: None,
        use_upstream: false,
        force_no_track: false,
    });

    // 不正ブランチ名で確定 → create_dialog を維持したまま error_dialog を設定
    let _ = view.update(Message::ConfirmCreateBranch);
    assert!(view.create_dialog.is_some());
    assert!(view.error_dialog.is_some());

    // create_dialog と error_dialog の同時表示状態で view() がパニックしないこと
    let _ = view.view();

    // DismissError 後に error_dialog が閉じ、元の入力モーダルへ復帰できること
    let _ = view.update(Message::DismissError);
    assert!(view.error_dialog.is_none());
    assert!(view.create_dialog.is_some());

    // CreateBranchBaseTooltipLoaded が base_ref 一致時のみ反映されること
    let _ = view.update(Message::CreateBranchBaseTooltipLoaded {
        base_ref: "refs/heads/other".to_string(),
        tooltip: Some("should ignore".to_string()),
    });
    assert_eq!(
        view.create_dialog
            .as_ref()
            .and_then(|d| d.base_tooltip.as_deref()),
        None
    );
    let _ = view.update(Message::CreateBranchBaseTooltipLoaded {
        base_ref: "refs/heads/main".to_string(),
        tooltip: Some(
            "Author: Alice\nHash: abc\nDate: 2026/12/22 10:00:00\nMessage: init".to_string(),
        ),
    });
    assert!(
        view.create_dialog
            .as_ref()
            .and_then(|d| d.base_tooltip.as_deref())
            .is_some()
    );
    let _ = view.view();

    // rename_dialog でも同様に維持・復帰・描画できること
    view.create_dialog = None;
    view.rename_dialog = Some(RenameDialogState {
        old_name: "main".to_string(),
        new_name: "bad..name".to_string(),
    });
    let _ = view.update(Message::ConfirmRenameBranch);
    assert!(view.rename_dialog.is_some());
    assert!(view.error_dialog.is_some());
    let _ = view.view();
    let _ = view.update(Message::DismissError);
    assert!(view.error_dialog.is_none());
    assert!(view.rename_dialog.is_some());
}

/// タグからブランチ作成した際、成功時のみ Branches タブへ切り替わることを検証する。
#[test]
fn test_create_branch_from_tag_switches_to_branches_tab_only_on_success() {
    let mut view = make_test_view();
    view.active_tab = ActiveTab::Tags;
    view.loading = true;

    // 失敗時は Tags タブのまま維持し、error_dialog を設定した上でリフレッシュを開始する
    let prev_req_id = view.request_id;
    let _ = view.update(Message::CreateBranchFinished {
        result: Err("git switch failed".to_string()),
        switch_to_branches: true,
    });
    assert!(view.loading);
    assert_eq!(view.request_id, prev_req_id + 1);
    assert_eq!(view.active_tab, ActiveTab::Tags);
    assert_eq!(view.error_dialog.as_deref(), Some("git switch failed"));

    // 成功時は Branches タブへ切り替わり、リフレッシュを開始する
    view.error_dialog = None;
    let prev_req_id = view.request_id;
    let _ = view.update(Message::CreateBranchFinished {
        result: Ok(()),
        switch_to_branches: true,
    });
    assert!(view.loading);
    assert_eq!(view.request_id, prev_req_id + 1);
    assert_eq!(view.active_tab, ActiveTab::Branches);
    assert!(view.error_dialog.is_none());

    // switch_to_branches が false の場合は現在のタブを維持する
    view.active_tab = ActiveTab::Tags;
    let _ = view.update(Message::CreateBranchFinished {
        result: Ok(()),
        switch_to_branches: false,
    });
    assert_eq!(view.active_tab, ActiveTab::Tags);
}

/// コミット情報のクリップボードコピー用フォーマットを検証する。
#[test]
fn test_format_commit_info() {
    let raw = "0123456789abcdef0123456789abcdef01234567\x1f2026/12/22 10:20:30\x1fAlice <alice@example.com>\x1ffeat: add copy commit info\n";
    let formatted = format_commit_info(raw).expect("should format commit info");
    assert_eq!(
        formatted,
        "Commit: 0123456789abcdef0123456789abcdef01234567\nDate: 2026/12/22 10:20:30\nCommitter: Alice <alice@example.com>\nMessage: feat: add copy commit info"
    );

    assert!(format_commit_info("").is_err());
    assert!(format_commit_info("\n").is_err());
}

/// コミット情報取得に失敗した際にエラーダイアログが設定されることを検証する。
#[test]
fn test_copy_commit_info_loaded_error_sets_dialog() {
    let mut view = make_test_view();
    let _ = view.update(Message::CopyCommitInfoLoaded(Err(
        "failed to read commit".to_string()
    )));
    assert_eq!(view.error_dialog.as_deref(), Some("failed to read commit"));
}

/// コミットのホバーツールチップ文言フォーマットを検証する。
#[test]
fn test_format_commit_tooltip() {
    let raw = "Alice\x1f0123456789abcdef0123456789abcdef01234567\x1f2026/12/22 10:20:30\x1ffeat: tooltip\n";
    let tip = format_commit_tooltip(raw).expect("should format tooltip");
    assert_eq!(
        tip,
        "Author: Alice\nHash: 0123456789abcdef0123456789abcdef01234567\nDate: 2026/12/22 10:20:30\nMessage: feat: tooltip"
    );

    let long_msg = "a".repeat(100);
    let raw_long = format!("Bob\x1fabcdef\x1f2026/12/22 10:20:30\x1f{long_msg}\n");
    let tip_long = format_commit_tooltip(&raw_long).expect("should truncate long subject");
    assert!(tip_long.ends_with(&format!(
        "Message: {}...",
        "a".repeat(BASE_TOOLTIP_MSG_MAX_CHARS)
    )));

    assert!(format_commit_tooltip("").is_none());
    assert!(format_commit_tooltip("Alice\x1f\x1f2026/12/22 10:20:30\x1fmsg\n").is_none());
}

/// ローカルブランチを Push 可能かどうか（リモート有無・HEAD 状態等）の判定を検証する。
#[test]
fn test_can_push_local_branch() {
    use super::view::can_push_local_branch;

    let mut current_tracked = make_dummy_item("main");
    current_tracked.is_current = true;
    current_tracked.upstream = Some("origin/main".to_string());
    assert!(can_push_local_branch(&current_tracked, false));
    assert!(!can_push_local_branch(&current_tracked, true));

    let mut other_tracked = make_dummy_item("develop");
    other_tracked.upstream = Some("origin/develop".to_string());
    assert!(!can_push_local_branch(&other_tracked, false));

    let untracked = make_dummy_item("feature/local-only");
    assert!(can_push_local_branch(&untracked, false));
    assert!(!can_push_local_branch(&untracked, true));

    let mut gone = make_dummy_item("feature/deleted-on-remote");
    gone.is_gone = true;
    gone.upstream = None;
    assert!(can_push_local_branch(&gone, false));
    assert!(!can_push_local_branch(&gone, true));
}

/// ログや変更画面を開く操作ではローディングフラグが立たないことを検証する。
#[test]
fn test_open_log_and_changes_do_not_set_loading() {
    let mut view = make_test_view();
    view.loading = false;

    let _ = view.update(Message::OpenLog("main".to_string()));
    assert!(!view.loading);

    let _ = view.update(Message::OpenChanges);
    assert!(!view.loading);
}

/// 全ブランチ取得設定完了時にローディングフラグが解除されることを検証する。
#[test]
fn test_fetch_all_branches_configured_clears_loading() {
    let mut view = make_test_view();
    view.loading = true;

    let _ = view.update(Message::FetchAllBranchesConfigured(Ok(())));
    assert!(!view.loading);
}

/// セクションヘッダーの行オフセット計算にリモートヘッダー上余白が含まれることを検証する。
#[test]
fn test_section_header_row_offsets_include_top_margin_for_remote_header() {
    let mut view = make_test_view();
    view.active_tab = ActiveTab::Branches;
    view.snapshot.local.push(make_dummy_item("main"));
    view.snapshot.remote.push(make_dummy_item("origin/main"));
    view.rebuild_filtered_indices();

    assert_eq!(view.row_offsets.len(), 5);
    assert_eq!(view.row_offsets[0], 0.0);
    // 先頭見出し（Local Branches）: 28.0
    assert_eq!(view.row_offsets[1] - view.row_offsets[0], HEADER_ROW_HEIGHT);
    // Local アイテム行: 24.0
    assert_eq!(view.row_offsets[2] - view.row_offsets[1], ROW_HEIGHT);
    // 2 つ目の見出し（Remote Branches）: 28.0 + 10.0 = 38.0
    assert_eq!(
        view.row_offsets[3] - view.row_offsets[2],
        HEADER_ROW_HEIGHT + HEADER_TOP_MARGIN
    );
    // Remote アイテム行: 24.0
    assert_eq!(view.row_offsets[4] - view.row_offsets[3], ROW_HEIGHT);
    assert_eq!(
        view.total_cached_height(),
        HEADER_ROW_HEIGHT * 2.0 + HEADER_TOP_MARGIN + ROW_HEIGHT * 2.0
    );

    // 描画がパニックしないことも確認
    let _ = view.view();
}

/// スナップショット再読み込み時にスクロール位置が有効範囲内へクランプされることを検証する。
#[test]
fn test_snapshot_loaded_clamps_scroll_offset() {
    let mut view = make_test_view();
    view.active_tab = ActiveTab::Branches;
    view.list_viewport_height = 220.0;
    view.branches_scroll_offset = 500.0;

    let mut snap = BranchTagSnapshot::default();
    snap.local.push(make_dummy_item("main"));
    let req_id = view.request_id;
    let _ = view.update(Message::SnapshotLoaded {
        request_id: req_id,
        result: Ok(snap),
    });

    assert_eq!(view.branches_scroll_offset, 0.0);
    let _ = view.view();
}

/// `EscapePressed` でエラーダイアログ → コンテキストメニューの順に 1 段階ずつ閉じることを検証する。
#[test]
fn test_escape_closes_overlay_step_by_step() {
    let mut view = make_test_view();
    view.loading = false;
    view.error_dialog = Some("err".to_string());
    view.context_menu = Some(super::ContextMenuState {
        position: iced::Point::new(10.0, 20.0),
        section: RefSection::Local,
        item_name: "main".to_string(),
    });

    let _ = view.update(Message::EscapePressed);
    assert!(view.error_dialog.is_none());
    assert!(view.context_menu.is_some());

    let _ = view.update(Message::EscapePressed);
    assert!(view.context_menu.is_none());
}
