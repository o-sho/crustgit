use std::path::Path;
use std::process::Stdio;

use crate::git::repo::GitRepo;
use crate::views::components::table_utils::measure_text_width;
use crate::views::compute_fixed_virtual_window;

use super::actions::*;
use super::data::*;
use super::update::*;
use super::view::*;
use super::*;

/// 実行マシンの `settings.json` や言語設定に依存しないテスト用 `LogsViewApp` を生成します。
fn new_test_logs_app() -> LogsViewApp {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.lang = crate::i18n::Lang::En;
    app.settings = crate::settings::AppSettings::default();
    app
}

// --- logs.rs 由来テスト ---

/// エクスポート先パスの解決がディレクトリ構造を保持することを検証する。
#[test]
fn test_resolve_export_target_path_preserves_structure() {
    let dest = Path::new("/tmp/export/selected");
    assert_eq!(
        resolve_export_target_path(dest, "src/views/logs.rs").unwrap(),
        dest.join("src/views/logs.rs")
    );
    assert_eq!(
        resolve_export_target_path(dest, "README.md").unwrap(),
        dest.join("README.md")
    );
    assert!(resolve_export_target_path(dest, "../secret.txt").is_err());
    assert!(resolve_export_target_path(dest, "src/../../secret.txt").is_err());
    assert!(resolve_export_target_path(dest, "/etc/passwd").is_err());
    assert!(resolve_export_target_path(dest, "C:\\Windows\\win.ini").is_err());
}

/// Windows 相対パスのバリデーション（不正文字・予約名・パストラバーサル等）を検証する。
#[test]
fn test_validate_windows_rel_path() {
    assert!(validate_windows_rel_path(Path::new("src/views/logs.rs")).is_ok());
    assert!(validate_windows_rel_path(Path::new("CON.txt")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/nul")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/LPT1.log")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/file?.txt")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/file:1.txt")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/trailing.")).is_err());
    assert!(validate_windows_rel_path(Path::new("dir/trailing ")).is_err());
    let long_seg = "a".repeat(256);
    assert!(validate_windows_rel_path(Path::new(&long_seg)).is_err());
}

/// Windows 長大パス接頭辞（`\\?\`）のフォーマット変換を検証する。
#[test]
fn test_format_windows_long_path_str() {
    assert_eq!(
        format_windows_long_path_str(r"C:\Users\sho\export\a.txt"),
        r"\\?\C:\Users\sho\export\a.txt"
    );
    assert_eq!(
        format_windows_long_path_str("C:/Users/sho/export/a.txt"),
        r"\\?\C:\Users\sho\export\a.txt"
    );
    assert_eq!(
        format_windows_long_path_str(r"\\server\share\export\a.txt"),
        r"\\?\UNC\server\share\export\a.txt"
    );
    assert_eq!(
        format_windows_long_path_str(r"\\?\C:\already\prefixed.txt"),
        r"\\?\C:\already\prefixed.txt"
    );
}

/// エクスポート時の I/O エラー詳細メッセージの整形を検証する。
#[test]
fn test_format_export_io_error_detail() {
    let short_path = Path::new(r"C:\out\a.txt");
    let long_str = format!(r"C:\{}", "a/".repeat(130));
    let long_path = Path::new(&long_str);

    let err_206 = format_export_io_error_detail(
        short_path,
        "write",
        Some(206),
        std::io::ErrorKind::Other,
        "filename too long",
    );
    assert!(err_206.contains("MAX_PATH"));

    let err_3_long = format_export_io_error_detail(
        long_path,
        "create directory",
        Some(3),
        std::io::ErrorKind::NotFound,
        "path not found",
    );
    assert!(err_3_long.contains("MAX_PATH"));

    let err_32 = format_export_io_error_detail(
        short_path,
        "write",
        Some(32),
        std::io::ErrorKind::Other,
        "sharing violation",
    );
    assert!(err_32.contains("locked"));

    let err_112 = format_export_io_error_detail(
        short_path,
        "write",
        Some(112),
        std::io::ErrorKind::Other,
        "disk full",
    );
    assert!(err_112.contains("disk space"));

    let err_perm = format_export_io_error_detail(
        short_path,
        "write",
        Some(5),
        std::io::ErrorKind::PermissionDenied,
        "access denied",
    );
    assert!(err_perm.contains("Access denied"));
}

/// コミットファイルのエクスポート処理（単一・複数・エラーケース）を検証する。
#[test]
fn test_export_commit_files_sync_single_multi_and_errors() {
    let root = crate::test_support::TestTempDir::new("crustgit_test_export");
    let repo_dir = root.join("repo");
    std::fs::create_dir_all(repo_dir.join("sub/dir")).unwrap();

    let run_git = |args: &[&str]| -> String {
        let out = crate::git::repo::GitRepo::new(&repo_dir)
            .command(false)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);
    std::fs::write(repo_dir.join("sub/dir/hello.txt"), "hello world\n").unwrap();
    std::fs::write(repo_dir.join("root.txt"), "root body\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "initial"]);
    let head = run_git(&["rev-parse", "HEAD"]);

    // 1. 単一ファイル選択: working_dir からの相対ディレクトリ階層を保持して保存されること
    let dest_single = root.join("out_single");
    let summary = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest_single,
        &["sub/dir/hello.txt".to_string()],
    )
    .expect("single export should succeed");
    assert_eq!(summary.exported_count, 1);
    assert_eq!(summary.failed_count, 0);
    assert_eq!(summary.first_error, None);
    assert_eq!(
        std::fs::read_to_string(dest_single.join("sub/dir/hello.txt")).unwrap(),
        "hello world\n"
    );
    assert!(!dest_single.join("hello.txt").exists());

    // 2. 複数ファイル選択: 相対ディレクトリ階層を保持して保存されること
    let dest_multi = root.join("out_multi");
    let summary = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest_multi,
        &["sub/dir/hello.txt".to_string(), "root.txt".to_string()],
    )
    .expect("multi export should succeed");
    assert_eq!(summary.exported_count, 2);
    assert_eq!(summary.failed_count, 0);
    assert_eq!(
        std::fs::read_to_string(dest_multi.join("sub/dir/hello.txt")).unwrap(),
        "hello world\n"
    );
    assert_eq!(
        std::fs::read_to_string(dest_multi.join("root.txt")).unwrap(),
        "root body\n"
    );

    // 3. 一部失敗（存在しないパス混在）: 成功数・失敗数・最初のエラー詳細が収集されること
    let dest_partial = root.join("out_partial");
    let summary = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest_partial,
        &["missing.txt".to_string(), "root.txt".to_string()],
    )
    .expect("partial export should return Ok with failure counts");
    assert_eq!(summary.exported_count, 1);
    assert_eq!(summary.failed_count, 1);
    assert!(
        summary
            .first_error
            .as_deref()
            .unwrap_or("")
            .contains("missing.txt"),
        "unexpected first_error: {:?}",
        summary.first_error
    );

    // 4. 全件失敗: Err でエラー詳細が返ること
    let dest_fail = root.join("out_fail");
    let err = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest_fail,
        &["does_not_exist.txt".to_string()],
    )
    .expect_err("all-failed export should return Err");
    assert!(err.contains("Failed to export 1 file(s)"));
    assert!(err.contains("does_not_exist.txt"));
}

/// `git cat-file --batch` でバイナリ（NUL・改行含む）・ネストファイルが完全一致し、
/// 途中に存在しないファイルが混ざってもストリーム同期が崩れないことを検証する。
#[test]
fn test_export_commit_files_sync_batch_binary_and_stream_sync() {
    let root = crate::test_support::TestTempDir::new("crustgit_test_export_batch");
    let repo_dir = root.join("repo");
    std::fs::create_dir_all(repo_dir.join("a/b/c")).unwrap();

    let run_git = |args: &[&str]| -> String {
        let out = crate::git::repo::GitRepo::new(&repo_dir)
            .command(false)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "core.autocrlf", "false"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    let binary_bytes: Vec<u8> = vec![0x00, 0x01, b'\r', b'\n', 0xff, 0x00, b'A', b'\n', 0x7f];
    let text_bytes: Vec<u8> = b"line1\nline2\r\nline3\n".to_vec();
    std::fs::write(repo_dir.join("a/b/c/data.bin"), &binary_bytes).unwrap();
    std::fs::write(repo_dir.join("a/text.txt"), &text_bytes).unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "add binary and nested text"]);
    let head = run_git(&["rev-parse", "HEAD"]);

    let dest = root.join("out_batch");
    let summary = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest,
        &[
            "a/b/c/data.bin".to_string(),
            "no/such/file.txt".to_string(),
            "a/text.txt".to_string(),
        ],
    )
    .expect("batch export should succeed with partial failure");

    assert_eq!(summary.exported_count, 2);
    assert_eq!(summary.failed_count, 1);
    assert!(
        summary
            .first_error
            .as_deref()
            .unwrap_or("")
            .contains("no/such/file.txt"),
        "unexpected first_error: {:?}",
        summary.first_error
    );
    assert_eq!(
        std::fs::read(dest.join("a/b/c/data.bin")).unwrap(),
        binary_bytes
    );
    assert_eq!(std::fs::read(dest.join("a/text.txt")).unwrap(), text_bytes);
}

/// 非 blob（tree）や改行を含むパスが混在しても、ストリーム同期を崩さず安全にエラー記録することを検証する。
#[test]
fn test_export_commit_files_sync_skips_non_blob_and_newline_path() {
    let root = crate::test_support::TestTempDir::new("crustgit_test_export_non_blob");
    let repo_dir = root.join("repo");
    std::fs::create_dir_all(repo_dir.join("sub")).unwrap();

    let run_git = |args: &[&str]| -> String {
        let out = crate::git::repo::GitRepo::new(&repo_dir)
            .command(false)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);
    std::fs::write(repo_dir.join("sub/file.txt"), "ok\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "initial"]);
    let head = run_git(&["rev-parse", "HEAD"]);

    let dest = root.join("out_non_blob");
    let summary = export_commit_files_sync(
        &repo_dir,
        &head,
        &dest,
        &[
            "sub".to_string(),
            "bad\npath.txt".to_string(),
            "sub/file.txt".to_string(),
        ],
    )
    .expect("export should succeed for valid blob despite errors");

    assert_eq!(summary.exported_count, 1);
    assert_eq!(summary.failed_count, 2);
    assert_eq!(
        std::fs::read_to_string(dest.join("sub/file.txt")).unwrap(),
        "ok\n"
    );
}

fn make_test_commit(hash: &str, parents: Vec<&str>) -> CommitEntry {
    CommitEntry {
        full_hash: hash.to_string(),
        short_hash: hash.chars().take(7).collect(),
        parents: parents.into_iter().map(str::to_string).collect(),
        refs: Vec::new(),
        subject: "msg".to_string(),
        body: String::new(),
        author_name: "Test".to_string(),
        author_email: "test@example.com".to_string(),
        date: "2026-01-01".to_string(),
    }
}

/// ログ差分表示のリビジョン解決（通常コミット・ルート・マージ・複数選択）を検証する。
#[test]
fn test_resolve_log_diff_revisions_single_root_merge_and_multi() {
    assert!(resolve_log_diff_revisions(&[], false, false).is_none());

    // 1. 単一選択（multi_include_parent に関わらず ^1 -> self、親なし時は EMPTY_TREE_HASH -> self）
    let root = make_test_commit("1111111aaaaaaaa", vec![]);
    for include_parent in [false, true] {
        let res = resolve_log_diff_revisions(&[&root], false, include_parent).unwrap();
        assert_eq!(res.left_rev, crate::git::constants::EMPTY_TREE_HASH);
        assert_eq!(res.right_rev, "1111111aaaaaaaa");
        assert_eq!(res.left_label, "(Empty)");
        assert_eq!(res.right_label, "1111111");
        assert!(!res.remerge_diff);
    }

    // 単一通常コミット（multi_include_parent = false でも ^1 -> self）
    let c2 = make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]);
    for include_parent in [false, true] {
        let res = resolve_log_diff_revisions(&[&c2], false, include_parent).unwrap();
        assert_eq!(res.left_rev, "1111111aaaaaaaa");
        assert_eq!(res.right_rev, "2222222bbbbbbbb");
        assert_eq!(res.left_label, "1111111");
        assert_eq!(res.right_label, "2222222");
        assert!(!res.remerge_diff);
    }

    // 単一マージコミット（merge_manual_only = true）
    let merge = make_test_commit(
        "3333333cccccccc",
        vec!["2222222bbbbbbbb", "9999999dddddddd"],
    );
    let res = resolve_log_diff_revisions(&[&merge], true, false).unwrap();
    assert_eq!(res.left_rev, "2222222bbbbbbbb");
    assert_eq!(res.right_rev, "3333333cccccccc");
    assert_eq!(res.left_label, "2222222");
    assert_eq!(res.right_label, "3333333");
    assert!(res.remerge_diff);

    // 2. 複数選択 + multi_include_parent = false（oldest -> newest）
    let res = resolve_log_diff_revisions(&[&c2, &merge], true, false).unwrap();
    assert_eq!(res.left_rev, "2222222bbbbbbbb");
    assert_eq!(res.right_rev, "3333333cccccccc");
    assert_eq!(res.left_label, "2222222");
    assert_eq!(res.right_label, "3333333");
    assert!(!res.remerge_diff);

    // 複数選択 + multi_include_parent = false で oldest が初回コミットの場合も oldest -> newest
    let res = resolve_log_diff_revisions(&[&root, &c2], false, false).unwrap();
    assert_eq!(res.left_rev, "1111111aaaaaaaa");
    assert_eq!(res.right_rev, "2222222bbbbbbbb");
    assert_eq!(res.left_label, "1111111");
    assert_eq!(res.right_label, "2222222");
    assert!(!res.remerge_diff);

    // 3. 複数選択 + multi_include_parent = true（oldest^1 -> newest、親なし時は EMPTY_TREE_HASH -> newest）
    let res = resolve_log_diff_revisions(&[&c2, &merge], true, true).unwrap();
    assert_eq!(res.left_rev, "1111111aaaaaaaa");
    assert_eq!(res.right_rev, "3333333cccccccc");
    assert_eq!(res.left_label, "1111111");
    assert_eq!(res.right_label, "3333333");
    assert!(!res.remerge_diff);

    let res = resolve_log_diff_revisions(&[&root, &c2], false, true).unwrap();
    assert_eq!(res.left_rev, crate::git::constants::EMPTY_TREE_HASH);
    assert_eq!(res.right_rev, "2222222bbbbbbbb");
    assert_eq!(res.left_label, "(Empty)");
    assert_eq!(res.right_label, "2222222");
    assert!(!res.remerge_diff);

    // 4. SHA-256（64桁）の初回コミットは EMPTY_TREE_HASH_SHA256 を比較元として返す
    let sha256_root_hash = "a".repeat(64);
    let sha256_root = make_test_commit(&sha256_root_hash, vec![]);
    let res = resolve_log_diff_revisions(&[&sha256_root], false, false).unwrap();
    assert_eq!(res.left_rev, crate::git::constants::EMPTY_TREE_HASH_SHA256);
    assert_eq!(res.right_rev, sha256_root_hash);
    assert_eq!(res.left_label, "(Empty)");
    assert_eq!(res.right_label, "aaaaaaa");
    assert!(!res.remerge_diff);
}

/// ログ一覧の仮想スクロールウィンドウ計算の境界値を検証する。
#[test]
fn test_compute_virtual_window_boundaries() {
    // 空リスト
    assert_eq!(
        compute_fixed_virtual_window(0, 22.0, 0.0, 220.0, 3),
        (0, 0, 0.0, 0.0)
    );

    // 先頭付近（1000件, viewport=220px -> 10行+1, overscan=3 -> 0..14）
    let (s, e, top, bot) = compute_fixed_virtual_window(1000, 22.0, 0.0, 220.0, 3);
    assert_eq!((s, e), (0, 14));
    assert_eq!(top, 0.0);
    assert_eq!(bot, (1000 - 14) as f32 * 22.0);

    // 中間付近（offset=220.0 -> first_visible=10, start=7, end=10+11+3=24）
    let (s, e, top, bot) = compute_fixed_virtual_window(1000, 22.0, 220.0, 220.0, 3);
    assert_eq!((s, e), (7, 24));
    assert_eq!(top, 7.0 * 22.0);
    assert_eq!(bot, (1000 - 24) as f32 * 22.0);

    // 末尾付近（範囲外オフセットでもクランプされる）
    let (s, e, top, bot) = compute_fixed_virtual_window(100, 22.0, 5000.0, 220.0, 3);
    assert_eq!(e, 100);
    assert!(s <= e);
    assert_eq!(top, s as f32 * 22.0);
    assert_eq!(bot, 0.0);
}

/// 指定コミットを表示範囲に収めるスクロールオフセット計算を検証する。
#[test]
fn test_compute_commit_scroll_offset() {
    // 空リスト
    assert_eq!(compute_commit_scroll_offset(0, 0, 22.0, 220.0), 0.0);

    // 先頭付近は 0.0 にクランプ
    assert_eq!(compute_commit_scroll_offset(0, 101, 22.0, 220.0), 0.0);
    assert_eq!(compute_commit_scroll_offset(2, 101, 22.0, 220.0), 0.0);

    // 中央（index = 50, total = 101, row = 22.0, vp = 220.0 -> 50*22 - (220-22)/2 = 1100 - 99 = 1001.0）
    assert_eq!(compute_commit_scroll_offset(50, 101, 22.0, 220.0), 1001.0);

    // 末尾付近は max_y = 101*22 - 220 = 2002.0 にクランプ
    assert_eq!(compute_commit_scroll_offset(100, 101, 22.0, 220.0), 2002.0);

    // 全体高さがビューポート以下の場合は 0.0
    assert_eq!(compute_commit_scroll_offset(3, 5, 22.0, 220.0), 0.0);
}

/// 特殊表示モード切替時にフィルタ条件が保存・復元されることを検証する。
#[test]
fn test_special_view_mode_saves_and_restores_filters() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.commits = vec![
        make_test_commit("1111111aaaaaaaa", vec![]),
        make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]),
        make_test_commit("3333333cccccccc", vec!["2222222bbbbbbbb"]),
    ];
    app.commit_selection.selected.insert(1);
    app.commit_selection.last_clicked = Some(1);
    app.commits_scroll_offset_y = 22.0;
    app.limit = 2000;
    app.search_kind = SearchKind::Author;
    app.search_query = "Taro".to_string();
    app.start_date = "2026/01/01".to_string();
    app.end_date = "2026/01/31".to_string();

    // 1. Surrounding 突入で現在の検索・日付フィルタ・上限・選択・スクロール位置が退避されること
    app.enter_special_view_mode(SpecialViewMode::Surrounding("2222222bbbbbbbb".to_string()));
    assert_eq!(
        app.special_mode,
        SpecialViewMode::Surrounding("2222222bbbbbbbb".to_string())
    );
    assert_eq!(app.search_query, "");
    assert_eq!(app.start_date, "");
    assert_eq!(app.end_date, "");
    let saved = app
        .saved_filters
        .as_ref()
        .expect("saved_filters must exist");
    assert_eq!(saved.limit, 2000);
    assert_eq!(saved.selected_hashes, vec!["2222222bbbbbbbb".to_string()]);
    assert_eq!(saved.last_clicked_hash.as_deref(), Some("2222222bbbbbbbb"));
    assert_eq!(saved.scroll_offset_y, 22.0);

    // 2. 特殊モード中は Target / Search / Date 変更メッセージがガードされて無視されること
    let _ = app.update(Message::TargetChanged("other".to_string()));
    let _ = app.update(Message::ShowOutOfScopeToggled(true));
    let _ = app.update(Message::SearchQueryChanged("Hanako".to_string()));
    let _ = app.update(Message::ClearSearch);
    let _ = app.update(Message::OpenDateDialog);
    let _ = app.update(Message::ClearDateFilter);
    assert!(app.date_dialog.is_none());
    assert_eq!(app.search_query, "");
    assert!(app.saved_filters.is_some());

    // 3. 続けて MergedCommits へチェーンしても最初の退避内容が上書きされないこと
    app.enter_special_view_mode(SpecialViewMode::MergedCommits(
        "3333333cccccccc".to_string(),
    ));
    assert_eq!(
        app.special_mode,
        SpecialViewMode::MergedCommits("3333333cccccccc".to_string())
    );
    assert_eq!(
        app.saved_filters.as_ref().unwrap().selected_hashes,
        vec!["2222222bbbbbbbb".to_string()]
    );

    // 4. BackToNormalLogs で退避していたフィルタ・上限が復元され通常モードへ戻ること
    let _ = app.update(Message::BackToNormalLogs);
    assert_eq!(app.special_mode, SpecialViewMode::Normal);
    assert_eq!(app.search_kind, SearchKind::Author);
    assert_eq!(app.search_query, "Taro");
    assert_eq!(app.start_date, "2026/01/01");
    assert_eq!(app.end_date, "2026/01/31");
    assert_eq!(app.limit, 2000);
    assert!(app.saved_filters.is_none());
}

/// ログ再読み込み時の選択コミット・スクロール位置の復元とフォールバックを検証する。
#[test]
fn test_logs_loaded_restore_selection_and_scroll_and_fallback() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.top_pane_height = 220.0;
    app.commits_viewport_height = 220.0;
    let entries: Vec<CommitEntry> = (0..50)
        .map(|i| make_test_commit(&format!("{i:07x}aaaaaaaa"), vec![]))
        .collect();

    // 1. 複数選択とスクロール位置が復元されること
    app.logs_req_id = 10;
    let _ = app.update(Message::LogsLoaded {
        req_id: 10,
        entries: entries.clone(),
        sync_map: HashMap::new(),
        first_parent_hashes: HashSet::new(),
        restore: LogsLoadRestore::RestoreSelection {
            selected_hashes: vec![entries[15].full_hash.clone(), entries[20].full_hash.clone()],
            last_clicked_hash: Some(entries[20].full_hash.clone()),
            scroll_offset_y: 330.0,
        },
    });
    assert_eq!(app.commit_selection.sorted_indices(), vec![15, 20]);
    assert_eq!(app.commit_selection.last_clicked, Some(20));
    assert_eq!(app.commits_scroll_offset_y, 330.0);

    // 2. 復元対象が存在しない場合は先頭(0)とスクロール0.0へフォールバックすること
    app.logs_req_id = 11;
    let _ = app.update(Message::LogsLoaded {
        req_id: 11,
        entries,
        sync_map: HashMap::new(),
        first_parent_hashes: HashSet::new(),
        restore: LogsLoadRestore::RestoreSelection {
            selected_hashes: vec!["deadbeefdeadbeef".to_string()],
            last_clicked_hash: Some("deadbeefdeadbeef".to_string()),
            scroll_offset_y: 330.0,
        },
    });
    assert_eq!(app.commit_selection.sorted_indices(), vec![0]);
    assert_eq!(app.commit_selection.last_clicked, Some(0));
    assert_eq!(app.commits_scroll_offset_y, 0.0);
}

#[test]
fn move_to_parent_commit_selects_in_list_or_falls_back_to_surrounding() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    let parent_hash = "1111111aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let child_hash = "2222222bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let missing_parent_hash = "3333333ccccccccccccccccccccccccccccccccc";
    app.commits = vec![
        make_test_commit(child_hash, vec![parent_hash]),
        make_test_commit(parent_hash, vec![missing_parent_hash]),
    ];
    app.commit_selection.selected.insert(0);
    app.commit_selection.last_clicked = Some(0);
    app.merge_manual_only = true;
    app.context_menu = Some(ContextMenuState::Commit {
        pos: Point::new(10.0, 10.0),
    });

    // 1. 現在の一覧内に親コミットがある場合はその行が単一選択され、通常モードのまま移動する
    let _ = app.update(Message::MoveToParentCommit(parent_hash.to_string()));
    assert!(app.context_menu.is_none());
    assert_eq!(app.special_mode, SpecialViewMode::Normal);
    assert_eq!(app.commit_selection.sorted_indices(), vec![1]);
    assert_eq!(app.commit_selection.last_clicked, Some(1));
    assert!(!app.merge_manual_only);

    // 2. 現在の一覧内に親コミットがない場合は周辺コミット表示モードへフォールバックする
    let _ = app.update(Message::MoveToParentCommit(missing_parent_hash.to_string()));
    assert_eq!(
        app.special_mode,
        SpecialViewMode::Surrounding(missing_parent_hash.to_string())
    );
}

/// 計測幅に基づくテキストの省略表示（`...`）を検証する。
#[test]
fn test_fit_text_with_ellipsis_respects_measured_width() {
    use crate::views::components::table_utils::fit_text_with_ellipsis;
    let font = iced::Font::DEFAULT;
    let size = Pixels(13.0);
    let sample = "gh-161311: Fix introductory text in `collections.abc` and related docs";
    let full_w = measure_text_width(sample, font, size);

    // 十分な幅があれば省略されない
    assert_eq!(
        fit_text_with_ellipsis(sample, full_w + 1.0, font, size),
        sample
    );

    // 狭い幅では "..." 付きになり、結果の描画幅が max_width 以下に収まる
    let target_w = full_w * 0.55;
    let fitted = fit_text_with_ellipsis(sample, target_w, font, size);
    assert!(fitted.ends_with("..."));
    assert!(fitted.len() < sample.len());
    assert!(measure_text_width(&fitted, font, size) <= target_w + 0.01);
}

/// ファイル一覧カラムのダブルクリックによる幅拡張と元幅へのトグル復帰を検証する。
#[test]
fn test_files_col_double_click_expands_and_toggles_back() {
    let mut app = new_test_logs_app();
    app.commit_files = vec![LogFileChange {
        status: "A".to_string(),
        path: "Misc/NEWS.d/next/Core_and_Builtins/2026-11-03-20-28-15.gh-issue-161288.LjkC_U.rst"
            .to_string(),
        old_path: None,
        added: Some(3),
        deleted: Some(0),
        is_binary: false,
        is_submodule: false,
    }];
    app.rebuild_filtered_files_cache();

    assert!(app.files_table_cols.file_col_width.is_none());

    let t0 = std::time::Instant::now();
    let max_w = app.measure_files_col_max_width(FilesColTarget::File);
    let win_w = app.window_width;
    let cursor_x = 100.0;

    // 1回目クリック: ドラッグ開始（まだ自動幅のまま）
    app.files_table_cols
        .on_handle_pressed_at(FilesColTarget::File, cursor_x, win_w, t0, |_| max_w);
    assert!(app.files_table_cols.file_col_width.is_none());

    // 2回目クリック（400ms以内＝ダブルクリック）: 最大幅へ展開
    app.files_table_cols.on_handle_pressed_at(
        FilesColTarget::File,
        cursor_x,
        win_w,
        t0 + std::time::Duration::from_millis(100),
        |_| max_w,
    );
    let expanded = app
        .files_table_cols
        .file_col_width
        .expect("expanded width should be set");
    assert!(expanded > 220.0);

    // 再度ダブルクリック: 自動幅（None）へトグルバック
    let t1 = t0 + std::time::Duration::from_millis(600);
    app.files_table_cols
        .on_handle_pressed_at(FilesColTarget::File, cursor_x, win_w, t1, |_| max_w);
    app.files_table_cols.on_handle_pressed_at(
        FilesColTarget::File,
        cursor_x,
        win_w,
        t1 + std::time::Duration::from_millis(100),
        |_| max_w,
    );
    assert!(app.files_table_cols.file_col_width.is_none());
}

/// ファイルテーブルの各カラム初期幅が潰れない（正の最小幅を持つ）ことを検証する。
#[test]
fn test_files_table_columns_initial_widths_never_collapse() {
    let cols = FilesTableColumns::new(1000.0);
    let (file_w, dir_w, changes_w) = cols.effective_widths(1000.0);
    assert!(file_w > 200.0);
    assert!(dir_w > 300.0);
    assert_eq!(changes_w, 100.0);
    let total = cols.row_total_width(1000.0);
    assert!(total > 800.0 && total <= 1000.0);
}

/// ファイル読み込み中フラグのライフサイクルと、読み込み中のクリック抑止を検証する。
#[test]
fn test_is_loading_files_lifecycle_and_click_blocking() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    assert!(!app.is_loading_files);

    let sample_commit = CommitEntry {
        full_hash: "1111111111111111111111111111111111111111".to_string(),
        short_hash: "1111111".to_string(),
        date: "2026/12/17 10:00:00".to_string(),
        author_name: "Alice".to_string(),
        author_email: "alice@example.com".to_string(),
        subject: "commit 1".to_string(),
        body: String::new(),
        parents: vec![],
        refs: vec![],
    };

    // 1. LogsLoaded でコミットがある場合はファイル取得が始まり is_loading_files == true
    let logs_req = app.logs_req_id;
    let _ = app.update(Message::LogsLoaded {
        req_id: logs_req,
        entries: vec![sample_commit],
        sync_map: HashMap::new(),
        first_parent_hashes: HashSet::new(),
        restore: LogsLoadRestore::SelectIndex(Some(0)),
    });
    assert!(app.is_loading_files);
    let active_files_req = app.files_req_id;

    // 2. ローディング中はファイル行のクリック・右クリックを無視する
    app.commit_files = vec![LogFileChange {
        status: "M".to_string(),
        path: "a.rs".to_string(),
        old_path: None,
        added: Some(1),
        deleted: Some(0),
        is_binary: false,
        is_submodule: false,
    }];
    app.rebuild_filtered_files_cache();
    let _ = app.update(Message::FileClicked(0));
    assert!(app.file_selection.selected.is_empty());
    let _ = app.update(Message::FileRightClicked(0));
    assert!(app.file_selection.selected.is_empty());
    assert!(app.context_menu.is_none());

    // 3. 古い req_id の CommitFilesLoaded は無視され、is_loading_files は true のまま
    let _ = app.update(Message::CommitFilesLoaded {
        req_id: active_files_req - 1,
        files: vec![],
        merged_subs: vec![],
    });
    assert!(app.is_loading_files);

    // 4. 最新の req_id の CommitFilesLoaded で is_loading_files == false に戻りクリック可能になる
    let _ = app.update(Message::CommitFilesLoaded {
        req_id: active_files_req,
        files: vec![LogFileChange {
            status: "M".to_string(),
            path: "b.rs".to_string(),
            old_path: None,
            added: Some(2),
            deleted: Some(1),
            is_binary: false,
            is_submodule: false,
        }],
        merged_subs: vec![],
    });
    assert!(!app.is_loading_files);
    assert_eq!(app.commit_files.len(), 1);
    let _ = app.update(Message::FileClicked(0));
    assert!(app.file_selection.selected.contains(&0));

    // 5. コミット 0 件の LogsLoaded では is_loading_files == false になる
    app.is_loading_files = true;
    let _ = app.update(Message::LogsLoaded {
        req_id: app.logs_req_id,
        entries: vec![],
        sync_map: HashMap::new(),
        first_parent_hashes: HashSet::new(),
        restore: LogsLoadRestore::SelectIndex(Some(0)),
    });
    assert!(!app.is_loading_files);
}

/// ファイル行フォーマットでサブモジュール表示がバイナリ表示より優先されることを検証する。
#[test]
fn test_format_file_row_fields_submodule_takes_priority_over_binary() {
    let f = LogFileChange {
        status: "M".to_string(),
        path: "libs/sub".to_string(),
        old_path: None,
        added: None,
        deleted: None,
        is_binary: true,
        is_submodule: true,
    };
    let (file_name, dir_name, changes_str) = format_file_row_fields(&f);
    assert_eq!(file_name, "sub");
    assert_eq!(dir_name, "libs/");
    assert_eq!(changes_str, "Submodule");
}

/// ファイル一覧のファイル名 / ディレクトリ名ソートとソート解除を検証する。
#[test]
fn test_files_sort_by_file_and_directory_and_clear() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.is_loading_files = false;
    let make = |path: &str| LogFileChange {
        status: "M".to_string(),
        path: path.to_string(),
        old_path: None,
        added: Some(1),
        deleted: Some(0),
        is_binary: false,
        is_submodule: false,
    };
    app.commit_files = vec![
        make("b/alpha.rs"),
        make("a/zebra.rs"),
        make("root.rs"),
        make("a/beta.rs"),
    ];
    app.rebuild_filtered_files_cache();
    assert_eq!(app.cached_filtered_files, vec![0, 1, 2, 3]);

    // File 昇順: alpha.rs (0), beta.rs (3), root.rs (2), zebra.rs (1)
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
    assert_eq!(
        app.file_sort,
        Some((FileSortColumn::File, SortDirection::Asc))
    );
    assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

    // File 降順
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
    assert_eq!(
        app.file_sort,
        Some((FileSortColumn::File, SortDirection::Desc))
    );
    assert_eq!(app.cached_filtered_files, vec![1, 2, 3, 0]);

    // 3回目クリックで解除 (None)
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
    assert_eq!(app.file_sort, None);
    assert_eq!(app.cached_filtered_files, vec![0, 1, 2, 3]);

    // Directory 昇順: "" (2: root.rs), "a" (3: beta.rs, 1: zebra.rs), "b" (0: alpha.rs)
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::Directory));
    assert_eq!(
        app.file_sort,
        Some((FileSortColumn::Directory, SortDirection::Asc))
    );
    assert_eq!(app.cached_filtered_files, vec![2, 3, 1, 0]);

    // 別カラム (File) クリック時は Asc に切り替わる
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
    assert_eq!(
        app.file_sort,
        Some((FileSortColumn::File, SortDirection::Asc))
    );
    assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

    // フィルタ併用時もソート順を維持する ("a/" または "alpha" にマッチ: 0, 1, 3)
    let _ = app.update(Message::FileFilterChanged("a".to_string()));
    assert_eq!(app.cached_filtered_files, vec![0, 3, 1]);
}

/// ファイル一覧の Shift 範囲選択がソート後の表示順に従うことを検証する。
#[test]
fn test_files_shift_selection_follows_sorted_display_order() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.is_loading_files = false;
    let make = |path: &str| LogFileChange {
        status: "M".to_string(),
        path: path.to_string(),
        old_path: None,
        added: Some(1),
        deleted: Some(0),
        is_binary: false,
        is_submodule: false,
    };
    app.commit_files = vec![
        make("b/alpha.rs"), // idx 0
        make("a/zebra.rs"), // idx 1
        make("root.rs"),    // idx 2
        make("a/beta.rs"),  // idx 3
    ];
    app.rebuild_filtered_files_cache();

    // File 昇順 -> 表示順: [0 (alpha.rs), 3 (beta.rs), 2 (root.rs), 1 (zebra.rs)]
    let _ = app.update(Message::FilesSortClicked(FileSortColumn::File));
    assert_eq!(app.cached_filtered_files, vec![0, 3, 2, 1]);

    // 1行目 (orig_idx 0) をクリック後、3行目 (orig_idx 2) を Shift+クリック
    let _ = app.update(Message::FileClicked(0));
    app.modifiers = Modifiers::SHIFT;
    let _ = app.update(Message::FileClicked(2));

    // 表示順で 0..=2 の範囲にある [0, 3, 2] が選択され、idx 1 は含まれない
    assert_eq!(app.file_selection.sorted_indices(), vec![0, 2, 3]);
}

/// 対象ドロップダウンの幅計算が上下限内に収まることを検証する。
#[test]
fn test_compute_target_dropdown_width_bounds() {
    let ja_scope = tr(Lang::Ja, TextKey::ShowOutOfScope);
    let ja_exit = tr(Lang::Ja, TextKey::ExitFocusedView);

    // チェックボックスなし・広幅では上限 360px
    let w_root_wide = compute_target_dropdown_width(1400.0, false, ja_scope, false, ja_exit);
    assert_eq!(w_root_wide, 360.0);

    // チェックボックスあり・広幅では上限 320px
    let w_sub_wide = compute_target_dropdown_width(1400.0, true, ja_scope, false, ja_exit);
    assert_eq!(w_sub_wide, 320.0);

    // 最小ウィンドウ幅 + 日本語チェックボックス + 特殊モードでも折り返さず 120..=320 に収まる
    let w_min = compute_target_dropdown_width(MIN_WINDOW_WIDTH, true, ja_scope, true, ja_exit);
    assert!((120.0..=320.0).contains(&w_min));
}

/// 対象ドロップダウンキャッシュが長いブランチ名を表示用に省略しつつ元の値を保持することを検証する。
#[test]
fn test_target_options_cache_ellipsizes_long_branches_and_preserves_value() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    app.rel_anchor = "crates/crustgit".to_string();

    let long_branch = format!("origin/{}", "a".repeat(120));
    let snap = LogsHeaderSnapshot {
        current_branch: "main".to_string(),
        branches: vec![
            "main".to_string(),
            long_branch.clone(),
            "origin/main".to_string(),
        ],
        ..Default::default()
    };
    let _ = app.update(Message::HeaderLoaded {
        req_id: app.header_req_id,
        snap,
    });

    let main_opt = app
        .cached_target_options
        .iter()
        .find(|o| o.value == "main")
        .expect("main option should exist");
    assert_eq!(main_opt.label, "main");

    let long_opt = app
        .cached_target_options
        .iter()
        .find(|o| o.value == long_branch)
        .expect("long branch option should exist");
    assert_eq!(long_opt.value, long_branch);
    assert!(long_opt.label.ends_with("..."));
    assert!(long_opt.label.len() < long_branch.len());

    let text_max_w = (app.target_dropdown_width - 40.0).max(40.0);
    let measured = measure_text_width(&long_opt.label, app_default_font(), Pixels(13.0));
    assert!(measured <= text_max_w + 0.01);

    // 選択中 Target が長いブランチの場合もキャッシュに省略表示が反映される
    let _ = app.update(Message::TargetChanged(long_branch.clone()));
    assert_eq!(app.cached_selected_target.value, long_branch);
    assert!(app.cached_selected_target.label.ends_with("..."));
}

/// Escape キーでオーバーレイが優先順位どおりに閉じ、リフレッシュを抑止することを検証する。
#[test]
fn test_escape_closes_overlays_in_priority_order_and_blocks_refresh() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    let initial_req_id = app.logs_req_id;

    // 全オーバーレイを開いた状態を作る
    app.context_menu = Some(ContextMenuState::Commit {
        pos: Point::new(10.0, 20.0),
    });
    let _ = app.update(Message::OpenDateDialog);
    let _ = app.update(Message::DatePickerOpen(DatePickerTarget::Start));
    app.action_ctrl
        .open_delete_tag(vec!["v1.0.0".to_string()], app.lang);
    app.result_modal = Some(ResultModalState::new(ActionResultSummary::error(
        "Cherry-pick Result",
        "Conflict",
        None,
    )));
    app.notice_dialog = Some("notice".to_string());

    // モーダル表示中は Refresh (F5) が抑止されること
    assert!(app.has_open_modal());
    let _ = app.update(Message::Refresh);
    assert_eq!(app.logs_req_id, initial_req_id);

    // 1. notice_dialog が最初に閉じる
    let _ = app.update(Message::EscapePressed);
    assert!(app.notice_dialog.is_none());
    assert!(app.result_modal.is_some());

    // 2. result_modal が閉じる
    let _ = app.update(Message::EscapePressed);
    assert!(app.result_modal.is_none());
    assert!(app.action_ctrl.has_open_modal());

    // 3. action_ctrl モーダルが閉じる
    let _ = app.update(Message::EscapePressed);
    assert!(!app.action_ctrl.has_open_modal());
    assert!(
        app.date_dialog
            .as_ref()
            .and_then(|d| d.picker.as_ref())
            .is_some()
    );

    // 3. date_dialog のカレンダーピッカーが閉じる（ダイアログ本体はまだ開いたまま）
    let _ = app.update(Message::EscapePressed);
    assert!(app.date_dialog.is_some());
    assert!(
        app.date_dialog
            .as_ref()
            .and_then(|d| d.picker.as_ref())
            .is_none()
    );

    // 4. date_dialog 本体が閉じる
    let _ = app.update(Message::EscapePressed);
    assert!(app.date_dialog.is_none());
    assert!(app.context_menu.is_some());

    // 5. context_menu が閉じる
    let _ = app.update(Message::EscapePressed);
    assert!(app.context_menu.is_none());
    assert!(!app.has_open_modal());
}

/// Enter キーが他モーダルに干渉せず結果モーダルを閉じることを検証する。
#[test]
fn test_enter_closes_result_modal_without_interfering_with_other_modals() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    let make_result =
        || ResultModalState::new(ActionResultSummary::success("Result", "Done", None, false));

    // notice_dialog 表示中は Enter で result_modal を閉じない
    app.result_modal = Some(make_result());
    app.notice_dialog = Some("error".to_string());
    let _ = app.update(Message::EnterPressed);
    assert!(app.result_modal.is_some());
    assert!(app.notice_dialog.is_some());
    app.notice_dialog = None;

    // action_ctrl モーダル表示中は Enter で result_modal を閉じない
    app.action_ctrl
        .open_delete_tag(vec!["v1.0.0".to_string()], app.lang);
    let _ = app.update(Message::EnterPressed);
    assert!(app.result_modal.is_some());
    assert!(app.action_ctrl.has_open_modal());
    app.action_ctrl.close_modal();

    // date_dialog 表示中は Enter で result_modal を閉じない
    let _ = app.update(Message::OpenDateDialog);
    let _ = app.update(Message::EnterPressed);
    assert!(app.result_modal.is_some());
    assert!(app.date_dialog.is_some());
    app.date_dialog = None;

    // CopyResultSummary で copied フラグが true になること
    assert!(!app.result_modal.as_ref().unwrap().copied);
    let _ = app.update(Message::CopyResultSummary);
    assert!(app.result_modal.as_ref().unwrap().copied);

    // 他モーダル非表示時のみ Enter で result_modal が閉じること
    let _ = app.update(Message::EnterPressed);
    assert!(app.result_modal.is_none());
}

/// ビジーオーバーレイ中の操作ガードとエクスポート完了時のフラグリセットを検証する。
#[test]
fn test_busy_overlay_guards_and_export_finished_resets_flag() {
    let (mut app, _) = LogsViewApp::new(PathBuf::from("."), PathBuf::from("."), None);
    let initial_req_id = app.logs_req_id;

    // 初期状態は busy ではない
    assert!(!app.is_busy());

    // オーバーレイの挙動検証用に通知ダイアログと結果モーダルを用意
    app.notice_dialog = Some("notice".to_string());
    app.result_modal = Some(ResultModalState::new(ActionResultSummary::success(
        "Result", "Done", None, false,
    )));

    // is_exporting == true のとき is_busy() が true になり、各種操作が抑止される
    app.is_exporting = true;
    assert!(app.is_busy());

    let _ = app.update(Message::Refresh);
    assert_eq!(app.logs_req_id, initial_req_id);

    let _ = app.update(Message::EscapePressed);
    assert!(app.notice_dialog.is_some());

    app.notice_dialog = None;
    let _ = app.update(Message::EnterPressed);
    assert!(app.result_modal.is_some());

    // is_busy() == true の状態で view() を呼んでもパニックしない
    let _ = app.view();

    // ExportFinished 受信で is_exporting が false に戻る
    let _ = app.update(Message::ExportFinished(Err("failed".to_string())));
    assert!(!app.is_exporting);
    assert!(!app.is_busy());
}

/// パス検索ツールチップ付きのログ画面がパニックなく描画されることを検証する。
#[test]
fn test_logs_view_renders_with_path_search_tooltip() {
    let mut app = new_test_logs_app();
    app.search_kind = SearchKind::Path;
    let _ = app.view();
}

// --- logs_actions.rs 由来テスト ---

fn dummy_commit(hash: &str) -> CommitEntry {
    CommitEntry {
        full_hash: hash.to_string(),
        short_hash: hash.chars().take(7).collect(),
        parents: Vec::new(),
        refs: Vec::new(),
        subject: String::new(),
        body: String::new(),
        author_name: String::new(),
        author_email: String::new(),
        date: String::new(),
    }
}

/// revert / cherry-pick 実行時の複数コミットの並び順制御を検証する。
#[test]
fn test_order_commits_for_revert_and_cherry_pick() {
    let c1 = dummy_commit("1111111111111111111111111111111111111111");
    let c2 = dummy_commit("2222222222222222222222222222222222222222");
    let c3 = dummy_commit("3333333333333333333333333333333333333333");
    let oldest_to_newest = vec![&c1, &c2, &c3];

    assert_eq!(
        order_commits_for_revert(&oldest_to_newest),
        vec![
            "3333333333333333333333333333333333333333",
            "2222222222222222222222222222222222222222",
            "1111111111111111111111111111111111111111",
        ]
    );
    assert_eq!(
        order_commits_for_cherry_pick(&oldest_to_newest),
        vec![
            "1111111111111111111111111111111111111111",
            "2222222222222222222222222222222222222222",
            "3333333333333333333333333333333333333333",
        ]
    );
}

/// Git シェル経由で実行する実行ファイルパスの正規化を検証する。
#[test]
fn test_normalize_exe_for_git_sh() {
    let p = Path::new(r"C:\Program Files\CrustGit\crustgit.exe");
    assert_eq!(
        normalize_exe_for_git_sh(p),
        "'C:/Program Files/CrustGit/crustgit.exe'"
    );
}

/// 指定コミットが HEAD の first-parent 履歴上にあるかどうかの判定を検証する。
#[test]
fn test_is_on_head_first_parent() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_first_parent");

    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    // M1 (初回コミット)
    std::fs::write(dir.join("a.txt"), "m1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "M1"]);
    let m1 = run(&["rev-parse", "HEAD"]);

    // ブランチ feature 作成 (F1 -> F2)
    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("b.txt"), "f1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "F1"]);
    let f1 = run(&["rev-parse", "HEAD"]);

    std::fs::write(dir.join("b.txt"), "f2\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "F2"]);
    let f2 = run(&["rev-parse", "HEAD"]);

    // main に戻って M2 を作成し、feature を --no-ff でマージ
    run(&["checkout", "main"]);
    std::fs::write(dir.join("a.txt"), "m2\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "M2"]);
    let m2 = run(&["rev-parse", "HEAD"]);

    run(&["merge", "--no-ff", "feature", "-m", "Merge feature"]);
    let merge_head = run(&["rev-parse", "HEAD"]);

    assert!(is_on_head_first_parent(&dir, &merge_head));
    assert!(is_on_head_first_parent(&dir, &m2));
    assert!(is_on_head_first_parent(&dir, &m1));
    assert!(!is_on_head_first_parent(&dir, &f2));
    assert!(!is_on_head_first_parent(&dir, &f1));
}

/// 前進・分岐した履歴における HEAD first-parent 判定を検証する。
#[test]
fn test_is_on_head_first_parent_forward_and_diverged() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_first_parent_fwd");

    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    // M0 -> feature(F1)
    //    -> M1 -> M2 -> Merge(M2 + F1) の履歴を作成
    std::fs::write(dir.join("a.txt"), "m0\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "M0"]);
    let m0 = run(&["rev-parse", "HEAD"]);

    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("b.txt"), "f1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "F1"]);
    let f1 = run(&["rev-parse", "HEAD"]);

    run(&["checkout", "main"]);
    std::fs::write(dir.join("a.txt"), "m1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "M1"]);
    let m1 = run(&["rev-parse", "HEAD"]);

    std::fs::write(dir.join("a.txt"), "m2\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "M2"]);
    let m2 = run(&["rev-parse", "HEAD"]);

    run(&["merge", "--no-ff", "feature", "-m", "Merge feature"]);
    let merge_head = run(&["rev-parse", "HEAD"]);

    // 別ブランチとして分岐するコミット D1 を M1 から作成
    run(&["checkout", "-b", "diverged", &m1]);
    std::fs::write(dir.join("c.txt"), "d1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "D1"]);
    let d1 = run(&["rev-parse", "HEAD"]);

    // main を M1 に Reset して、分岐していない前方コミットへの判定を確認する
    run(&["checkout", "main"]);
    run(&["reset", "--hard", &m1]);

    // M1(HEAD) から見て本線上の前方コミット (M2, merge_head) は true
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&m1)),
        (true, true, true)
    );
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&m2)),
        (false, false, true)
    );
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&merge_head)),
        (false, false, true)
    );
    assert!(is_on_head_first_parent(&dir, &m2));
    assert!(is_on_head_first_parent(&dir, &merge_head));
    assert!(is_on_head_first_parent(&dir, &m0));

    // サイドブランチ上の F1（M0 から分岐し M1 の祖先でも子孫でもない）は false
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&f1)),
        (false, false, false)
    );
    assert!(!is_on_head_first_parent(&dir, &f1));

    // 複数選択: 空キーは安全側 (false, true, false)
    assert_eq!(compute_ancestor_cache(&dir, &[]), (false, true, false));
    // 複数選択: すべて祖先 (m0, m1) -> (true, true, false)
    assert_eq!(
        compute_ancestor_cache(&dir, &[m0.clone(), m1.clone()]),
        (true, true, false)
    );
    // 複数選択: 祖先と非祖先の混在 (m0, f1) -> (false, true, false)
    assert_eq!(
        compute_ancestor_cache(&dir, &[m0.clone(), f1.clone()]),
        (false, true, false)
    );
    // 複数選択: すべて非祖先 (f1, m2) -> (false, false, false)
    assert_eq!(
        compute_ancestor_cache(&dir, &[f1.clone(), m2.clone()]),
        (false, false, false)
    );

    // さらに main を分岐状態 (D1) へ進めた場合、M2 / merge_head へは分岐しているため false
    run(&["reset", "--hard", &d1]);
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&m2)),
        (false, false, false)
    );
    assert_eq!(
        compute_ancestor_cache(&dir, std::slice::from_ref(&merge_head)),
        (false, false, false)
    );
    assert!(!is_on_head_first_parent(&dir, &m2));
    assert!(!is_on_head_first_parent(&dir, &merge_head));
}

/// `invalidate_cache` がログ画面のキャッシュ状態を正しく破棄することを検証する。
#[test]
fn test_invalidate_cache() {
    let mut ctrl = LogsActionController::new();
    assert!(!ctrl.is_ancestor_cache_ready());
    assert!(ctrl.cached_any_ancestor());

    ctrl.apply_ancestor_cache(vec!["abc123".to_string()], true, false, true);
    assert!(ctrl.is_ancestor_cache_ready());

    ctrl.invalidate_cache();

    assert!(!ctrl.is_ancestor_cache_ready());
    assert!(ctrl.cached_ancestor_key().is_empty());
    assert!(!ctrl.cached_all_ancestors());
    assert!(ctrl.cached_any_ancestor());
    assert!(!ctrl.cached_single_on_first_parent());

    ctrl.apply_ancestor_cache(vec!["def456".to_string()], true, true, false);
    assert!(ctrl.is_ancestor_cache_ready());
    assert_eq!(ctrl.cached_ancestor_key(), ["def456"]);
    assert!(ctrl.cached_all_ancestors());
    assert!(ctrl.cached_any_ancestor());
    assert!(!ctrl.cached_single_on_first_parent());
}

// --- logs_data.rs 由来テスト ---

/// decoration 文字列から ref バッジ（HEAD / ブランチ / リモート / タグ）のパースを検証する。
#[test]
fn test_parse_ref_badges() {
    let badges = parse_ref_badges(
        "HEAD -> refs/heads/v1, tag: refs/tags/v1, refs/heads/feature/foo, refs/remotes/origin/main, refs/remotes/origin/HEAD",
    );
    assert_eq!(
        badges,
        vec![
            RefBadge::Tag("v1".to_string()),
            RefBadge::Remote("origin/main".to_string()),
        ]
    );
    // 未修飾トークンやタグプレフィックスなしのローカルブランチも無視されること
    let badges2 = parse_ref_badges(
        "HEAD, HEAD -> refs/heads/main, refs/remotes/origin/HEAD, tag: refs/tags/v1.0.0, tag: v1.0.1, dev, feature/bar, origin/main",
    );
    assert_eq!(
        badges2,
        vec![
            RefBadge::Tag("v1.0.0".to_string()),
            RefBadge::Tag("v1.0.1".to_string()),
        ]
    );
}

/// 複数行メッセージやマージコミットを含む `git log` 出力のパースを検証する。
#[test]
fn test_parse_commit_log_output_multiline_and_merge() {
    let rec1 = b"1111111111111111111111111111111111111111\x1f0000000000000000000000000000000000000000 2222222222222222222222222222222222222222\x1fHEAD -> refs/heads/main, refs/remotes/origin/main, tag: refs/tags/v2.0\x1fMerge branch 'feat'\x1fline1\nline2\n\x1fAlice\x1falice@example.com\x1f2026/11/29 12:00:00\0";
    let entries = parse_commit_log_output(rec1);
    assert_eq!(entries.len(), 1);
    let e = &entries[0];
    assert_eq!(e.full_hash, "1111111111111111111111111111111111111111");
    assert_eq!(e.short_hash, "1111111");
    assert!(e.is_merge());
    assert_eq!(e.parents.len(), 2);
    assert_eq!(e.body, "line1\nline2");
    assert_eq!(
        e.refs,
        vec![
            RefBadge::Remote("origin/main".to_string()),
            RefBadge::Tag("v2.0".to_string()),
        ]
    );
}

/// マージ解決コミットの変更ファイル取得に remerge diff が使われることを検証する。
#[test]
fn test_fetch_merge_resolution_file_changes_uses_remerge_diff() {
    let base = crate::test_support::TestTempDir::new("crustgit_test_remerge_list");

    let git = |args: &[&str]| {
        let out = GitRepo::new(&base)
            .command(false)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("git command should run");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    std::fs::write(base.join("auto.txt"), "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n").unwrap();
    std::fs::write(base.join("conflict.txt"), "a\nb\nc\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "base"]);

    git(&["checkout", "-b", "side"]);
    std::fs::write(
        base.join("auto.txt"),
        "1\n2\n3\n4\n5\n6\n7\n8\n9\n10-side\n",
    )
    .unwrap();
    std::fs::write(base.join("conflict.txt"), "a\nb-side\nc\n").unwrap();
    git(&["commit", "-am", "side"]);

    git(&["checkout", "main"]);
    std::fs::write(
        base.join("auto.txt"),
        "1-main\n2\n3\n4\n5\n6\n7\n8\n9\n10\n",
    )
    .unwrap();
    std::fs::write(base.join("conflict.txt"), "a\nb-main\nc\n").unwrap();
    git(&["commit", "-am", "main"]);

    let _ = GitRepo::new(&base)
        .command(false)
        .args(["merge", "side"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    std::fs::write(base.join("conflict.txt"), "a\nb-resolved\nc\n").unwrap();
    git(&["add", "conflict.txt"]);
    git(&["commit", "--no-edit"]);

    let merge_hash = git(&["rev-parse", "HEAD"]).trim().to_string();
    let changes = fetch_merge_resolution_file_changes(&base, &merge_hash)
        .expect("fetch_merge_resolution_file_changes should succeed");

    // 自動マージのみの auto.txt は除外され、手動解決した conflict.txt のみが取得されること
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "conflict.txt");
    assert_eq!(changes[0].status, "M");
    assert_eq!(changes[0].added, Some(1));
    assert_eq!(changes[0].deleted, Some(5));
}

/// `git diff-tree` 出力からのリネームおよびバイナリファイル変更のパースを検証する。
#[test]
fn test_parse_diff_tree_outputs_rename_and_binary() {
    let ns = b"R100\0old/file.rs\0new/file.rs\0M\0assets/logo.png\0";
    let num = b"10\t2\t\0old/file.rs\0new/file.rs\0-\t-\tassets/logo.png\0";
    let subs = HashSet::new();

    let changes = parse_diff_tree_outputs(ns, num, &subs);
    assert_eq!(changes.len(), 2);

    assert_eq!(changes[0].status, "R");
    assert_eq!(changes[0].old_path.as_deref(), Some("old/file.rs"));
    assert_eq!(changes[0].path, "new/file.rs");
    assert_eq!(changes[0].added, Some(10));
    assert_eq!(changes[0].deleted, Some(2));
    assert!(!changes[0].is_binary);

    assert_eq!(changes[1].status, "M");
    assert_eq!(changes[1].path, "assets/logo.png");
    assert_eq!(changes[1].added, None);
    assert_eq!(changes[1].deleted, None);
    assert!(changes[1].is_binary);
}

/// remerge diff の変更ファイル正規化（コンフリクト接尾辞の除去と重複マージ）を検証する。
#[test]
fn test_normalize_remerge_file_changes_strips_conflict_suffixes_and_merges() {
    let input = vec![
        LogFileChange {
            status: "R".to_string(),
            path: "libs/sub".to_string(),
            old_path: Some("libs/sub~90aeae2 (m)".to_string()),
            added: Some(0),
            deleted: Some(0),
            is_binary: false,
            is_submodule: true,
        },
        LogFileChange {
            status: "D".to_string(),
            path: "libs/sub~1111111 (feat)".to_string(),
            old_path: None,
            added: Some(0),
            deleted: Some(1),
            is_binary: false,
            is_submodule: true,
        },
        LogFileChange {
            status: "D".to_string(),
            path: "docs/conflict.txt~HEAD".to_string(),
            old_path: None,
            added: Some(0),
            deleted: Some(2),
            is_binary: false,
            is_submodule: false,
        },
        LogFileChange {
            status: "A".to_string(),
            path: "docs/conflict.txt".to_string(),
            old_path: None,
            added: Some(3),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        },
        LogFileChange {
            status: "M".to_string(),
            path: "docs/notes~1.txt".to_string(),
            old_path: None,
            added: Some(1),
            deleted: Some(0),
            is_binary: false,
            is_submodule: false,
        },
        LogFileChange {
            status: "M".to_string(),
            path: "backup.txt~".to_string(),
            old_path: None,
            added: Some(1),
            deleted: Some(1),
            is_binary: false,
            is_submodule: false,
        },
    ];

    let out = normalize_remerge_file_changes(input);
    assert_eq!(out.len(), 4);

    assert_eq!(out[0].path, "libs/sub");
    assert_eq!(out[0].status, "M");
    assert_eq!(out[0].old_path, None);
    assert!(out[0].is_submodule);
    assert_eq!(out[0].added, Some(0));
    assert_eq!(out[0].deleted, Some(1));

    assert_eq!(out[1].path, "docs/conflict.txt");
    assert_eq!(out[1].status, "M");
    assert_eq!(out[1].added, Some(3));
    assert_eq!(out[1].deleted, Some(2));

    assert_eq!(out[2].path, "docs/notes~1.txt");
    assert_eq!(out[3].path, "backup.txt~");
}

/// `raw -z` からサブモジュールパス抽出時に、ハッシュ文字列への誤一致（衝突）を無視することを検証する。
#[test]
fn test_parse_submodule_paths_from_raw_z_ignores_hash_collision() {
    let raw = b":100644 100644 abc160000def def160000abc M\0src/main.rs\0:160000 160000 1111111 2222222 M\0libs/sub\0";
    let subs = parse_submodule_paths_from_raw_z(raw);
    assert!(!subs.contains("src/main.rs"));
    assert!(subs.contains("libs/sub"));
}

fn make_dummy_commit(full_hash: &str) -> CommitEntry {
    CommitEntry {
        full_hash: full_hash.to_string(),
        short_hash: to_short_hash(full_hash),
        parents: Vec::new(),
        refs: Vec::new(),
        subject: String::new(),
        body: String::new(),
        author_name: String::new(),
        author_email: String::new(),
        date: String::new(),
    }
}

/// 対象コミット前後を結合した際に中心インデックスが正しく返ることを検証する。
#[test]
fn test_combine_surrounding_commits_returns_center_idx() {
    let newer = vec![
        make_dummy_commit("aaaaaaa111111111111111111111111111111111"),
        make_dummy_commit("bbbbbbb222222222222222222222222222222222"),
    ];
    let center_hash = "ccccccc333333333333333333333333333333333";
    let older = vec![
        make_dummy_commit(center_hash),
        make_dummy_commit("ddddddd444444444444444444444444444444444"),
    ];

    let (combined, center_idx) = combine_surrounding_commits(newer, older, center_hash);
    assert_eq!(combined.len(), 4);
    assert_eq!(center_idx, Some(2));
    assert_eq!(combined[2].full_hash, center_hash);
}

/// 対象コミットが見つからない場合に `combine_surrounding_commits` が None を返すことを検証する。
#[test]
fn test_combine_surrounding_commits_missing_center_returns_none() {
    let newer = vec![make_dummy_commit(
        "aaaaaaa111111111111111111111111111111111",
    )];
    let older = vec![make_dummy_commit(
        "ddddddd444444444444444444444444444444444",
    )];

    let (combined, center_idx) =
        combine_surrounding_commits(newer, older, "ccccccc333333333333333333333333333333333");
    assert_eq!(combined.len(), 2);
    assert_eq!(center_idx, None);
}

/// `LogFileChange::is_deleted` が削除系ステータスを正しく判定することを検証する。
#[test]
fn test_log_file_change_is_deleted() {
    let make = |status: &str| LogFileChange {
        status: status.to_string(),
        path: "a.txt".to_string(),
        old_path: None,
        added: None,
        deleted: None,
        is_binary: false,
        is_submodule: false,
    };
    assert!(make("D").is_deleted());
    assert!(make("DD").is_deleted());
    assert!(!make("M").is_deleted());
    assert!(!make("MD").is_deleted());
    assert!(!make("").is_deleted());
}

/// マージコミットの変更ファイル一覧取得を検証する。
#[test]
fn test_fetch_commit_file_changes_merge_commit() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_merge");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("base.txt"), "base\n").unwrap();
    run_git(&["add", "base.txt"]);
    run_git(&["commit", "-m", "initial"]);

    run_git(&["checkout", "-b", "feat"]);
    std::fs::write(repo_dir.join("feat_a.txt"), "a1\na2\n").unwrap();
    std::fs::write(repo_dir.join("feat_b.txt"), "b1\n").unwrap();
    run_git(&["add", "feat_a.txt", "feat_b.txt"]);
    run_git(&["commit", "-m", "feat commit"]);

    run_git(&["checkout", "main"]);
    run_git(&["merge", "--no-ff", "feat", "-m", "Merge feat"]);
    let merge_hash = run_git(&["rev-parse", "HEAD"]);

    let changes = fetch_commit_file_changes(&repo_dir, &[merge_hash], false).unwrap();

    assert_eq!(changes.len(), 2);
    let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    assert!(paths.contains(&"feat_a.txt"));
    assert!(paths.contains(&"feat_b.txt"));
    assert_eq!(changes[0].status, "A");
}

/// コンフリクト解決済みマージコミットで変更ファイルが重複なく取得されることを検証する。
#[test]
fn test_fetch_commit_file_changes_conflict_resolved_merge_no_duplicates() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_merge_conflict");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("shared.txt"), "base\n").unwrap();
    run_git(&["add", "shared.txt"]);
    run_git(&["commit", "-m", "initial"]);

    run_git(&["checkout", "-b", "feat"]);
    std::fs::write(repo_dir.join("shared.txt"), "feat\n").unwrap();
    run_git(&["add", "shared.txt"]);
    run_git(&["commit", "-m", "feat edit"]);

    run_git(&["checkout", "main"]);
    std::fs::write(repo_dir.join("shared.txt"), "main\n").unwrap();
    run_git(&["add", "shared.txt"]);
    run_git(&["commit", "-m", "main edit"]);

    // コンフリクトを発生させて手動解消してコミットする
    let merge_out = crate::git::command::new_bare_git_command()
        .current_dir(&repo_dir)
        .args(["merge", "--no-ff", "feat"])
        .output()
        .unwrap();
    assert!(!merge_out.status.success());

    std::fs::write(repo_dir.join("shared.txt"), "resolved\n").unwrap();
    run_git(&["add", "shared.txt"]);
    run_git(&["commit", "-m", "Merge feat with conflict resolution"]);
    let merge_hash = run_git(&["rev-parse", "HEAD"]);

    let changes = fetch_commit_file_changes(&repo_dir, &[merge_hash], false).unwrap();

    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "shared.txt");
    assert_eq!(changes[0].status, "M");
}

/// 複数コミット選択時の変更ファイル取得（2点比較 vs 親コミット含有）の違いを検証する。
#[test]
fn test_fetch_commit_file_changes_multi_commit_two_point_vs_include_parent() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_multi_diff");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("base.txt"), "0\n").unwrap();
    run_git(&["add", "base.txt"]);
    run_git(&["commit", "-m", "c1"]);

    std::fs::write(repo_dir.join("oldest.txt"), "1\n").unwrap();
    run_git(&["add", "oldest.txt"]);
    run_git(&["commit", "-m", "c2"]);
    let c2 = run_git(&["rev-parse", "HEAD"]);

    std::fs::write(repo_dir.join("newest.txt"), "2\n").unwrap();
    run_git(&["add", "newest.txt"]);
    run_git(&["commit", "-m", "c3"]);
    let c3 = run_git(&["rev-parse", "HEAD"]);

    // 純粋な 2 点間（c2 -> c3）: newest.txt のみ
    let two_point = fetch_commit_file_changes(&repo_dir, &[c2.clone(), c3.clone()], false).unwrap();
    assert_eq!(two_point.len(), 1);
    assert_eq!(two_point[0].path, "newest.txt");

    // 直前のコミットからの差分も含める（c2^1 -> c3）: oldest.txt と newest.txt
    let with_parent = fetch_commit_file_changes(&repo_dir, &[c2, c3], true).unwrap();

    let paths: Vec<&str> = with_parent.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, vec!["newest.txt", "oldest.txt"]);
}

/// first-parent ハッシュ集合の取得結果を検証する。
#[test]
fn test_fetch_first_parent_hashes() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_first_parent");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("a.txt"), "1\n").unwrap();
    run_git(&["add", "a.txt"]);
    run_git(&["commit", "-m", "c1"]);
    let c1 = run_git(&["rev-parse", "HEAD"]);

    run_git(&["checkout", "-b", "feat"]);
    std::fs::write(repo_dir.join("b.txt"), "2\n").unwrap();
    run_git(&["add", "b.txt"]);
    run_git(&["commit", "-m", "feat1"]);
    let f1 = run_git(&["rev-parse", "HEAD"]);

    run_git(&["checkout", "main"]);
    run_git(&["merge", "--no-ff", "feat", "-m", "merge feat"]);
    let m1 = run_git(&["rev-parse", "HEAD"]);

    let fp = fetch_first_parent_hashes(&repo_dir, "main", None);
    let fp_limited = fetch_first_parent_hashes(&repo_dir, "main", Some(1));

    assert!(fp.contains(&m1));
    assert!(fp.contains(&c1));
    assert!(!fp.contains(&f1));

    assert!(fp_limited.contains(&m1));
    assert!(!fp_limited.contains(&c1));
    assert!(!fp_limited.contains(&f1));
}

/// ハッシュ接頭辞検索および取得上限を超えるコミットの検索を検証する。
#[test]
fn test_fetch_commit_logs_hash_search_prefix_and_beyond_limit() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_hash_search");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    let mut hashes = Vec::new();
    for i in 1..=5 {
        std::fs::write(repo_dir.join("file.txt"), format!("v{i}\n")).unwrap();
        run_git(&["add", "file.txt"]);
        run_git(&["commit", "-m", &format!("commit {i}")]);
        hashes.push(run_git(&["rev-parse", "HEAD"]));
    }

    // 別ブランチのみに存在するコミットを作成
    run_git(&["checkout", "-b", "side"]);
    std::fs::write(repo_dir.join("side.txt"), "side\n").unwrap();
    run_git(&["add", "side.txt"]);
    run_git(&["commit", "-m", "side only"]);
    let side_hash = run_git(&["rev-parse", "HEAD"]);
    run_git(&["checkout", "main"]);

    // 1. limit=2 より古い初回コミットを短縮ハッシュ（7桁）とフルハッシュで検索できること
    let oldest_full = &hashes[0];
    let oldest_short = &oldest_full[..7];
    let res_short = fetch_commit_logs(
        &repo_dir,
        "main",
        2,
        None,
        None,
        SearchKind::Hash,
        oldest_short,
        true,
        None,
    )
    .unwrap();
    assert_eq!(res_short.len(), 1);
    assert_eq!(res_short[0].full_hash, *oldest_full);

    let res_full = fetch_commit_logs(
        &repo_dir,
        "main",
        2,
        None,
        None,
        SearchKind::Hash,
        oldest_full,
        true,
        None,
    )
    .unwrap();
    assert_eq!(res_full.len(), 1);
    assert_eq!(res_full[0].full_hash, *oldest_full);

    // 2. ハッシュ途中の文字列（先頭不一致）ではヒットしないこと
    let middle_slice = &hashes[4][8..15];
    if !hashes.iter().any(|h| h.starts_with(middle_slice)) {
        let res_mid = fetch_commit_logs(
            &repo_dir,
            "main",
            10,
            None,
            None,
            SearchKind::Hash,
            middle_slice,
            true,
            None,
        )
        .unwrap();
        assert!(
            res_mid.is_empty(),
            "middle substring {middle_slice} should not match"
        );
    }

    // 3. 別ブランチのみのコミットは main からはヒットしないこと
    let res_side = fetch_commit_logs(
        &repo_dir,
        "main",
        10,
        None,
        None,
        SearchKind::Hash,
        &side_hash[..7],
        true,
        None,
    )
    .unwrap();
    assert!(res_side.is_empty());

    // 4. 非16進数クエリではヒットしないこと
    let res_non_hex = fetch_commit_logs(
        &repo_dir,
        "main",
        10,
        None,
        None,
        SearchKind::Hash,
        "HEAD",
        true,
        None,
    )
    .unwrap();
    assert!(res_non_hex.is_empty());
}

/// 同名タグが存在する場合でもブランチ解決でブランチ（`refs/heads/`）が優先されることを検証する。
#[test]
fn test_resolve_branch_full_ref_prefers_branch_over_same_name_tag() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_same_name_ref");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "tagged commit"]);
    let tag_hash = run_git(&["rev-parse", "HEAD"]);
    run_git(&["tag", "v1"]);

    run_git(&["checkout", "-b", "v1"]);
    std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "branch commit"]);
    let branch_hash = run_git(&["rev-parse", "HEAD"]);

    assert_ne!(tag_hash, branch_hash);
    assert_eq!(resolve_branch_full_ref(&repo_dir, "v1"), "refs/heads/v1");
    assert_eq!(resolve_branch_full_ref(&repo_dir, "HEAD"), "HEAD");
    assert_eq!(resolve_branch_full_ref(&repo_dir, ""), "HEAD");
    assert_eq!(
        resolve_branch_full_ref(&repo_dir, "refs/tags/v1"),
        "refs/tags/v1"
    );
    assert_eq!(
        resolve_branch_full_ref(&repo_dir, &branch_hash),
        branch_hash
    );

    assert_eq!(
        resolve_ref_full_hash(&repo_dir, "v1").as_deref(),
        Some(branch_hash.as_str())
    );

    let entries = fetch_commit_logs(
        &repo_dir,
        "v1",
        10,
        None,
        None,
        SearchKind::Message,
        "",
        true,
        None,
    )
    .unwrap();
    assert_eq!(
        entries.first().map(|e| e.full_hash.as_str()),
        Some(branch_hash.as_str())
    );
}

/// リモート ref 判定が完全修飾名・短縮名の両方を正しく扱うことを検証する。
#[test]
fn test_is_remote_ref_handles_full_and_short_refs() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_is_remote_ref");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "initial"]);
    let head_hash = run_git(&["rev-parse", "HEAD"]);
    run_git(&["tag", "v1"]);
    run_git(&["update-ref", "refs/remotes/origin/main", &head_hash]);

    assert!(is_remote_ref(&repo_dir, "refs/remotes/origin/main"));
    assert!(is_remote_ref(&repo_dir, "origin/main"));
    assert!(!is_remote_ref(&repo_dir, "refs/heads/main"));
    assert!(!is_remote_ref(&repo_dir, "refs/tags/v1"));
}

/// 同名タグがある状況での upstream ブランチ解決を検証する。
#[test]
fn test_resolve_upstream_branch_with_same_name_tag() {
    let base_dir = crate::test_support::TestTempDir::new("crustgit_test_upstream_same_name");
    let remote_dir = base_dir.join("remote.git");
    let repo_dir = base_dir.join("local");
    std::fs::create_dir_all(&remote_dir).unwrap();
    std::fs::create_dir_all(&repo_dir).unwrap();

    let run_git = |cwd: &Path, args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&remote_dir, &["init", "--bare", "-b", "main"]);
    run_git(&repo_dir, &["init", "-b", "main"]);
    run_git(&repo_dir, &["config", "user.name", "Test User"]);
    run_git(&repo_dir, &["config", "user.email", "test@example.com"]);
    run_git(
        &repo_dir,
        &["remote", "add", "origin", remote_dir.to_str().unwrap()],
    );

    std::fs::write(repo_dir.join("file.txt"), "tagged\n").unwrap();
    run_git(&repo_dir, &["add", "file.txt"]);
    run_git(&repo_dir, &["commit", "-m", "tagged commit"]);
    // 別コミットを指す同名タグ `main` を作成
    run_git(&repo_dir, &["tag", "main"]);

    std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
    run_git(&repo_dir, &["add", "file.txt"]);
    run_git(&repo_dir, &["commit", "-m", "branch commit"]);
    run_git(
        &repo_dir,
        &["push", "-u", "origin", "refs/heads/main:refs/heads/main"],
    );

    assert_eq!(
        resolve_upstream_branch(&repo_dir, "main"),
        Some("origin/main".to_string())
    );
    assert_eq!(
        resolve_upstream_branch(&repo_dir, "refs/heads/main"),
        Some("origin/main".to_string())
    );
    assert_eq!(
        resolve_upstream_branch(&repo_dir, "refs/remotes/origin/main"),
        Some("origin/main".to_string())
    );
}

/// 同名タグが存在するリポジトリでのログヘッダースナップショット取得を検証する。
#[test]
fn test_fetch_logs_header_snapshot_branches_with_same_name_tag() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_snapshot_same_name_tag");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "initial commit"]);
    let base_hash = run_git(&["rev-parse", "HEAD"]);
    run_git(&["tag", "v1"]);

    run_git(&["checkout", "-b", "v1"]);
    std::fs::write(repo_dir.join("file.txt"), "branch\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "branch commit"]);

    // リモート追跡ブランチとリモート HEAD（実参照として作成された場合も含め除外対象）を追加
    run_git(&["update-ref", "refs/remotes/origin/main", &base_hash]);
    run_git(&["update-ref", "refs/remotes/origin/HEAD", &base_hash]);

    let snap = fetch_logs_header_snapshot(&repo_dir);
    assert!(
        snap.branches.iter().any(|b| b == "v1"),
        "expected 'v1' in {:?}",
        snap.branches
    );
    assert!(
        !snap.branches.iter().any(|b| b == "heads/v1"),
        "did not expect 'heads/v1' in {:?}",
        snap.branches
    );
    assert!(
        snap.branches.iter().any(|b| b == "main"),
        "expected 'main' in {:?}",
        snap.branches
    );
    assert!(
        snap.branches.iter().any(|b| b == "origin/main"),
        "expected 'origin/main' in {:?}",
        snap.branches
    );
    assert!(
        !snap.branches.iter().any(|b| b == "origin/HEAD"),
        "did not expect 'origin/HEAD' in {:?}",
        snap.branches
    );
}

/// 2件目の cherry-pick がコンフリクト以外の理由で失敗した際のハンドリングを検証する。
#[test]
fn test_run_cherry_pick_sync_second_commit_non_conflict_failure() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_cp_partial_fail");

    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("base.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "base"]);

    // feature ブランチに 3 コミット作成（2 件目は空コミットにして非コンフリクト停止を発生させる）
    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("f1.txt"), "one\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "first"]);
    let c1 = run(&["rev-parse", "HEAD"]);

    run(&["commit", "--allow-empty", "-m", "second empty"]);
    let c2 = run(&["rev-parse", "HEAD"]);

    std::fs::write(dir.join("f3.txt"), "three\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "third"]);
    let c3 = run(&["rev-parse", "HEAD"]);

    run(&["checkout", "main"]);

    let target = |hash: &str, subject: &str| ActionCommitTarget {
        full_hash: hash.to_string(),
        short_hash: hash.chars().take(7).collect(),
        subject: subject.to_string(),
        is_merge: false,
    };
    let targets = vec![
        target(&c1, "first"),
        target(&c2, "second empty"),
        target(&c3, "third"),
    ];

    let outcome = run_cherry_pick_sync(&dir, &targets, Lang::En);
    let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
        panic!("expected RefreshWithResult, got {outcome:?}");
    };

    assert_eq!(summary.status, ActionResultStatus::Failed);
    assert!(!summary.offer_open_changes);
    assert_eq!(
        summary.summary_line,
        crate::i18n::tr_cherry_pick_failed(Lang::En, 1, 3, 1)
    );
    assert_eq!(summary.steps.len(), 3);
    assert_eq!(summary.steps[0].status, ActionStepStatus::Succeeded);
    assert_eq!(summary.steps[1].status, ActionStepStatus::Failed);
    assert_eq!(summary.steps[2].status, ActionStepStatus::Pending);
    assert!(
        GitRepo::new(&dir).special_status().is_none(),
        "CHERRY_PICK_HEAD should be cleaned up after non-conflict failure"
    );
    let detail = summary.detail_output.expect("detail_output must exist");
    let cmd_lines: Vec<&str> = detail.lines().filter(|l| l.starts_with("> ")).collect();
    assert_eq!(
        cmd_lines,
        vec![
            format!("> git cherry-pick -x -- {c1}").as_str(),
            format!("> git cherry-pick -x -- {c2}").as_str(),
        ]
    );
}

/// コマンド出力整形時のサニタイズと URL 認証情報のマスク処理を検証する。
#[test]
fn test_format_command_output_sanitizes_and_masks_url_credentials() {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;

    let output = std::process::Output {
        status: std::process::ExitStatus::from_raw(1),
        stdout: b"\x1b[32mApplied\x1b[0m\tfile.txt\r\n".to_vec(),
        stderr: b"\x1b[31mfatal:\x1b[0m unable to access 'https://user:secret_pass@example.com/org/repo.git/'\x07\n".to_vec(),
    };

    let formatted = format_command_output("git push origin main", &output);
    assert!(formatted.starts_with("> git push origin main\n"));
    assert!(formatted.contains("Applied    file.txt"));
    assert!(!formatted.contains('\t'));
    assert!(!formatted.contains("\x1b["));
    assert!(!formatted.contains('\x07'));
    assert!(!formatted.contains("secret_pass"));
    assert!(formatted.contains("https://***@example.com/org/repo.git/"));
}

/// アクション対象コミット生成時にマージコミットフラグ `is_merge` が正しく設定されることを検証する。
#[test]
fn test_action_commit_target_sets_is_merge() {
    let normal = make_test_commit("1111111111111111111111111111111111111111", vec!["0000000"]);
    let merge = make_test_commit(
        "2222222222222222222222222222222222222222",
        vec!["0000000", "1111111"],
    );
    assert!(!ActionCommitTarget::from(&normal).is_merge);
    assert!(ActionCommitTarget::from(&merge).is_merge);
}

/// `resolve_initial_log_target` の 4 ケース（ブランチ名 / HEAD 祖先 / 別ブランチ / 孤立コミット）を検証する。
#[test]
fn test_resolve_initial_log_target() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_resolve_initial_target");

    let run_git = |args: &[&str]| -> String {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("file.txt"), "base\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "base commit"]);
    let head_ancestor = run_git(&["rev-parse", "HEAD"]);

    std::fs::write(repo_dir.join("file.txt"), "main 2\n").unwrap();
    run_git(&["add", "file.txt"]);
    run_git(&["commit", "-m", "main second"]);

    // 別ブランチ上のコミット
    run_git(&["checkout", "-b", "feature/side", &head_ancestor]);
    std::fs::write(repo_dir.join("side.txt"), "side\n").unwrap();
    run_git(&["add", "side.txt"]);
    run_git(&["commit", "-m", "side commit"]);
    let side_hash = run_git(&["rev-parse", "HEAD"]);

    // どのブランチにも属さない孤立コミット（タグのみ）
    run_git(&["checkout", "--detach", &head_ancestor]);
    std::fs::write(repo_dir.join("orphan.txt"), "orphan\n").unwrap();
    run_git(&["add", "orphan.txt"]);
    run_git(&["commit", "-m", "orphan commit"]);
    let orphan_hash = run_git(&["rev-parse", "HEAD"]);
    run_git(&["tag", "detached-tag"]);

    run_git(&["checkout", "main"]);

    // 1. ブランチ名指定
    assert_eq!(
        resolve_initial_log_target(&repo_dir, Some("main".to_string())),
        ("main".to_string(), SearchKind::Message, String::new())
    );

    // 2. HEAD の祖先コミットハッシュ指定
    assert_eq!(
        resolve_initial_log_target(&repo_dir, Some(head_ancestor.clone())),
        ("HEAD".to_string(), SearchKind::Hash, head_ancestor)
    );

    // 3. 別ブランチ上のコミットハッシュ指定
    assert_eq!(
        resolve_initial_log_target(&repo_dir, Some(side_hash.clone())),
        ("feature/side".to_string(), SearchKind::Hash, side_hash)
    );

    // 4. 孤立コミットハッシュ指定
    assert_eq!(
        resolve_initial_log_target(&repo_dir, Some(orphan_hash.clone())),
        (orphan_hash, SearchKind::Message, String::new())
    );
}

/// revert 実行時にマージコミットのみに `-m 1` が付与されることを検証する。
#[test]
fn test_run_revert_sync_applies_m1_only_to_merge_commit() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_revert_mixed_merge");

    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("base.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "base"]);

    // feature ブランチを作成して main へ --no-ff マージ
    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("feature.txt"), "feature\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "feature commit"]);

    run(&["checkout", "main"]);
    run(&["merge", "--no-ff", "feature", "-m", "merge feature"]);
    let merge_hash = run(&["rev-parse", "HEAD"]);
    let merge_short: String = merge_hash.chars().take(7).collect();

    // マージの後に通常コミットを追加
    std::fs::write(dir.join("normal.txt"), "normal\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "normal commit"]);
    let normal_hash = run(&["rev-parse", "HEAD"]);
    let normal_short: String = normal_hash.chars().take(7).collect();

    let targets = vec![
        ActionCommitTarget {
            full_hash: normal_hash.clone(),
            short_hash: normal_short,
            subject: "normal commit".to_string(),
            is_merge: false,
        },
        ActionCommitTarget {
            full_hash: merge_hash.clone(),
            short_hash: merge_short,
            subject: "merge feature".to_string(),
            is_merge: true,
        },
    ];

    let outcome = run_revert_sync(&dir, &targets, Lang::En);
    let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
        panic!("expected RefreshWithResult, got {outcome:?}");
    };

    assert_eq!(summary.status, ActionResultStatus::Success);
    assert_eq!(summary.steps.len(), 2);
    assert_eq!(summary.steps[0].status, ActionStepStatus::Succeeded);
    assert_eq!(summary.steps[1].status, ActionStepStatus::Succeeded);

    let detail = summary.detail_output.expect("detail_output must exist");
    let cmd_lines: Vec<&str> = detail.lines().filter(|l| l.starts_with("> ")).collect();
    assert_eq!(
        cmd_lines,
        vec![
            format!("> git revert --no-edit -- {normal_hash}").as_str(),
            format!("> git revert --no-edit -m 1 -- {merge_hash}").as_str(),
        ]
    );

    assert!(!dir.join("normal.txt").exists());
    assert!(!dir.join("feature.txt").exists());
}

/// アクション結果サマリーのクリップボードコピー用テキスト生成を検証する。
#[test]
fn test_action_result_summary_to_clipboard_text() {
    let summary = ActionResultSummary {
        status: ActionResultStatus::Conflict,
        title: "Cherry-pick Result".to_string(),
        summary_line: "Stopped due to conflict".to_string(),
        steps: vec![
            ActionStepResult {
                id: "1111111".to_string(),
                label: "first".to_string(),
                status: ActionStepStatus::Succeeded,
            },
            ActionStepResult {
                id: "2222222".to_string(),
                label: "second".to_string(),
                status: ActionStepStatus::Conflict,
            },
        ],
        detail_output: Some("> git cherry-pick -x\nCONFLICT".to_string()),
        offer_open_changes: true,
    };

    let text = summary.to_clipboard_text(Lang::En);
    assert!(text.contains("Cherry-pick Result"));
    assert!(text.contains("Stopped due to conflict"));
    assert!(text.contains("[Applied] 1111111 first"));
    assert!(text.contains("[Conflict] 2222222 second"));
    assert!(text.contains("> git cherry-pick -x\nCONFLICT"));
}

/// 結果モーダルの初期詳細展開状態（`details_expanded`）の判定を検証する。
#[test]
fn test_result_modal_state_initial_details_expanded() {
    let step = ActionStepResult {
        id: "1111111".to_string(),
        label: "first".to_string(),
        status: ActionStepStatus::Conflict,
    };

    let make = |status: ActionResultStatus, steps: Vec<ActionStepResult>, detail: Option<&str>| {
        ResultModalState::new(ActionResultSummary {
            status,
            title: "Result".to_string(),
            summary_line: "Summary".to_string(),
            steps,
            detail_output: detail.map(str::to_string),
            offer_open_changes: false,
        })
    };

    // Warning（Conflict / Partial）は steps の有無に関わらず非空 detail_output があれば初期展開する
    assert!(make(ActionResultStatus::Conflict, vec![], Some("CONFLICT")).details_expanded);
    assert!(
        make(
            ActionResultStatus::Conflict,
            vec![step.clone()],
            Some("CONFLICT")
        )
        .details_expanded
    );
    assert!(make(ActionResultStatus::Partial, vec![], Some("push failed")).details_expanded);
    assert!(make(ActionResultStatus::Partial, vec![step], Some("push failed")).details_expanded);

    // Error（Failed）も非空 detail_output があれば初期展開する
    assert!(make(ActionResultStatus::Failed, vec![], Some("fatal: err")).details_expanded);

    // Success / Info は詳細があっても既定で折りたたむ
    assert!(!make(ActionResultStatus::Success, vec![], Some("> git tag")).details_expanded);
    assert!(!make(ActionResultStatus::Info, vec![], Some("info detail")).details_expanded);

    // None または空白のみの detail_output では常に折りたたむ
    assert!(!make(ActionResultStatus::Failed, vec![], None).details_expanded);
    assert!(!make(ActionResultStatus::Failed, vec![], Some("")).details_expanded);
    assert!(!make(ActionResultStatus::Conflict, vec![], Some("   \n\t  ")).details_expanded);
    assert!(!make(ActionResultStatus::Partial, vec![], Some("  \r\n")).details_expanded);
}

/// アクション結果ステータスと重要度（severity）の対応マッピングを検証する。
#[test]
fn test_action_result_status_severity_mapping() {
    assert_eq!(
        ActionResultStatus::Success.severity(),
        crate::views::ModalSeverity::Success
    );
    assert_eq!(
        ActionResultStatus::Conflict.severity(),
        crate::views::ModalSeverity::Warning
    );
    assert_eq!(
        ActionResultStatus::Partial.severity(),
        crate::views::ModalSeverity::Warning
    );
    assert_eq!(
        ActionResultStatus::Failed.severity(),
        crate::views::ModalSeverity::Error
    );
    assert_eq!(
        ActionResultStatus::Info.severity(),
        crate::views::ModalSeverity::Info
    );
}

/// 実コンフリクト発生時の cherry-pick が `CHERRY_PICK_HEAD` を保持したまま中断することを検証する。
#[test]
fn test_run_cherry_pick_sync_real_conflict_keeps_cherry_pick_head() {
    use crate::git::status::SpecialStatus;
    use crate::test_support::TestTempDir;

    let dir = TestTempDir::new("crustgit_test_cp_conflict");
    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("file.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "base"]);

    // feature ブランチで file.txt の同一行を変更し、後続コミットも1件追加する
    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("file.txt"), "feature line\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "feature change"]);
    let f1 = run(&["rev-parse", "HEAD"]);
    let f1_short: String = f1.chars().take(7).collect();

    std::fs::write(dir.join("other.txt"), "other\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "feature follow-up"]);
    let f2 = run(&["rev-parse", "HEAD"]);
    let f2_short: String = f2.chars().take(7).collect();

    // main 側で file.txt の同一行を別内容に変更してコンフリクトを起こす
    run(&["checkout", "main"]);
    std::fs::write(dir.join("file.txt"), "main line\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "main change"]);

    let targets = vec![
        ActionCommitTarget {
            full_hash: f1,
            short_hash: f1_short,
            subject: "feature change".to_string(),
            is_merge: false,
        },
        ActionCommitTarget {
            full_hash: f2,
            short_hash: f2_short,
            subject: "feature follow-up".to_string(),
            is_merge: false,
        },
    ];

    let outcome = run_cherry_pick_sync(&dir, &targets, Lang::En);
    let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
        panic!("expected RefreshWithResult, got {outcome:?}");
    };

    assert_eq!(summary.status, ActionResultStatus::Conflict);
    assert!(summary.offer_open_changes);
    assert_eq!(summary.steps.len(), 2);
    assert_eq!(summary.steps[0].status, ActionStepStatus::Conflict);
    assert_eq!(summary.steps[1].status, ActionStepStatus::Pending);
    assert_eq!(
        GitRepo::new(&dir).special_status(),
        Some(SpecialStatus::CherryPicking),
        "CHERRY_PICK_HEAD must remain after a real conflict"
    );
}

/// 実コンフリクト発生時の revert が `REVERT_HEAD` を保持したまま中断することを検証する。
#[test]
fn test_run_revert_sync_real_conflict_keeps_revert_head() {
    use crate::git::status::SpecialStatus;
    use crate::test_support::TestTempDir;

    let dir = TestTempDir::new("crustgit_test_revert_conflict");
    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("file.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "base"]);

    std::fs::write(dir.join("file.txt"), "v1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "change to v1"]);
    let c1 = run(&["rev-parse", "HEAD"]);
    let c1_short: String = c1.chars().take(7).collect();

    // 同一行をさらに変更して c1 の revert をコンフリクトさせる
    std::fs::write(dir.join("file.txt"), "v2\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "change to v2"]);

    let targets = vec![ActionCommitTarget {
        full_hash: c1,
        short_hash: c1_short,
        subject: "change to v1".to_string(),
        is_merge: false,
    }];

    let outcome = run_revert_sync(&dir, &targets, Lang::En);
    let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
        panic!("expected RefreshWithResult, got {outcome:?}");
    };

    assert_eq!(summary.status, ActionResultStatus::Conflict);
    assert!(summary.offer_open_changes);
    assert_eq!(summary.steps.len(), 1);
    assert_eq!(summary.steps[0].status, ActionStepStatus::Conflict);
    assert_eq!(
        GitRepo::new(&dir).special_status(),
        Some(SpecialStatus::Reverting),
        "REVERT_HEAD must remain after a real conflict"
    );
}

/// コンフリクト以外の revert 失敗時に `REVERT_HEAD` が abort されることを検証する。
#[test]
fn test_run_revert_sync_non_conflict_failure_aborts_revert_head() {
    use crate::test_support::TestTempDir;

    let dir = TestTempDir::new("crustgit_test_revert_empty");
    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("file.txt"), "base\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "base"]);

    run(&["commit", "--allow-empty", "-m", "empty commit"]);
    let empty_hash = run(&["rev-parse", "HEAD"]);
    let empty_short: String = empty_hash.chars().take(7).collect();

    let targets = vec![ActionCommitTarget {
        full_hash: empty_hash,
        short_hash: empty_short,
        subject: "empty commit".to_string(),
        is_merge: false,
    }];

    let outcome = run_revert_sync(&dir, &targets, Lang::En);
    let LogsActionOutcome::RefreshWithResult(summary) = outcome else {
        panic!("expected RefreshWithResult, got {outcome:?}");
    };

    assert_eq!(summary.status, ActionResultStatus::Failed);
    assert!(!summary.offer_open_changes);
    assert_eq!(summary.steps.len(), 1);
    assert_eq!(summary.steps[0].status, ActionStepStatus::Failed);
    assert!(
        GitRepo::new(&dir).special_status().is_none(),
        "REVERT_HEAD must be auto-aborted on non-conflict failure"
    );
}

/// HEAD コミットのメッセージ編集実行と各ガード条件を検証する。
#[test]
fn test_run_edit_message_sync_head_and_guards() {
    use crate::test_support::TestTempDir;

    let dir = TestTempDir::new("crustgit_test_edit_message");
    let msg_dir = TestTempDir::new("crustgit_test_edit_message_tmp");
    let msg_path = msg_dir.join("msg.txt");
    let run = |args: &[&str]| -> String {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("a.txt"), "c1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "initial commit"]);
    let c1 = run(&["rev-parse", "HEAD"]);

    // 1. HEAD コミットのメッセージ編集（git commit --amend --only）が成功すること
    std::fs::write(&msg_path, "updated head message\n").unwrap();
    let res = run_edit_message_sync(&dir, &c1, &msg_path, Lang::En);
    assert!(res.is_ok(), "HEAD amend should succeed: {res:?}");
    let c1_amended = run(&["rev-parse", "HEAD"]);
    assert_eq!(run(&["log", "-1", "--format=%s"]), "updated head message");

    // 2. 過去コミットの編集時に未コミット変更がある場合は事前ブロックされること
    std::fs::write(dir.join("b.txt"), "c2\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "second commit"]);
    std::fs::write(dir.join("b.txt"), "uncommitted\n").unwrap();
    let (err_msg, detail) =
        run_edit_message_sync(&dir, &c1_amended, &msg_path, Lang::En).unwrap_err();
    assert_eq!(
        err_msg,
        tr(Lang::En, TextKey::EditMessageUncommittedBlocked)
    );
    assert!(detail.is_none());
    run(&["checkout", "--", "b.txt"]);

    // 3. 対象コミットから HEAD の間にマージコミットがある場合は事前ブロックされること
    run(&["checkout", "-b", "feature"]);
    std::fs::write(dir.join("f.txt"), "feature\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "feature commit"]);
    run(&["checkout", "main"]);
    run(&["merge", "--no-ff", "feature", "-m", "merge feature"]);
    let (err_msg, detail) =
        run_edit_message_sync(&dir, &c1_amended, &msg_path, Lang::En).unwrap_err();
    assert_eq!(
        err_msg,
        tr(Lang::En, TextKey::EditMessageMergeCommitBlocked)
    );
    assert!(detail.is_none());

    // 備考: 過去コミットの自動 reword 正常系は run_edit_message_sync が
    // std::env::current_exe() を GIT_SEQUENCE_EDITOR / GIT_EDITOR として起動し、
    // --internal-reword-todo / --internal-apply-msg を実行する仕組みのため、
    // current_exe() がテストバイナリ自身になるユニットテスト単体では実行困難。
}

/// パス検索用 pathspec 引数の構築を検証する。
#[test]
fn test_build_path_search_pathspec() {
    // 通常クエリ・バックスラッシュ正規化・先頭 ./ / 除去
    assert_eq!(
        build_path_search_pathspec("actions.rs", None),
        Some(":(top,icase)*actions.rs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec(r"views\logs", None),
        Some(":(top,icase)*views/logs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("./src/main.rs", None),
        Some(":(top,icase)*src/main.rs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("/./src/main.rs", None),
        Some(":(top,icase)*src/main.rs*".to_string())
    );

    // Windows ワイルドカード
    assert_eq!(
        build_path_search_pathspec("*.rs", None),
        Some(":(top,icase)*.rs".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("test_?.txt", None),
        Some(":(top,icase)test_?.txt".to_string())
    );

    // [ ] のリテラルエスケープ
    assert_eq!(
        build_path_search_pathspec("[v1].txt", None),
        Some(r":(top,icase)*\[v1\].txt*".to_string())
    );

    // 禁則パターン拒否
    assert_eq!(build_path_search_pathspec("", None), None);
    assert_eq!(build_path_search_pathspec("   ", None), None);
    assert_eq!(build_path_search_pathspec("../outside", None), None);
    assert_eq!(build_path_search_pathspec("a/../b", None), None);
    assert_eq!(build_path_search_pathspec(r"C:\foo\bar", None), None);
    assert_eq!(build_path_search_pathspec("a<b", None), None);
    assert_eq!(build_path_search_pathspec("a>b", None), None);
    assert_eq!(build_path_search_pathspec("a\"b", None), None);
    assert_eq!(build_path_search_pathspec("a|b", None), None);

    // 先頭 : 付き入力は :(top,icase) で無害化される
    assert_eq!(
        build_path_search_pathspec(":(exclude)foo", None),
        Some(":(top,icase)*:(exclude)foo*".to_string())
    );

    // ディレクトリスコープ併用
    assert_eq!(
        build_path_search_pathspec("actions.rs", Some("crates/crustgit")),
        Some(":(top,icase)crates/crustgit/*actions.rs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("crates/crustgit/*.rs", Some("crates/crustgit/")),
        Some(":(top,icase)crates/crustgit/*.rs".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("crates/crustgit/src/main.rs", Some("crates/crustgit")),
        Some(":(top,icase)crates/crustgit/src/main.rs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec(r"CRATES\CRUSTGIT\src\main.rs", Some("crates/crustgit/")),
        Some(":(top,icase)crates/crustgit/src/main.rs*".to_string())
    );
    assert_eq!(
        build_path_search_pathspec("crates/crustgit", Some("crates/crustgit")),
        Some(":(top,icase)crates/crustgit/*".to_string())
    );
}

/// パス検索および固定文字列（`--fixed-strings`）検索でのコミットログ取得を検証する。
#[test]
fn test_fetch_commit_logs_path_and_fixed_strings_search() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_logs_path_search");
    let run = |args: &[&str]| {
        let out = GitRepo::new(&dir)
            .command(false)
            .args(args)
            .output()
            .expect("git command failed");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Test User"]);
    run(&["config", "user.email", "test@example.com"]);

    std::fs::write(dir.join("root.rs"), "fn main() {}\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "add root.rs"]);

    std::fs::create_dir_all(dir.join("src/nested")).unwrap();
    std::fs::write(dir.join("src/nested/test_1.txt"), "hello\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "[WIP] add nested file"]);

    std::fs::write(dir.join("[v1].txt"), "version 1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "add bracket file"]);

    // 部分一致・大文字小文字無視
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        "ROOT.RS",
        true,
        None,
    )
    .expect("path search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "add root.rs");

    // ワイルドカード *
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        "*.rs",
        true,
        None,
    )
    .expect("wildcard * search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "add root.rs");

    // ワイルドカード ? とバックスラッシュ正規化
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        r"src\nested\test_?.txt",
        true,
        None,
    )
    .expect("wildcard ? search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "[WIP] add nested file");

    // [ ] を含むファイル名
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        "[v1].txt",
        true,
        None,
    )
    .expect("bracket path search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "add bracket file");

    // 禁則入力はエラーにせず空 Vec
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        "../outside",
        true,
        None,
    )
    .expect("forbidden path should return empty Ok");
    assert!(res.is_empty());

    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        r"C:\foo",
        true,
        None,
    )
    .expect("drive path should return empty Ok");
    assert!(res.is_empty());

    // SearchKind::Message の --fixed-strings（[WIP] をリテラル一致）
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Message,
        "[WIP]",
        true,
        None,
    )
    .expect("fixed-strings message search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "[WIP] add nested file");

    // ディレクトリスコープ指定＋ワイルドカードなしのリポジトリ相対パス検索
    let res = fetch_commit_logs(
        &dir,
        "HEAD",
        100,
        None,
        None,
        SearchKind::Path,
        "src/nested/test_1.txt",
        false,
        Some("src"),
    )
    .expect("scoped repo-relative path search should succeed");
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].subject, "[WIP] add nested file");
}

/// バッチでの変更ファイル取得結果が単体取得結果と一致することを検証する。
#[test]
fn test_fetch_commit_file_changes_batch_matches_single() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_diff_tree_batch");

    let run_git = |args: &[&str]| {
        let out = crate::git::command::new_bare_git_command()
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    // 1. 初回コミット
    std::fs::write(repo_dir.join("init.txt"), "hello\n").unwrap();
    run_git(&["add", "init.txt"]);
    run_git(&["commit", "-m", "initial"]);
    let initial_hash = run_git(&["rev-parse", "HEAD"]);

    // 2. 通常コミット
    std::fs::write(repo_dir.join("init.txt"), "hello\nworld\n").unwrap();
    std::fs::write(repo_dir.join("added.txt"), "new\n").unwrap();
    run_git(&["add", "init.txt", "added.txt"]);
    run_git(&["commit", "-m", "normal"]);
    let normal_hash = run_git(&["rev-parse", "HEAD"]);

    // 3. 空コミット
    run_git(&["commit", "--allow-empty", "-m", "empty"]);
    let empty_hash = run_git(&["rev-parse", "HEAD"]);

    // 4. マージコミット (--no-ff)
    run_git(&["checkout", "-b", "feature"]);
    std::fs::write(repo_dir.join("feature.txt"), "feat\n").unwrap();
    run_git(&["add", "feature.txt"]);
    run_git(&["commit", "-m", "feature commit"]);
    run_git(&["checkout", "main"]);
    run_git(&["merge", "--no-ff", "feature", "-m", "merge feature"]);
    let merge_hash = run_git(&["rev-parse", "HEAD"]);

    let all_hashes = vec![
        initial_hash.clone(),
        normal_hash.clone(),
        empty_hash.clone(),
        merge_hash.clone(),
    ];

    let batch = fetch_commit_file_changes_batch(&repo_dir, &all_hashes).unwrap();
    assert_eq!(batch.len(), all_hashes.len());

    for hash in &all_hashes {
        let single =
            fetch_commit_file_changes(&repo_dir, std::slice::from_ref(hash), true).unwrap();
        let batched = batch.get(hash).expect("hash must exist in batch result");
        assert_eq!(batched, &single, "mismatch for commit {hash}");
    }
    assert!(batch[&empty_hash].is_empty());

    // 空スライスは即座に空 HashMap を返す
    assert!(
        fetch_commit_file_changes_batch(&repo_dir, &[])
            .unwrap()
            .is_empty()
    );
}

/// 詳細コピーの上限超過時に通知を表示し、画面状態をアイドルに維持することを検証する。
#[test]
fn test_copy_details_limit_exceeded_shows_notice_and_keeps_idle() {
    let mut app = new_test_logs_app();
    let count = MAX_COPY_DETAILS_COMMITS + 1;
    app.commits = (0..count)
        .map(|i| make_test_commit(&format!("{i:040x}"), vec![]))
        .collect();
    app.commit_selection.selected = (0..count).collect();

    let _ = app.update(Message::CopyDetailsSelected);

    assert!(app.notice_dialog.is_some());
    assert!(!app.is_copying_details);
    assert!(!app.is_busy());
}

/// `run_restore_files_sync` が複数ファイルを指定コミット時点へ復元し、詳細出力にコマンド形式を記録することを検証する。
#[test]
fn test_run_restore_files_sync_restores_multiple_files_and_records_detail() {
    let repo_dir = crate::test_support::TestTempDir::new("crustgit_test_restore_files_sync");

    let run_git = |args: &[&str]| -> String {
        let out = GitRepo::new(&repo_dir)
            .command(false)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    run_git(&["init", "-b", "main"]);
    run_git(&["config", "core.autocrlf", "false"]);
    run_git(&["config", "user.name", "Test User"]);
    run_git(&["config", "user.email", "test@example.com"]);

    std::fs::write(repo_dir.join("a.txt"), "v1-a\n").unwrap();
    std::fs::write(repo_dir.join("b.txt"), "v1-b\n").unwrap();
    run_git(&["add", "a.txt", "b.txt"]);
    run_git(&["commit", "-m", "v1"]);
    let v1_full = run_git(&["rev-parse", "HEAD"]);
    let v1_short: String = v1_full.chars().take(7).collect();

    std::fs::write(repo_dir.join("a.txt"), "v2-a\n").unwrap();
    std::fs::write(repo_dir.join("b.txt"), "v2-b\n").unwrap();
    run_git(&["add", "a.txt", "b.txt"]);
    run_git(&["commit", "-m", "v2"]);

    let paths = vec!["a.txt".to_string(), "b.txt".to_string()];
    let outcome = run_restore_files_sync(&repo_dir, &v1_full, &v1_short, &paths, Lang::En);

    match outcome {
        LogsActionOutcome::RefreshWithResult(summary) => {
            assert_eq!(summary.status, ActionResultStatus::Success);
            assert!(summary.offer_open_changes);
            let detail = summary
                .detail_output
                .expect("detail_output should be present");
            assert!(
                detail.contains(&format!("> git checkout {v1_full} -- <2 file(s)>")),
                "unexpected detail_output: {detail}"
            );
        }
        other => panic!("expected RefreshWithResult, got {other:?}"),
    }

    assert_eq!(
        std::fs::read_to_string(repo_dir.join("a.txt")).unwrap(),
        "v1-a\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo_dir.join("b.txt")).unwrap(),
        "v1-b\n"
    );
}

/// `CopyDetails` 受信時点ではビジー状態を維持し、`CopyDetailsFinished` で解除されることを検証する。
#[test]
fn test_copy_details_resets_busy_flag_on_finished() {
    let mut app = new_test_logs_app();
    app.is_copying_details = true;
    app.context_menu = Some(ContextMenuState::Commit {
        pos: Point::new(10.0, 10.0),
    });

    let _ = app.update(Message::CopyDetails("dummy".to_string()));
    assert!(app.context_menu.is_none());
    assert!(app.is_copying_details);
    assert!(app.is_busy());

    let _ = app.update(Message::CopyDetailsFinished);
    assert!(!app.is_copying_details);
    assert!(!app.is_busy());
}

/// Restore 確認モーダルの単一・複数コミット選択時の文言と、
/// Restore / Revert 確認モーダル描画がパニックしないことを検証する。
#[test]
fn test_restore_and_revert_modal_texts_and_render() {
    use crate::i18n::{tr_restore_files_desc, tr_revert_commits_desc};

    // tr_restore_files_desc: 単一コミット選択時
    assert_eq!(
        tr_restore_files_desc(Lang::Ja, 3, false),
        (
            "コミット ",
            " から 3 件のファイルを作業ツリーへ復元しますか？".to_string()
        )
    );
    assert_eq!(
        tr_restore_files_desc(Lang::En, 3, false),
        (
            "Restore from commit ",
            " (3 file(s)) into working tree?".to_string()
        )
    );

    // tr_restore_files_desc: 複数コミット選択時
    assert_eq!(
        tr_restore_files_desc(Lang::Ja, 2, true),
        (
            "複数選択中の最新コミット ",
            " から 2 件のファイルを作業ツリーへ復元しますか？".to_string()
        )
    );
    assert_eq!(
        tr_restore_files_desc(Lang::En, 2, true),
        (
            "Restore from the newest selected commit ",
            " (2 file(s)) into working tree?".to_string()
        )
    );

    // tr_revert_commits_desc
    assert_eq!(
        tr_revert_commits_desc(Lang::Ja, "main", 5),
        "'main' 上に次の 5 件のコミットの Revert コミットを作成します:"
    );
    assert_eq!(
        tr_revert_commits_desc(Lang::En, "main", 5),
        "Create revert commit(s) on 'main' for the following 5 commit(s):"
    );

    let mut ctrl = LogsActionController::new();
    let commits: Vec<CommitEntry> = (0..20)
        .map(|i| {
            let mut c = dummy_commit(&format!("{i:040x}"));
            c.subject = format!("commit subject #{i}");
            c
        })
        .collect();
    let refs: Vec<&CommitEntry> = commits.iter().collect();

    // Revert: 1 件・20 件
    ctrl.open_revert(&refs[..1], "main", Lang::Ja);
    assert!(ctrl.view_modal(Lang::Ja).is_some());
    ctrl.open_revert(&refs, "main", Lang::En);
    assert!(ctrl.view_modal(Lang::En).is_some());

    // Cherry-pick: 1 件・20 件
    ctrl.open_cherry_pick(&refs[..1], "main", Lang::Ja);
    assert!(ctrl.view_modal(Lang::Ja).is_some());
    ctrl.open_cherry_pick(&refs, "main", Lang::En);
    assert!(ctrl.view_modal(Lang::En).is_some());

    // Restore: 1 件（単一コミット）・複数コミット選択
    ctrl.open_restore_files(&commits[0], vec!["a.rs".to_string()], false, Lang::Ja);
    assert!(ctrl.view_modal(Lang::Ja).is_some());
    ctrl.open_restore_files(
        &commits[0],
        vec!["a.rs".to_string(), "b.rs".to_string()],
        true,
        Lang::En,
    );
    assert!(ctrl.view_modal(Lang::En).is_some());
}

/// `result_modal` 表示中に `SelectAllCommits` / `MoveCommitSelection` が無視されることを検証する。
#[test]
fn test_result_modal_blocks_select_all_and_move_commit_selection() {
    let mut app = new_test_logs_app();
    app.commits = vec![
        make_test_commit("1111111aaaaaaaa", vec![]),
        make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]),
    ];
    app.commit_selection.selected.insert(0);
    app.commit_selection.last_clicked = Some(0);
    app.result_modal = Some(ResultModalState::new(ActionResultSummary::success(
        "Result", "Done", None, false,
    )));

    let _ = app.update(Message::SelectAllCommits);
    assert_eq!(app.commit_selection.sorted_indices(), vec![0]);

    let _ = app.update(Message::MoveCommitSelection(1));
    assert_eq!(app.commit_selection.sorted_indices(), vec![0]);
    assert_eq!(app.commit_selection.last_clicked, Some(0));
}

/// `Message::Refresh` 時に開いていた `context_menu` が閉じられることを検証する。
#[test]
fn test_refresh_closes_open_context_menu() {
    let mut app = new_test_logs_app();
    app.context_menu = Some(ContextMenuState::Commit {
        pos: Point::new(10.0, 20.0),
    });

    let _ = app.update(Message::Refresh);
    assert!(app.context_menu.is_none());
}

/// `status == Captured` の `Ctrl+A` / `ArrowDown` が無視され、`Escape` は通ることを検証する。
#[test]
fn test_keyboard_event_filter_respects_event_status() {
    use iced::keyboard::{Event as KbEvent, Key, Location, key::Named};

    let win_id = iced::window::Id::unique();
    let ctrl_a = iced::Event::Keyboard(KbEvent::KeyPressed {
        key: Key::Character("a".into()),
        modified_key: Key::Character("a".into()),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyA),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    });
    let arrow_down = iced::Event::Keyboard(KbEvent::KeyPressed {
        key: Key::Named(Named::ArrowDown),
        modified_key: Key::Named(Named::ArrowDown),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::ArrowDown),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });
    let escape = iced::Event::Keyboard(KbEvent::KeyPressed {
        key: Key::Named(Named::Escape),
        modified_key: Key::Named(Named::Escape),
        physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    });

    // Captured のときは Ctrl+A / ArrowDown はショートカットを発行せず、ModifiersChanged に落ちる
    assert!(matches!(
        listen_events_idle(ctrl_a.clone(), iced::event::Status::Captured, win_id),
        Some(Message::ModifiersChanged(_))
    ));
    assert!(matches!(
        listen_events_idle(arrow_down.clone(), iced::event::Status::Captured, win_id),
        Some(Message::ModifiersChanged(_))
    ));
    // Escape は Captured でも通る
    assert!(matches!(
        listen_events_idle(escape.clone(), iced::event::Status::Captured, win_id),
        Some(Message::EscapePressed)
    ));

    // Ignored のときはそれぞれのショートカットメッセージを発行する
    assert!(matches!(
        listen_events_idle(ctrl_a, iced::event::Status::Ignored, win_id),
        Some(Message::SelectAllCommits)
    ));
    assert!(matches!(
        listen_events_idle(arrow_down, iced::event::Status::Ignored, win_id),
        Some(Message::MoveCommitSelection(1))
    ));
    assert!(matches!(
        listen_events_idle(escape, iced::event::Status::Ignored, win_id),
        Some(Message::EscapePressed)
    ));
}

/// 古い `req_id` の `Message::HeaderLoaded` が破棄され、`self.header` が上書きされないことを検証する。
#[test]
fn test_header_loaded_ignores_stale_req_id() {
    let mut app = new_test_logs_app();
    let initial_req_id = app.header_req_id;
    assert!(initial_req_id >= 1);

    let fresh_snap = LogsHeaderSnapshot {
        current_branch: "main".to_string(),
        branches: vec!["main".to_string()],
        ..Default::default()
    };
    let _ = app.update(Message::HeaderLoaded {
        req_id: initial_req_id,
        snap: fresh_snap,
    });
    assert_eq!(app.header.current_branch, "main");
    assert_eq!(app.target_ref, "main");

    // 世代を進めてから古い req_id のレスポンスを受信しても無視される
    let _ = app.trigger_refresh_all();
    assert_eq!(app.header_req_id, initial_req_id + 1);
    let stale_snap = LogsHeaderSnapshot {
        current_branch: "stale-branch".to_string(),
        branches: vec!["stale-branch".to_string()],
        ..Default::default()
    };
    let _ = app.update(Message::HeaderLoaded {
        req_id: initial_req_id,
        snap: stale_snap,
    });
    assert_eq!(app.header.current_branch, "main");
    assert_eq!(app.header.branches, vec!["main".to_string()]);
}

/// 既に選択済みのコミット右クリック時は再取得が抑止され、未選択コミット右クリック時のみ再取得されることを検証する。
#[test]
fn test_commit_right_click_skips_refetch_when_already_selected() {
    let mut app = new_test_logs_app();
    app.commits = vec![
        make_test_commit("1111111aaaaaaaa", vec![]),
        make_test_commit("2222222bbbbbbbb", vec!["1111111aaaaaaaa"]),
    ];
    app.commit_selection.selected.insert(0);
    app.commit_selection.last_clicked = Some(0);
    app.is_loading_files = false;
    let initial_files_req_id = app.files_req_id;

    // 既に選択済みのコミットを右クリック -> files_req_id は増えず is_loading_files も立たない
    let _ = app.update(Message::CommitRightClicked(0));
    assert_eq!(app.files_req_id, initial_files_req_id);
    assert!(!app.is_loading_files);
    assert!(app.context_menu.is_some());

    // 未選択のコミットを右クリック -> 選択が切り替わり再取得が走る
    let _ = app.update(Message::CommitRightClicked(1));
    assert_eq!(app.files_req_id, initial_files_req_id + 1);
    assert!(app.is_loading_files);
    assert!(app.commit_selection.is_selected(1));
    assert!(!app.commit_selection.is_selected(0));
}

/// `ExportFolderPicked { dest_dir: None, .. }` 受信時に `is_picking_export_folder` が解除され `is_busy()` が `false` に戻ることを検証する。
#[test]
fn test_export_folder_picked_none_clears_picking_guard() {
    let mut app = new_test_logs_app();
    assert!(!app.is_busy());

    app.is_picking_export_folder = true;
    assert!(app.is_busy());

    let _ = app.update(Message::ExportFolderPicked {
        full_hash: "1111111aaaaaaaa".to_string(),
        paths: vec!["a.rs".to_string()],
        dest_dir: None,
    });
    assert!(!app.is_picking_export_folder);
    assert!(!app.is_busy());
    assert!(!app.is_exporting);
}

/// 特殊表示モード中（`saved_filters` あり）に `SwitchBranchAndRefresh` が返った際、旧フィルタが復活しないことを検証する。
#[test]
fn test_switch_branch_and_refresh_clears_saved_filters() {
    let mut app = new_test_logs_app();
    app.commits = vec![make_test_commit("1111111aaaaaaaa", vec![])];
    app.search_kind = SearchKind::Author;
    app.search_query = "Taro".to_string();
    app.start_date = "2026/01/01".to_string();
    app.end_date = "2026/01/31".to_string();

    app.enter_special_view_mode(SpecialViewMode::Surrounding("1111111aaaaaaaa".to_string()));
    assert!(app.saved_filters.is_some());
    assert!(app.search_query.is_empty());
    assert!(app.start_date.is_empty());
    assert!(app.end_date.is_empty());

    // SwitchBranchAndRefresh 処理と同じ順序で実行
    let _ = app.update(Message::ActionMsg(LogsActionMessage::CloseModal));
    app.target_ref = "feature/new".to_string();
    app.saved_filters = None;
    let _ = app.trigger_refresh_all();

    assert_eq!(app.target_ref, "feature/new");
    assert_eq!(app.special_mode, SpecialViewMode::Normal);
    assert!(app.saved_filters.is_none());
    assert_eq!(app.search_query, "");
    assert_eq!(app.start_date, "");
    assert_eq!(app.end_date, "");
}

/// 非 UTF-8（CP932 / Shift-JIS）のコミットメッセージ・作成者名が文字化けせずデコードされることを検証する。
#[test]
fn test_parse_commit_log_output_decodes_cp932() {
    let sjis_test = [0x83, 0x65, 0x83, 0x58, 0x83, 0x67]; // "テスト" in Shift-JIS
    let mut raw = Vec::new();
    raw.extend_from_slice(b"1111111111111111111111111111111111111111\x1f");
    raw.extend_from_slice(b"\x1f"); // parents
    raw.extend_from_slice(b"\x1f"); // decorations
    raw.extend_from_slice(b"fix: ");
    raw.extend_from_slice(&sjis_test); // subject
    raw.extend_from_slice(b"\x1f");
    raw.extend_from_slice(&sjis_test); // body
    raw.extend_from_slice(b"\x1f");
    raw.extend_from_slice(b"author: ");
    raw.extend_from_slice(&sjis_test); // author_name
    raw.extend_from_slice(b"\x1f");
    raw.extend_from_slice(b"test@example.com\x1f");
    raw.extend_from_slice(b"2026/12/29 10:00:00\0");

    let entries = parse_commit_log_output(&raw);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].subject, "fix: テスト");
    assert_eq!(entries[0].body, "テスト");
    assert_eq!(entries[0].author_name, "author: テスト");
    assert_eq!(entries[0].author_email, "test@example.com");
    assert_eq!(entries[0].date, "2026/12/29 10:00:00");
}
