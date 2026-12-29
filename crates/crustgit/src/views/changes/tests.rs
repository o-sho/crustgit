//! Changes 画面および Changes データ解析のユニットテスト。

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::status::SpecialStatus;
use crate::settings::DiffMergeToolKind;

use super::data::*;
use super::update::*;
use super::view::*;
use super::*;

/// クリップボードコピー用の相対パス整形を検証する。
#[test]
fn test_format_relative_paths_for_clipboard() {
    let paths = vec![
        "src/main.rs".to_string(),
        "docs/日本語 ファイル.md".to_string(),
    ];
    assert_eq!(
        format_relative_paths_for_clipboard(&paths),
        "src/main.rs\ndocs/日本語 ファイル.md"
    );
}

/// クリップボードコピー用のフルパス整形を検証する。
#[test]
fn test_format_full_paths_for_clipboard() {
    let paths = vec!["src/main.rs".to_string(), "untracked_dir/".to_string()];
    #[cfg(not(target_os = "windows"))]
    {
        let working_dir = Path::new("/home/user/repo");
        assert_eq!(
            format_full_paths_for_clipboard(working_dir, &paths),
            "/home/user/repo/src/main.rs\n/home/user/repo/untracked_dir"
        );
    }
    #[cfg(target_os = "windows")]
    {
        assert_eq!(
            format_full_paths_for_clipboard(Path::new(r"\\?\C:\repo"), &paths),
            "C:\\repo\\src\\main.rs\nC:\\repo\\untracked_dir"
        );
        assert_eq!(
            format_full_path(Path::new(r"\\?\UNC\server\share\repo"), "src/main.rs"),
            r"\\server\share\repo\src\main.rs"
        );
    }
}

/// 差分表示リクエスト（`DiffRequest`）のリビジョン指定とラベル生成を検証する。
#[test]
fn test_build_diff_request_revisions_and_labels() {
    let wd = Path::new("/repo");
    let tracked = FileChange {
        path: "src/lib.rs".to_string(),
        orig_path: None,
        status_code: "M".to_string(),
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    };
    let untracked = FileChange {
        path: "new.txt".to_string(),
        orig_path: None,
        status_code: "??".to_string(),
        is_untracked: true,
        is_submodule: false,
        submodule_summary: None,
    };

    // Staged (通常 HEAD)
    let req = build_diff_request(wd, &tracked, true, false);
    assert_eq!(req.left_rev, "HEAD");
    assert_eq!(req.left_label, "HEAD");
    assert_eq!(req.right_rev, ":0");
    assert_eq!(req.right_label, "Index (:0)");

    // Staged (Unborn HEAD)
    let req = build_diff_request(wd, &tracked, true, true);
    assert_eq!(req.left_rev, EMPTY_TREE_HASH);
    assert_eq!(req.left_label, "(Empty)");
    assert_eq!(req.right_rev, ":0");
    assert_eq!(req.right_label, "Index (:0)");

    // Unstaged (Untracked)
    let req = build_diff_request(wd, &untracked, false, false);
    assert_eq!(req.left_rev, EMPTY_TREE_HASH);
    assert_eq!(req.left_label, "(Empty)");
    assert_eq!(req.right_rev, crate::views::diff_view::WORKING_TREE_REV);
    assert_eq!(req.right_label, "Working (Untracked)");

    // Unstaged (Tracked)
    let req = build_diff_request(wd, &tracked, false, false);
    assert_eq!(req.left_rev, ":0");
    assert_eq!(req.left_label, "Index (:0)");
    assert_eq!(req.right_rev, crate::views::diff_view::WORKING_TREE_REV);
    assert_eq!(req.right_label, "Working");
}

/// 外部マージツール起動引数の組み立てを検証する。
#[test]
fn test_build_external_merge_args() {
    let local = Path::new("/tmp/ours.txt");
    let base = Path::new("/tmp/base.txt");
    let remote = Path::new("/tmp/theirs.txt");
    let merged = Path::new("/repo/conflict.txt");

    let vscode_args =
        build_external_merge_args(DiffMergeToolKind::VsCode, local, base, remote, merged);
    assert_eq!(
        vscode_args,
        vec![
            std::ffi::OsString::from("--wait"),
            "--merge".into(),
            remote.as_os_str().to_os_string(),
            local.as_os_str().to_os_string(),
            base.as_os_str().to_os_string(),
            merged.as_os_str().to_os_string(),
        ]
    );

    let winmerge_args =
        build_external_merge_args(DiffMergeToolKind::WinMerge, local, base, remote, merged);
    assert_eq!(
        winmerge_args,
        vec![
            std::ffi::OsString::from("/e"),
            "/u".into(),
            "/wl".into(),
            "/wm".into(),
            "/dl".into(),
            "Ours".into(),
            "/dm".into(),
            "Base".into(),
            "/dr".into(),
            "Theirs".into(),
            local.as_os_str().to_os_string(),
            base.as_os_str().to_os_string(),
            remote.as_os_str().to_os_string(),
            "/o".into(),
            merged.as_os_str().to_os_string(),
        ]
    );
}

/// unborn リポジトリ（初回コミット前）と通常時での unstage コマンドの違いを検証する。
#[test]
fn test_build_unstage_cmd_unborn_and_normal() {
    assert_eq!(
        build_unstage_cmds(true, &["a.txt".into()]),
        vec![vec!["rm", "--cached", "-f", "-r", "--", "a.txt"]]
    );
    assert_eq!(
        build_unstage_cmds(false, &["a.txt".into()]),
        vec![vec!["reset", "HEAD", "--", "a.txt"]]
    );
}

/// 長いパスリストがコマンド長上限を超えないよう複数コマンドに分割されることを検証する。
#[test]
fn test_build_chunked_git_commands_splits_long_lists() {
    let long_path = "a/".repeat(2500) + "file.txt";
    let paths = vec![long_path.clone(), long_path.clone(), long_path.clone()];
    let cmds = crate::git::command::build_chunked_git_commands(&["add", "--"], &paths);
    assert_eq!(cmds.len(), 3);
    for cmd in cmds {
        assert_eq!(cmd[0], "add");
        assert_eq!(cmd[1], "--");
        assert_eq!(cmd.len(), 3);
    }
}

/// ファイルフィルタが現在パス（`path`）とリネーム元パス（`orig_path`）の両方に一致することを検証する。
#[test]
fn test_matches_filter_checks_path_and_orig_path() {
    let renamed = FileChange {
        status_code: "R ".to_string(),
        path: "src/new_name.rs".to_string(),
        orig_path: Some("src/Old_Legacy.rs".to_string()),
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    };
    assert!(matches_filter(&renamed, ""));
    assert!(matches_filter(&renamed, "NEW_NAME"));
    assert!(matches_filter(&renamed, "old_legacy"));
    assert!(!matches_filter(&renamed, "nonexistent"));
}

/// サブモジュールコミットハッシュの短縮表示ヘルパーを検証する。
#[test]
fn test_short_submodule_commit() {
    assert_eq!(short_submodule_commit(Some("a1b2c3d4e5f67890")), "a1b2c3d");
    assert_eq!(short_submodule_commit(Some("abc")), "abc");
    assert_eq!(short_submodule_commit(None), "none");
}

/// 全コンフリクトステータス（UU / AA / DD / AU / UA / DU / UD）に対する解消コマンド生成を検証する。
#[test]
fn test_build_resolve_commands_all_conflict_statuses() {
    let statuses = ["UU", "AA", "DD", "AU", "UA", "DU", "UD"];

    // Ours: DU / DD / UA -> git rm -f --; UU / AA / AU / UD -> git checkout --ours -- + git add --
    for st in statuses {
        let paths = vec!["conflict.txt".to_string()];
        let plan = build_resolve_plan(
            ResolveMode::Ours,
            &paths,
            |_| Some((st, false)),
            |_| true,
            |_| true,
            |_| false,
            |_, _| None,
            |_| None,
        );
        assert!(plan.resolved_submodules.is_empty());
        if matches!(st, "DU" | "DD" | "UA") {
            assert_eq!(
                plan.commands,
                vec![vec!["rm", "-f", "--", "conflict.txt"]],
                "Ours failed for status {st}"
            );
        } else {
            assert_eq!(
                plan.commands,
                vec![
                    vec!["checkout", "--ours", "--", "conflict.txt"],
                    vec!["add", "--", "conflict.txt"],
                ],
                "Ours failed for status {st}"
            );
        }
    }

    // Theirs: UD / DD / AU -> git rm -f --; UU / AA / UA / DU -> git checkout --theirs -- + git add --
    for st in statuses {
        let paths = vec!["conflict.txt".to_string()];
        let plan = build_resolve_plan(
            ResolveMode::Theirs,
            &paths,
            |_| Some((st, false)),
            |_| true,
            |_| true,
            |_| false,
            |_, _| None,
            |_| None,
        );
        assert!(plan.resolved_submodules.is_empty());
        if matches!(st, "UD" | "DD" | "AU") {
            assert_eq!(
                plan.commands,
                vec![vec!["rm", "-f", "--", "conflict.txt"]],
                "Theirs failed for status {st}"
            );
        } else {
            assert_eq!(
                plan.commands,
                vec![
                    vec!["checkout", "--theirs", "--", "conflict.txt"],
                    vec!["add", "--", "conflict.txt"],
                ],
                "Theirs failed for status {st}"
            );
        }
    }

    // Current: 存在するファイルは git add --、存在しないファイルは git rm -f --
    let paths = vec!["conflict.txt".to_string()];
    assert_eq!(
        build_resolve_plan(
            ResolveMode::Current,
            &paths,
            |_| Some(("UU", false)),
            |_| true,
            |_| true,
            |_| false,
            |_, _| None,
            |_| None,
        )
        .commands,
        vec![vec!["add", "--", "conflict.txt"]]
    );
    assert_eq!(
        build_resolve_plan(
            ResolveMode::Current,
            &paths,
            |_| Some(("DD", false)),
            |_| false,
            |_| false,
            |_| false,
            |_, _| None,
            |_| None,
        )
        .commands,
        vec![vec!["rm", "-f", "--", "conflict.txt"]]
    );
}

/// 「現在のファイルを採用」解消で、存在/削除が混在したパス群に対するコマンド生成を検証する。
#[test]
fn test_build_resolve_commands_current_mixed_existence() {
    let paths = vec![
        "exists.txt".to_string(),
        "deleted_dd.txt".to_string(),
        "also_exists.txt".to_string(),
        "manual_deleted.txt".to_string(),
    ];
    let plan = build_resolve_plan(
        ResolveMode::Current,
        &paths,
        |_| Some(("UU", false)),
        |p| matches!(p, "exists.txt" | "also_exists.txt"),
        |p| matches!(p, "exists.txt" | "also_exists.txt"),
        |_| false,
        |_, _| None,
        |_| None,
    );
    assert_eq!(
        plan.commands,
        vec![
            vec!["rm", "-f", "--", "deleted_dd.txt", "manual_deleted.txt"],
            vec!["add", "--", "exists.txt", "also_exists.txt"],
        ]
    );
}

/// サブモジュールコンフリクトの解消プラン構築と `ls-files -u` のステージパースを検証する。
#[test]
fn test_build_resolve_plan_submodule_and_parse_stage() {
    let ls_u = b"160000 1111111111111111111111111111111111111111 1\tlibs/sub_extra\0\
                    160000 2222222222222222222222222222222222222222 2\tlibs/sub\0\
                    100644 3333333333333333333333333333333333333333 3\tlibs/sub\0";
    assert_eq!(
        parse_unmerged_stage_entry_z(ls_u, "libs/sub", 2),
        Some((
            "160000".to_string(),
            "2222222222222222222222222222222222222222".to_string()
        ))
    );
    assert_eq!(
        parse_unmerged_stage_entry_z(ls_u, "libs/sub", 3),
        Some((
            "100644".to_string(),
            "3333333333333333333333333333333333333333".to_string()
        ))
    );
    assert_eq!(parse_unmerged_stage_entry_z(ls_u, "libs/sub", 1), None);

    let mixed = vec!["libs/sub".to_string(), "src/main.rs".to_string()];
    let ours_plan = build_resolve_plan(
        ResolveMode::Ours,
        &mixed,
        |p| match p {
            "libs/sub" => Some(("UU", true)),
            _ => Some(("UU", false)),
        },
        |_| true,
        |_| true,
        |_| true,
        |p, stage| {
            (p == "libs/sub" && stage == 2).then(|| {
                (
                    "160000".to_string(),
                    "2222222222222222222222222222222222222222".to_string(),
                )
            })
        },
        |_| Some("1111111111111111111111111111111111111111".to_string()),
    );
    assert_eq!(
        ours_plan.commands,
        vec![
            vec![
                "update-index",
                "--cacheinfo=160000,2222222222222222222222222222222222222222,libs/sub",
            ],
            vec!["checkout", "--ours", "--", "src/main.rs"],
            vec!["add", "--", "src/main.rs"],
        ]
    );
    assert_eq!(ours_plan.resolved_submodules, vec!["libs/sub"]);

    // 型コンフリクト（採用側が通常ファイル 100644）では checkout + add へフォールバックする
    let type_conflict_plan = build_resolve_plan(
        ResolveMode::Theirs,
        &["libs/sub".to_string()],
        |_| Some(("UU", true)),
        |_| true,
        |_| true,
        |_| false,
        |_, _| {
            Some((
                "100644".to_string(),
                "3333333333333333333333333333333333333333".to_string(),
            ))
        },
        |_| None,
    );
    assert_eq!(
        type_conflict_plan.commands,
        vec![
            vec!["checkout", "--theirs", "--", "libs/sub"],
            vec!["add", "--", "libs/sub"],
        ]
    );
    assert!(type_conflict_plan.resolved_submodules.is_empty());

    // すでにサブモジュール実体の HEAD が選択コミットと一致している場合はモーダル案内を抑止
    let already_synced_plan = build_resolve_plan(
        ResolveMode::Ours,
        &["libs/sub".to_string()],
        |_| Some(("UU", true)),
        |_| true,
        |_| true,
        |_| true,
        |_, _| {
            Some((
                "160000".to_string(),
                "2222222222222222222222222222222222222222".to_string(),
            ))
        },
        |_| Some("2222222222222222222222222222222222222222".to_string()),
    );
    assert_eq!(already_synced_plan.commands.len(), 1);
    assert!(already_synced_plan.resolved_submodules.is_empty());

    let del_plan = build_resolve_plan(
        ResolveMode::Ours,
        &["libs/sub".to_string()],
        |_| Some(("DU", true)),
        |_| false,
        |_| false,
        |_| false,
        |_, _| None,
        |_| None,
    );
    assert_eq!(del_plan.commands, vec![vec!["rm", "-f", "--", "libs/sub"]]);
    assert!(del_plan.resolved_submodules.is_empty());

    // Resolve Current: path_exists がディレクトリに対して false でも submod_dir_exists が true なら rm -f せず未初期化として扱う
    let cur_paths = vec![
        "sub_init".to_string(),
        "sub_uninit_dir".to_string(),
        "sub_deleted".to_string(),
    ];
    let cur_plan = build_resolve_plan(
        ResolveMode::Current,
        &cur_paths,
        |_| Some(("UU", true)),
        |_| false,
        |p| p != "sub_deleted",
        |p| p == "sub_init",
        |_, _| None,
        |_| None,
    );
    assert_eq!(
        cur_plan.commands,
        vec![
            vec!["rm", "-f", "--", "sub_deleted"],
            vec!["add", "--", "sub_init"],
        ]
    );
    assert_eq!(cur_plan.uninitialized_submodules, vec!["sub_uninit_dir"]);
    assert!(cur_plan.resolved_submodules.is_empty());
}

/// unstage 対象パスの展開時に `orig_path` が含まれ、重複が排除されることを検証する。
#[test]
fn test_expand_unstage_paths_includes_orig_path_and_dedups() {
    let staged = [
        FileChange {
            path: "src/new_name.rs".to_string(),
            orig_path: Some("src/old_name.rs".to_string()),
            status_code: "R ".to_string(),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        },
        FileChange {
            path: "src/copied.rs".to_string(),
            orig_path: Some("src/copy_src.rs".to_string()),
            status_code: "C ".to_string(),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        },
        FileChange {
            path: "src/modified.rs".to_string(),
            orig_path: None,
            status_code: "M ".to_string(),
            is_untracked: false,
            is_submodule: false,
            submodule_summary: None,
        },
    ];
    let selected = vec![
        "src/new_name.rs".to_string(),
        "src/copied.rs".to_string(),
        "src/modified.rs".to_string(),
        "src/old_name.rs".to_string(),
        "src/modified.rs".to_string(),
    ];
    let expanded = expand_unstage_paths(&selected, |p| staged.iter().find(|f| f.path == p));
    assert_eq!(
        expanded,
        vec![
            "src/new_name.rs",
            "src/old_name.rs",
            "src/copied.rs",
            "src/modified.rs"
        ]
    );
}

/// 非テキストマージコンフリクト（削除系・サブモジュール等）の判定を検証する。
#[test]
fn test_is_non_text_merge_conflict() {
    let make_fc = |status_code: &str, is_submodule: bool| FileChange {
        path: "p".to_string(),
        orig_path: None,
        status_code: status_code.to_string(),
        is_untracked: false,
        is_submodule,
        submodule_summary: None,
    };

    assert!(!is_non_text_merge_conflict(&make_fc("UU", false)));
    assert!(!is_non_text_merge_conflict(&make_fc("AA", false)));
    assert!(is_non_text_merge_conflict(&make_fc("UU", true)));
    for st in ["DU", "UD", "DD", "AU", "UA"] {
        assert!(is_non_text_merge_conflict(&make_fc(st, false)));
    }
}

/// ファイルパスのディレクトリ部とファイル名部への分割を検証する。
#[test]
fn test_split_file_dir_and_name() {
    assert_eq!(split_file_dir_and_name("Cargo.toml"), (None, "Cargo.toml"));
    assert_eq!(split_file_dir_and_name("target/"), (None, "target/"));
    assert_eq!(
        split_file_dir_and_name("crates/crustgit/src/views/changes.rs"),
        (Some("crates/crustgit/src/views/"), "changes.rs")
    );
    assert_eq!(
        split_file_dir_and_name("crates/sub/"),
        (Some("crates/"), "sub/")
    );
}

/// 連続パス表示で幅が狭い場合にファイル名部分を優先して残すフォーマットを検証する。
#[test]
fn test_format_continuous_path_parts_prioritizes_filename() {
    // ルート直下ファイル
    assert_eq!(
        format_continuous_path_parts("Cargo.toml", 40),
        (None, Cow::Borrowed("Cargo.toml"))
    );
    // 収まるパスは省略なし（ゼロアロケーション）
    assert_eq!(
        format_continuous_path_parts("src/views/changes.rs", 40),
        (
            Some(Cow::Borrowed("src/views/")),
            Cow::Borrowed("changes.rs")
        )
    );
    // 収まらない場合はファイル名を残して親ディレクトリのみ中央省略
    let (dir_opt, name) = format_continuous_path_parts(
        "target/release/build/very-long-crate-name-0123456789/out/lib-adler2.json",
        40,
    );
    assert_eq!(name.as_ref(), "lib-adler2.json");
    let dir = dir_opt.unwrap();
    assert!(dir.contains("..."));
    assert_eq!(dir.chars().count() + name.chars().count(), 40);
}

/// Staged / Unstaged セクションをまたいだ同時選択が禁止されることを検証する。
#[test]
fn test_cross_section_selection_prohibited() {
    let make_fc = |p: &str| FileChange {
        path: p.to_string(),
        orig_path: None,
        status_code: "M".to_string(),
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    };
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot {
            staged: vec![make_fc("a.rs"), make_fc("b.rs")],
            unstaged: vec![make_fc("c.rs"), make_fc("d.rs")],
            ..Default::default()
        },
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    // 1. Staged で a.rs を選択
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Staged,
        index: 0,
    });
    assert_eq!(app.selected_section, Some(ContextSection::Staged));
    assert_eq!(app.selected_paths.len(), 1);
    assert!(app.selected_paths.contains("a.rs"));

    // 2. Ctrl+クリックで他セクション (Unstaged: c.rs) をクリックしても Staged の選択は破棄される
    app.modifiers = Modifiers::CTRL;
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Unstaged,
        index: 0,
    });
    assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
    assert_eq!(app.selected_paths.len(), 1);
    assert!(app.selected_paths.contains("c.rs"));
    assert_eq!(
        app.last_selected_path,
        Some((ContextSection::Unstaged, "c.rs".to_string()))
    );

    // 3. Ctrl+Shift+クリックで他セクション (Staged: b.rs) をクリックしても Unstaged の選択は破棄され、b.rs のみ選択される
    app.modifiers = Modifiers::CTRL | Modifiers::SHIFT;
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Staged,
        index: 1,
    });
    assert_eq!(app.selected_section, Some(ContextSection::Staged));
    assert_eq!(app.selected_paths.len(), 1);
    assert!(app.selected_paths.contains("b.rs"));
    assert_eq!(
        app.last_selected_path,
        Some((ContextSection::Staged, "b.rs".to_string()))
    );

    // 4. 同一セクション内での Shift+クリックは範囲選択になる
    app.modifiers = Modifiers::SHIFT;
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Staged,
        index: 0,
    });
    assert_eq!(app.selected_section, Some(ContextSection::Staged));
    assert_eq!(app.selected_paths.len(), 2);
    assert!(app.selected_paths.contains("a.rs"));
    assert!(app.selected_paths.contains("b.rs"));

    // 5. 他セクションを右クリックしたら Staged の選択は破棄される
    app.modifiers = Modifiers::empty();
    let _ = app.update(Message::RowRightClicked {
        section: ContextSection::Unstaged,
        index: 1,
    });
    assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
    assert_eq!(app.selected_paths.len(), 1);
    assert!(app.selected_paths.contains("d.rs"));
}

/// 特殊状態（Merge/Rebase 等）での Amend 可否と Rebasing 中のコミット抑止ガードを検証する。
#[test]
fn test_special_status_guards_amend_and_rebasing_commit() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: "msg".to_string(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: true,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    // 1. SnapshotLoaded で特殊状態になった場合、amend が false にリセットされること
    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot {
            special_status: Some(SpecialStatus::Merging),
            ..Default::default()
        })),
    });
    assert!(!app.amend);

    // 2. 特殊状態中は ToggleAmend(true) が無視されること
    let _ = app.update(Message::ToggleAmend(true));
    assert!(!app.amend);

    // 3. Rebasing 中は Message::Commit が早期 return し busy にもエラーにもならないこと
    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot {
            special_status: Some(SpecialStatus::Rebasing),
            ..Default::default()
        })),
    });
    let _ = app.update(Message::Commit { push_after: false });
    assert!(!app.busy);
    assert!(app.active_modal.is_none());
}

/// コミットメッセージのタイトル行・本文への分割と再結合を検証する。
#[test]
fn test_split_and_join_commit_message() {
    // 1. 単一行のみ
    assert_eq!(
        split_commit_message("fix: bug"),
        ("fix: bug".to_string(), String::new())
    );

    // 2. 標準形式（2行目が空行、3行目以降がボディ）
    let merge_msg = "Merge branch 'feature/login' into main\n\n# Conflicts:\n#\tsrc/config.rs";
    assert_eq!(
        split_commit_message(merge_msg),
        (
            "Merge branch 'feature/login' into main".to_string(),
            "# Conflicts:\n#\tsrc/config.rs".to_string()
        )
    );

    // 3. 2行目が空でない場合でも2行目を落とさずボディへ格納
    let no_blank = "feat: title\nline 2\nline 3";
    assert_eq!(
        split_commit_message(no_blank),
        ("feat: title".to_string(), "line 2\nline 3".to_string())
    );

    // 4. CRLF 正規化と末尾空行のみの場合
    assert_eq!(
        split_commit_message("title\r\n   \r\n"),
        ("title".to_string(), String::new())
    );

    // 5. join_commit_message
    assert_eq!(join_commit_message("  feat: a  ", "   \n"), "feat: a");
    assert_eq!(
        join_commit_message("feat: a", "body line 1\nbody line 2\n"),
        "feat: a\n\nbody line 1\nbody line 2"
    );
}

/// Amend 時の既存メッセージ上書き確認モーダルの一連の遷移フローを検証する。
#[test]
fn test_amend_overwrite_confirm_modal_flow() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: "existing title".to_string(),
        commit_body: text_editor::Content::with_text("existing body"),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    // No 選択時は既存メッセージを保持したままモーダルを閉じる
    app.active_modal = Some(ActiveModal::AmendOverwriteConfirm(
        "prev title\n\nprev body".to_string(),
    ));
    let _ = app.update(Message::CancelAmendOverwrite);
    assert!(app.active_modal.is_none());
    assert_eq!(app.commit_title, "existing title");
    assert_eq!(app.commit_body.text().trim_end(), "existing body");

    // Yes 選択時は既存メッセージをクリアして直前コミットメッセージで上書きする
    app.active_modal = Some(ActiveModal::AmendOverwriteConfirm(
        "prev title\n\nprev body".to_string(),
    ));
    let _ = app.update(Message::ConfirmAmendOverwrite);
    assert!(app.active_modal.is_none());
    assert_eq!(app.commit_title, "prev title");
    assert_eq!(app.commit_body.text().trim_end(), "prev body");
}

/// コミットタイトルの改行サニタイズと、ウィンドウリサイズ時のフッター高クランプを検証する。
#[test]
fn test_commit_title_sanitizes_newlines_and_window_resize_clamps_footer_height() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 400.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 400.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    // タイトル欄への改行混入は単一の半角スペースへ正規化される
    let _ = app.update(Message::CommitTitleChanged(
        "feat: line1\r\nline2\nline3\rline4".to_string(),
    ));
    assert_eq!(app.commit_title, "feat: line1 line2 line3 line4");

    // ウィンドウ縮小時に footer_height が (size.height - 180.0).max(128.0) に再クランプされる
    let _ = app.update(Message::WindowResized(iced::Size::new(800.0, 400.0)));
    assert_eq!(app.window_size, iced::Size::new(800.0, 400.0));
    assert_eq!(app.footer_height, 220.0);

    // 極端に小さいウィンドウでも最小値 128.0 を下回らない
    let _ = app.update(Message::WindowResized(iced::Size::new(800.0, 200.0)));
    assert_eq!(app.footer_height, 128.0);
}

/// マージ中は Staged が空でもコミット（マージ完了）が許可されることを検証する。
#[test]
fn test_merging_allows_commit_with_empty_staged() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot {
            special_status: Some(SpecialStatus::Merging),
            ..Default::default()
        },
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: "Merge branch 'feat'".to_string(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: true,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    let _ = app.update(Message::Commit { push_after: false });
    assert!(app.active_modal.is_none());
    assert!(app.busy);
    assert_eq!(
        app.pending_commit_message.as_deref(),
        Some("Merge branch 'feat'")
    );
}

/// Git 操作完了時のエラーがリフレッシュを起動し、エラーモーダルを設定することを検証する。
#[test]
fn test_git_op_finished_error_triggers_refresh_and_sets_modal() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: true,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: Some("msg".to_string()),
        pending_resolved_submodules: vec!["sub".to_string()],
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    let _ = app.update(Message::GitOpFinished {
        result: Err("git checkout failed".to_string()),
        launch_push_after: false,
    });
    assert!(!app.busy);
    assert!(app.loading);
    assert!(app.pending_commit_message.is_none());
    assert!(app.pending_resolved_submodules.is_empty());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::Error(ref e)) if e == "git checkout failed"
    ));
}

/// ビジーオーバーレイ表示中はリフレッシュを抑止し、描画処理がパニックしないことを検証する。
#[test]
fn test_busy_overlay_blocks_refresh_and_views_without_panic() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: true,
        request_id: 5,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    // busy 中は Refresh が無視され request_id が増えない
    let _ = app.update(Message::Refresh);
    assert_eq!(app.request_id, 5);
    assert!(!app.loading);

    // busy 中に view() を呼んでもパニックしない
    let _ = app.view();
}

/// コンフリクトマーカー検出と「現在のファイルを採用」確認モーダルの一連のフローを検証する。
#[test]
fn test_file_has_conflict_markers_and_resolve_current_confirm_modal() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_conflict_markers");
    let marked = dir.join("marked.txt");
    let clean = dir.join("clean.txt");
    let binary = dir.join("bin.dat");
    let utf16 = dir.join("utf16.txt");

    fs::write(
        &marked,
        "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\nb\n",
    )
    .unwrap();
    fs::write(&clean, "a\nresolved\nb\n").unwrap();
    fs::write(&binary, b"\x00\x01<<<<<<< HEAD\n").unwrap();
    let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
    for unit in "<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feat\n".encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(&utf16, utf16_bytes).unwrap();

    assert!(file_has_conflict_markers(&marked));
    assert!(!file_has_conflict_markers(&clean));
    assert!(!file_has_conflict_markers(&binary));
    assert!(file_has_conflict_markers(&utf16));

    let mut app = ChangesApp {
        working_dir: dir.to_path_buf(),
        working_dir_display: dir.to_string_lossy().to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot {
            unmerged: vec![
                FileChange {
                    status_code: "UU".to_string(),
                    path: "marked.txt".to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: false,
                    submodule_summary: None,
                },
                FileChange {
                    status_code: "UU".to_string(),
                    path: "clean.txt".to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: false,
                    submodule_summary: None,
                },
            ],
            ..Default::default()
        },
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    let _ = app.update(Message::MenuResolve {
        mode: ResolveMode::Current,
        paths: vec!["marked.txt".to_string(), "clean.txt".to_string()],
    });
    assert!(!app.busy);
    match &app.active_modal {
        Some(ActiveModal::ResolveCurrentMarkersConfirm {
            paths,
            marked_paths,
        }) => {
            assert_eq!(
                paths,
                &vec!["marked.txt".to_string(), "clean.txt".to_string()]
            );
            assert_eq!(marked_paths, &vec!["marked.txt".to_string()]);
        }
        other => panic!("Expected ResolveCurrentMarkersConfirm, got {other:?}"),
    }
}

/// マージ継続時にコミットタイトルが空であればエラーとして拒否されることを検証する。
#[test]
fn test_continue_special_state_rejects_empty_title_for_merging() {
    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot {
            special_status: Some(SpecialStatus::Merging),
            ..Default::default()
        },
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: true,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    let _ = app.update(Message::ContinueSpecialState);
    assert!(!app.busy);
    assert!(matches!(app.active_modal, Some(ActiveModal::Error(_))));
}

/// ステータスコードの色判定が空白をトリムし、全コンフリクト種別を網羅していることを検証する。
#[test]
fn test_status_code_color_trims_and_covers_all_conflicts() {
    let theme = crate::theme::current_resolved_theme();
    let mod_color = crate::theme::color(theme, crate::theme::ColorKey::GitModified);
    let conflict_color = crate::theme::color(theme, crate::theme::ColorKey::GitConflict);
    assert_eq!(status_code_color("M "), mod_color);
    assert_eq!(status_code_color(" M"), mod_color);
    assert_eq!(status_code_color("T "), mod_color);
    for code in ["UU", "AA", "DD", "AU", "UA", "DU", "UD"] {
        assert_eq!(status_code_color(code), conflict_color);
    }
}

/// スナップショット更新時の選択項目プルーニングとサブモジュール補助関数を検証する。
#[test]
fn test_prune_selection_to_snapshot_and_submodule_helpers() {
    let dirty_only_sub = FileChange {
        status_code: " M".to_string(),
        path: "libs/sub".to_string(),
        orig_path: None,
        is_untracked: false,
        is_submodule: true,
        submodule_summary: Some(SubmoduleSummary {
            old_commit: Some("1111111".to_string()),
            new_commit: Some("1111111".to_string()),
            has_modified_content: true,
            has_untracked_content: false,
        }),
    };
    assert!(is_dirty_only_submodule(&dirty_only_sub));
    assert!(is_unstaged_revertable(&dirty_only_sub));

    let mut app = ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: Some(ContextSection::Unstaged),
        selected_paths: HashSet::from(["a.rs".to_string(), "b.rs".to_string()]),
        last_selected_path: Some((ContextSection::Unstaged, "b.rs".to_string())),
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    };

    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot {
            unstaged: vec![FileChange {
                status_code: " M".to_string(),
                path: "a.rs".to_string(),
                orig_path: None,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            }],
            ..Default::default()
        })),
    });
    assert_eq!(app.selected_section, Some(ContextSection::Unstaged));
    assert_eq!(app.selected_paths, HashSet::from(["a.rs".to_string()]));
    assert_eq!(app.last_selected_path, None);
}

fn make_test_app_for_tabs() -> ChangesApp {
    ChangesApp {
        working_dir: PathBuf::from("."),
        working_dir_display: ".".to_string(),
        window_size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        snapshot: ChangesSnapshot::default(),
        loading: false,
        busy: false,
        request_id: 1,
        active_tab: ActiveTab::StagedUnstaged,
        had_unmerged: false,
        ignored_loaded: false,
        ignored_fetched: false,
        filter_text: String::new(),
        filtered_unmerged_count: 0,
        filtered_staged_count: 0,
        filtered_unstaged_count: 0,
        filtered_ignored_count: 0,
        has_stageable_unstaged: false,
        collapsed_staged: false,
        collapsed_unstaged: false,
        scroll_offset_y: 0.0,
        unmerged_scroll_offset: 0.0,
        changes_scroll_offset: 0.0,
        ignored_scroll_offset: 0.0,
        viewport_height: 600.0,
        unmerged_scroll_id: Id::unique(),
        changes_scroll_id: Id::unique(),
        ignored_scroll_id: Id::unique(),
        cached_rows: Vec::new(),
        row_offsets: Vec::new(),
        last_refresh_at: None,
        selected_section: None,
        selected_paths: HashSet::new(),
        last_selected_path: None,
        modifiers: Modifiers::empty(),
        last_click: None,
        commit_title: String::new(),
        commit_body: text_editor::Content::new(),
        footer_height: 180.0,
        dragging_editor_splitter: false,
        drag_start_y: 0.0,
        drag_start_height: 180.0,
        preset_applied_for_special: false,
        pending_commit_message: None,
        pending_resolved_submodules: Vec::new(),
        amend: false,
        new_branch: false,
        new_branch_name: String::new(),
        context_menu: None,
        active_modal: None,
        settings: AppSettings::default(),
    }
}

fn make_test_fc(status_code: &str, path: &str) -> FileChange {
    FileChange {
        status_code: status_code.to_string(),
        path: path.to_string(),
        orig_path: None,
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    }
}

/// コンフリクト発生・解消のスナップショット遷移に応じて Unmerged タブが自動切替されることを検証する。
#[test]
fn test_auto_switch_unmerged_tab_on_snapshot_transitions() {
    let mut app = make_test_app_for_tabs();
    assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
    assert!(!app.had_unmerged);

    // 0 -> 1+: 自動で Unmerged タブへ切り替わる
    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot {
            unmerged: vec![make_test_fc("UU", "conflict.rs")],
            ..Default::default()
        })),
    });
    assert_eq!(app.active_tab, ActiveTab::Unmerged);
    assert!(app.had_unmerged);

    // コンフリクト継続中に手動で StagedUnstaged へ切り替え、再読み込みしても強制戻しされない
    let _ = app.update(Message::SwitchTab(ActiveTab::StagedUnstaged));
    assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot {
            unmerged: vec![make_test_fc("UU", "conflict.rs")],
            ..Default::default()
        })),
    });
    assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
    assert!(app.had_unmerged);

    // 再度 Unmerged タブへ戻してから 1+ -> 0 に遷移すると StagedUnstaged へ自動復帰する
    let _ = app.update(Message::SwitchTab(ActiveTab::Unmerged));
    assert_eq!(app.active_tab, ActiveTab::Unmerged);
    let _ = app.update(Message::SnapshotLoaded {
        request_id: 1,
        result: Box::new(Ok(ChangesSnapshot::default())),
    });
    assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
    assert!(!app.had_unmerged);
}

/// Ignored タブ切替時に選択がクリアされ、各タブのスクロール位置が保持されることを検証する。
#[test]
fn test_switch_tab_ignored_loads_clears_selection_and_preserves_scroll() {
    let mut app = make_test_app_for_tabs();
    app.scroll_offset_y = 120.0;
    app.selected_section = Some(ContextSection::Staged);
    app.selected_paths = HashSet::from(["a.rs".to_string()]);
    app.last_selected_path = Some((ContextSection::Staged, "a.rs".to_string()));
    app.context_menu = Some(ContextMenuState {
        position: Point::ORIGIN,
        section: ContextSection::Staged,
        paths: vec!["a.rs".to_string()],
        can_diff: true,
        can_merge: false,
    });

    assert_eq!(app.ignored_tab_label(), "Ignored (-)");
    let _ = app.update(Message::SwitchTab(ActiveTab::Ignored));
    assert_eq!(app.active_tab, ActiveTab::Ignored);
    assert!(app.ignored_loaded);
    assert!(!app.ignored_fetched);
    assert_eq!(app.ignored_tab_label(), "Ignored (...)");
    assert!(app.selected_section.is_none());
    assert!(app.selected_paths.is_empty());
    assert!(app.last_selected_path.is_none());
    assert!(app.context_menu.is_none());
    assert_eq!(app.changes_scroll_offset, 120.0);
    assert_eq!(app.scroll_offset_y, 0.0);

    // スナップショット読み込み完了後は Ignored (N) 表記になる
    let req_id = app.request_id;
    let _ = app.update(Message::SnapshotLoaded {
        request_id: req_id,
        result: Box::new(Ok(ChangesSnapshot {
            ignored: vec![make_test_fc("!!", "target/")],
            ..Default::default()
        })),
    });
    assert!(app.ignored_fetched);
    assert_eq!(app.ignored_tab_label(), "Ignored (1)");

    // Ignored タブでスクロール後に StagedUnstaged へ戻すと元のスクロール位置が復元される
    app.viewport_height = 100.0;
    app.snapshot.staged = (0..15)
        .map(|i| make_test_fc("M ", &format!("s{i}.rs")))
        .collect();
    app.snapshot.ignored = (0..15)
        .map(|i| make_test_fc("!!", &format!("i{i}.log")))
        .collect();
    app.rebuild_cached_rows();
    app.scroll_offset_y = 48.0;
    let _ = app.update(Message::SwitchTab(ActiveTab::StagedUnstaged));
    assert_eq!(app.ignored_scroll_offset, 48.0);
    assert_eq!(app.scroll_offset_y, 120.0);

    // 再度 Ignored へ切り替えると Ignored タブのスクロール位置が復元される
    let _ = app.update(Message::SwitchTab(ActiveTab::Ignored));
    assert_eq!(app.scroll_offset_y, 48.0);
}

/// アクティブタブごとの表示行キャッシュ（`cached_rows`）構築を検証する。
#[test]
fn test_cached_rows_per_active_tab() {
    let mut app = make_test_app_for_tabs();
    app.snapshot = ChangesSnapshot {
        unmerged: vec![make_test_fc("UU", "conflict.rs")],
        staged: vec![make_test_fc("M ", "staged.rs")],
        unstaged: vec![make_test_fc(" M", "unstaged.rs")],
        ignored: vec![make_test_fc("!!", "target/")],
        ..Default::default()
    };

    // Unmerged タブ: Unmerged のファイル行のみ（見出し行なし）
    app.active_tab = ActiveTab::Unmerged;
    app.rebuild_cached_rows();
    assert_eq!(app.cached_rows.len(), 1);
    assert!(matches!(
        app.cached_rows[0],
        CachedRow::File {
            section: ContextSection::Unmerged,
            index: 0,
            is_even: true
        }
    ));

    // StagedUnstaged タブ: Staged / Unstaged の見出し行 + ファイル行のみ
    app.active_tab = ActiveTab::StagedUnstaged;
    app.rebuild_cached_rows();
    assert_eq!(app.cached_rows.len(), 4);
    assert!(matches!(
        app.cached_rows[0],
        CachedRow::Header {
            section: ContextSection::Staged,
            has_top_margin: false,
            ..
        }
    ));
    assert!(matches!(
        app.cached_rows[1],
        CachedRow::File {
            section: ContextSection::Staged,
            ..
        }
    ));
    assert!(matches!(
        app.cached_rows[2],
        CachedRow::Header {
            section: ContextSection::Unstaged,
            has_top_margin: true,
            ..
        }
    ));
    assert!(matches!(
        app.cached_rows[3],
        CachedRow::File {
            section: ContextSection::Unstaged,
            ..
        }
    ));

    // Ignored タブ: Ignored のファイル行のみ（見出し行なし）
    app.active_tab = ActiveTab::Ignored;
    app.rebuild_cached_rows();
    assert_eq!(app.cached_rows.len(), 1);
    assert!(matches!(
        app.cached_rows[0],
        CachedRow::File {
            section: ContextSection::Ignored,
            index: 0,
            is_even: true
        }
    ));
}

/// フィルタ一致件数が 0 件でも空状態がパニックせず描画されることを検証する。
#[test]
fn test_filter_no_match_renders_empty_state_without_panic() {
    let mut app = make_test_app_for_tabs();
    app.ignored_loaded = true;
    app.ignored_fetched = true;
    app.snapshot = ChangesSnapshot {
        unmerged: vec![make_test_fc("UU", "conflict.rs")],
        staged: vec![make_test_fc("M ", "staged.rs")],
        unstaged: vec![make_test_fc(" M", "unstaged.rs")],
        ignored: vec![make_test_fc("!!", "target/")],
        ..Default::default()
    };

    // Ignored タブで一致しないフィルタを入力すると cached_rows が空になり、描画がパニックしない
    app.active_tab = ActiveTab::Ignored;
    let _ = app.update(Message::FilterChanged("no_such_file_xyz".to_string()));
    assert!(app.cached_rows.is_empty());
    assert_eq!(app.filtered_unmerged_count, 0);
    assert_eq!(app.filtered_staged_count, 0);
    assert_eq!(app.filtered_unstaged_count, 0);
    assert_eq!(app.filtered_ignored_count, 0);
    let _ = app.view_file_list();
    let _ = app.view();

    // Unmerged タブでも cached_rows が空になり、描画がパニックしない
    let _ = app.update(Message::SwitchTab(ActiveTab::Unmerged));
    assert!(app.cached_rows.is_empty());
    let _ = app.view_file_list();
    let _ = app.view();
}

/// `git status --porcelain -z` 出力のリネーム・重複行パースを検証する。
#[test]
fn test_parse_porcelain_z_rename_and_duplicate() {
    let raw = b"MM src/main.rs\0R  src/new_name.rs\0src/old_name.rs\0?? \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e.txt\0UU conflict.rs\0!! target/debug.log\0";
    let (unmerged, staged, unstaged, ignored) = parse_porcelain_z(raw);

    assert_eq!(unmerged.len(), 1);
    assert_eq!(unmerged[0].path, "conflict.rs");

    assert_eq!(staged.len(), 2);
    assert_eq!(staged[0].path, "src/main.rs");
    assert_eq!(staged[1].path, "src/new_name.rs");
    assert_eq!(staged[1].orig_path.as_deref(), Some("src/old_name.rs"));

    assert_eq!(unstaged.len(), 2);
    assert_eq!(unstaged[0].path, "src/main.rs");
    assert_eq!(unstaged[1].path, "日本語.txt");
    assert!(unstaged[1].is_untracked);

    assert_eq!(ignored.len(), 1);
    assert_eq!(ignored[0].status_code, "!!");
    assert_eq!(ignored[0].path, "target/debug.log");
}

/// マルチバイト文字が先頭に来た不正な `git status --porcelain -z` トークンでもパニックしないことを検証する。
#[test]
fn test_parse_porcelain_z_multibyte_prefix_does_not_panic() {
    let raw = "あいう\0?? valid.txt\0".as_bytes();
    let (unmerged, _staged, unstaged, ignored) = parse_porcelain_z(raw);

    assert!(unmerged.is_empty());
    assert!(ignored.is_empty());
    assert!(unstaged.iter().any(|f| f.path == "valid.txt"));
}

/// MERGE_MSG の整形で Conflicts コメント除去とブランチ名抽出が行われることを検証する。
#[test]
fn test_clean_merge_msg_with_conflicts_and_into_branch() {
    let raw = "Merge branch 'test2'\n\n# Conflicts:\n#\tsrc/main.rs\n#\tsrc/config.rs\n# Please enter a commit message.\n";
    let cleaned = clean_merge_msg(raw, Some("main")).unwrap();
    assert_eq!(
        cleaned,
        "Merge branch 'test2' into main\n\n# Conflicts:\n#    src/main.rs\n#    src/config.rs"
    );
}

/// スペースインデントされた MERGE_MSG コメントと通常メッセージの整形を検証する。
#[test]
fn test_clean_merge_msg_space_indent_and_non_merge() {
    let raw = "feat: cherry-pick target\n\n# Conflicts:\n#   src/space.rs\n#\tsrc/tab.rs\n# Please enter a commit message.\n";
    let cleaned = clean_merge_msg(raw, None).unwrap();
    assert_eq!(
        cleaned,
        "feat: cherry-pick target\n\n# Conflicts:\n#   src/space.rs\n#    src/tab.rs"
    );
}

/// MERGE_MSG の CRLF 正規化とタブサニタイズを検証する。
#[test]
fn test_clean_merge_msg_sanitizes_crlf_and_tabs() {
    let raw = "Merge branch 'feat'\r\n\tindented detail\x07\r\n# Conflicts:\r\n#\ta.rs\r\n";
    let cleaned = clean_merge_msg(raw, Some("main")).unwrap();
    assert!(!cleaned.contains('\r'));
    assert!(!cleaned.contains('\t'));
    assert!(!cleaned.contains('\x07'));
    assert_eq!(
        cleaned,
        "Merge branch 'feat' into main\n    indented detail\n# Conflicts:\n#    a.rs"
    );
}

/// `ls-files -z` からの gitlink 抽出とサブモジュールスナップショット生成を検証する。
#[test]
fn test_parse_gitlinks_ls_z_and_submodule_snapshot() {
    let ls_files_raw = b"100644 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 0\tREADME.md\x00160000 1111111111111111111111111111111111111111 0\tlibs/sub\0";
    let index_map = parse_gitlinks_ls_z(ls_files_raw, false);
    assert_eq!(index_map.len(), 1);
    assert_eq!(
        index_map.get("libs/sub").map(String::as_str),
        Some("1111111111111111111111111111111111111111")
    );

    let ls_tree_raw = b"160000 commit 2222222222222222222222222222222222222222\tlibs/sub\0";
    let head_map = parse_gitlinks_ls_z(ls_tree_raw, true);
    assert_eq!(
        head_map.get("libs/sub").map(String::as_str),
        Some("2222222222222222222222222222222222222222")
    );
}

/// 特殊ステータスなし時に `SQUASH_MSG` が不要に読み込まれないことを検証する。
#[test]
fn test_read_squash_msg_when_no_special_status() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_squash_msg");
    let squash_path = dir.join("SQUASH_MSG");
    fs::write(
        &squash_path,
        "Squashed commit of the following:\n\ncommit 1234567\nAuthor: Test <test@example.com>\n\n    feat: add squash support\n# Please enter the commit message.\n",
    )
    .unwrap();

    let msg = read_special_commit_message(&dir, None, Some("main"));
    assert_eq!(
        msg.as_deref(),
        Some(
            "Squashed commit of the following:\n\ncommit 1234567\nAuthor: Test <test@example.com>\n\n    feat: add squash support"
        )
    );
}

/// porcelain v2 出力で sub フィールドが `N` でもモード `160000` からサブモジュールを検出できることを検証する。
#[test]
fn test_parse_porcelain_v2_z_detects_submodule_by_160000_mode_when_sub_is_n() {
    let raw = b"u DD N... 160000 160000 000000 000000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 0000000000000000000000000000000000000000 libs/deleted_sub\0";
    let (_branch, unmerged, _staged, _unstaged, _ignored) = parse_porcelain_v2_z(raw);
    assert_eq!(unmerged.len(), 1);
    assert_eq!(unmerged[0].path, "libs/deleted_sub");
    assert_eq!(unmerged[0].status_code, "DD");
    assert!(unmerged[0].is_submodule);
}

/// porcelain v2 の `RM` ステータスで `orig_path` が Staged 側のみに保持されることを検証する。
#[test]
fn test_parse_porcelain_v2_z_rm_keeps_orig_path_only_on_staged() {
    let raw = b"2 RM N... 100644 100644 100644 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 R100 src/new.rs\0src/old.rs\0";
    let (_branch, _unmerged, staged, unstaged, _ignored) = parse_porcelain_v2_z(raw);
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].path, "src/new.rs");
    assert_eq!(staged[0].orig_path.as_deref(), Some("src/old.rs"));
    assert_eq!(unstaged.len(), 1);
    assert_eq!(unstaged[0].path, "src/new.rs");
    assert_eq!(unstaged[0].orig_path, None);
}

/// 2つ目のセクションヘッダーの行オフセットに上余白が含まれることを検証する。
#[test]
fn test_section_header_row_offsets_include_top_margin_for_second_header() {
    let mut app = make_test_app_for_tabs();
    app.active_tab = ActiveTab::StagedUnstaged;
    app.snapshot = ChangesSnapshot {
        staged: vec![make_test_fc("M ", "staged.rs")],
        unstaged: vec![make_test_fc(" M", "unstaged.rs")],
        ..Default::default()
    };
    app.rebuild_cached_rows();

    assert_eq!(app.row_offsets.len(), 5);
    assert_eq!(app.row_offsets[0], 0.0);
    // 先頭見出し（Staged Changes）: 28.0
    assert_eq!(app.row_offsets[1] - app.row_offsets[0], HEADER_ROW_HEIGHT);
    // Staged ファイル行: 24.0
    assert_eq!(app.row_offsets[2] - app.row_offsets[1], ROW_HEIGHT);
    // 2 つ目の見出し（Unstaged Changes）: 28.0 + 10.0 = 38.0
    assert_eq!(
        app.row_offsets[3] - app.row_offsets[2],
        HEADER_ROW_HEIGHT + HEADER_TOP_MARGIN
    );
    // Unstaged ファイル行: 24.0
    assert_eq!(app.row_offsets[4] - app.row_offsets[3], ROW_HEIGHT);

    // 描画がパニックしないことも確認
    let _ = app.view_file_list();
}

/// スナップショット読み込み後に古いスクロール位置がクランプされ、描画がパニックしないことを検証する。
#[test]
fn test_snapshot_loaded_clamps_stale_scroll_offset_and_views_without_panic() {
    let mut app = make_test_app_for_tabs();
    app.scroll_offset_y = 500.0;
    app.viewport_height = 400.0;

    let _ = app.update(Message::SnapshotLoaded {
        request_id: app.request_id,
        result: Box::new(Ok(ChangesSnapshot {
            staged: vec![make_test_fc("M ", "only_one.rs")],
            ..Default::default()
        })),
    });

    assert_eq!(app.scroll_offset_y, 0.0);
    let _ = app.view_file_list();
}

/// セクション折りたたみで高さが縮んだ際にスクロール位置がクランプされることを検証する。
#[test]
fn test_toggle_section_clamps_scroll_offset_when_height_shrinks() {
    let mut app = make_test_app_for_tabs();
    app.viewport_height = 200.0;
    let staged: Vec<FileChange> = (0..40)
        .map(|i| make_test_fc("M ", &format!("file_{i}.rs")))
        .collect();
    let _ = app.update(Message::SnapshotLoaded {
        request_id: app.request_id,
        result: Box::new(Ok(ChangesSnapshot {
            staged,
            ..Default::default()
        })),
    });

    app.scroll_offset_y = 600.0;
    let _ = app.update(Message::ToggleSection(ContextSection::Staged));
    assert_eq!(app.scroll_offset_y, 0.0);
}

/// タブごとに異なる `scroll_id` が返されることを検証する。
#[test]
fn test_current_scroll_id_differs_per_tab() {
    let mut app = make_test_app_for_tabs();
    app.active_tab = ActiveTab::Unmerged;
    let id_unmerged = app.current_scroll_id();
    app.active_tab = ActiveTab::StagedUnstaged;
    let id_changes = app.current_scroll_id();
    app.active_tab = ActiveTab::Ignored;
    let id_ignored = app.current_scroll_id();

    assert_ne!(id_unmerged, id_changes);
    assert_ne!(id_changes, id_ignored);
    assert_ne!(id_unmerged, id_ignored);
}

/// `build_resolve_plan` が大量パス（8KB 超）をチャンク分割してコマンド生成することを検証する。
#[test]
fn test_build_resolve_plan_chunks_large_path_lists() {
    let long_paths: Vec<String> = (0..200)
        .map(|i| format!("deeply/nested/directory/path_{i:04}_{}.txt", "x".repeat(80)))
        .collect();
    let is_even = |p: &str| {
        p.split('_')
            .nth(1)
            .and_then(|s| s.parse::<usize>().ok())
            .is_some_and(|n| n % 2 == 0)
    };

    // Ours: rm_paths と co_paths の両方が複数チャンクへ分割される
    let ours_plan = build_resolve_plan(
        ResolveMode::Ours,
        &long_paths,
        |p| Some((if is_even(p) { "DU" } else { "UU" }, false)),
        |_| true,
        |_| true,
        |_| false,
        |_, _| None,
        |_| None,
    );
    let rm_count = ours_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("rm"))
        .count();
    let co_count = ours_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("checkout"))
        .count();
    let add_count = ours_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("add"))
        .count();
    assert!(
        rm_count >= 2,
        "expected rm commands to be chunked, got {rm_count}"
    );
    assert!(
        co_count >= 2,
        "expected checkout commands to be chunked, got {co_count}"
    );
    assert!(
        add_count >= 2,
        "expected add commands to be chunked, got {add_count}"
    );

    // Theirs: co_paths が複数チャンクへ分割される
    let theirs_plan = build_resolve_plan(
        ResolveMode::Theirs,
        &long_paths,
        |_| Some(("UU", false)),
        |_| true,
        |_| true,
        |_| false,
        |_, _| None,
        |_| None,
    );
    let theirs_co_count = theirs_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("checkout"))
        .count();
    assert!(
        theirs_co_count >= 2,
        "expected theirs checkout commands to be chunked, got {theirs_co_count}"
    );

    // Current: rm_paths と add_paths の両方が複数チャンクへ分割される
    let current_plan = build_resolve_plan(
        ResolveMode::Current,
        &long_paths,
        |_| Some(("UU", false)),
        is_even,
        |_| true,
        |_| false,
        |_, _| None,
        |_| None,
    );
    let cur_rm_count = current_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("rm"))
        .count();
    let cur_add_count = current_plan
        .commands
        .iter()
        .filter(|c| c.first().map(String::as_str) == Some("add"))
        .count();
    assert!(
        cur_rm_count >= 2 && cur_add_count >= 2,
        "expected current rm/add commands to be chunked, got rm={cur_rm_count}, add={cur_add_count}"
    );
}

/// 長文エラー・大量パス確認・複数 Submodule・CommitHistory（空・少数）の各モーダル `view()` がパニックしないことを検証する。
#[test]
fn test_modals_view_do_not_panic_with_long_or_few_items() {
    let mut app = make_test_app_for_tabs();

    // Error（長文）
    app.active_modal = Some(ActiveModal::Error("error line\n".repeat(200)));
    let _ = app.view();

    // ResolveCurrentMarkersConfirm（大量パス）
    let many_paths: Vec<String> = (0..100).map(|i| format!("src/conflict_{i}.rs")).collect();
    app.active_modal = Some(ActiveModal::ResolveCurrentMarkersConfirm {
        paths: many_paths.clone(),
        marked_paths: many_paths,
    });
    let _ = app.view();

    // SubmoduleConflictResolved（複数パス）
    app.active_modal = Some(ActiveModal::SubmoduleConflictResolved(
        (0..20).map(|i| format!("libs/sub_{i}")).collect(),
    ));
    let _ = app.view();

    // CommitHistory（空）
    app.settings.commit_message_history.clear();
    app.active_modal = Some(ActiveModal::CommitHistory);
    let _ = app.view();

    // CommitHistory（少数）
    app.settings.commit_message_history = vec![
        "feat: first".to_string(),
        "fix: second\n\ndetails".to_string(),
    ];
    app.active_modal = Some(ActiveModal::CommitHistory);
    let _ = app.view();
}

/// `Create Stash` 実行中（`loading == true`）は Cancel が無視され、ウィンドウクローズも抑止されることを検証する。
#[test]
fn test_create_stash_loading_guards_cancel_and_window_close() {
    use crate::views::components::create_stash::{CreateStashMsg, CreateStashState};

    let mut app = make_test_app_for_tabs();
    let mut state = CreateStashState::new(PathBuf::from("."));
    assert!(!state.is_loading());

    // Submit により loading 状態へ移行
    let _ = state.update(CreateStashMsg::Submit);
    assert!(state.is_loading());

    app.active_modal = Some(ActiveModal::CreateStash(state));
    assert!(app.is_busy_for_close());

    // loading 中の Cancel は無視され、モーダルは開いたまま
    let _ = app.update(Message::CreateStash(CreateStashMsg::Cancel));
    assert!(matches!(
        &app.active_modal,
        Some(ActiveModal::CreateStash(s)) if s.is_loading()
    ));

    // loading 中の EscapePressed でもモーダルは閉じない（is_busy_for_close が true）
    let _ = app.update(Message::EscapePressed);
    assert!(matches!(
        &app.active_modal,
        Some(ActiveModal::CreateStash(s)) if s.is_loading()
    ));

    // loading 中の WindowCloseRequested でも閉じられない（is_busy_for_close が true）
    let _ = app.update(Message::WindowCloseRequested(iced::window::Id::unique()));
    assert!(app.is_busy_for_close());
    assert!(matches!(
        app.active_modal,
        Some(ActiveModal::CreateStash(_))
    ));
}

/// `delete_untracked_files` がパストラバーサルを拒否し、末尾 `/` 付き未追跡ディレクトリを正常削除できることを検証する。
#[test]
fn test_delete_untracked_files_validates_paths_and_allows_trailing_slash_dir() {
    let dir = crate::test_support::TestTempDir::new("crustgit_test_delete_untracked");
    let sub_dir = dir.join("untracked_dir");
    fs::create_dir_all(&sub_dir).unwrap();
    fs::write(sub_dir.join("file.txt"), "hello").unwrap();

    // 不正パス（パストラバーサル・絶対パス・空）は拒否される
    assert!(delete_untracked_files(dir.path(), &["../outside.txt".to_string()]).is_err());
    assert!(delete_untracked_files(dir.path(), &["a/../b.txt".to_string()]).is_err());
    assert!(delete_untracked_files(dir.path(), &["/abs/path".to_string()]).is_err());
    assert!(delete_untracked_files(dir.path(), &["/".to_string()]).is_err());
    assert!(delete_untracked_files(dir.path(), &["".to_string()]).is_err());
    assert!(sub_dir.exists());

    // 末尾 `/` 付き未追跡ディレクトリは正常削除できる
    delete_untracked_files(dir.path(), &["untracked_dir/".to_string()]).unwrap();
    assert!(!sub_dir.exists());
}

/// `SnapshotLoaded` による `Unmerged` 自動切替・復帰時に選択とコンテキストメニューがクリアされ、
/// スクロール位置が退避・復元されることを検証する。
#[test]
fn test_snapshot_auto_tab_switch_clears_selection_and_restores_scroll() {
    let make_fc = |p: &str, code: &str| FileChange {
        path: p.to_string(),
        orig_path: None,
        status_code: code.to_string(),
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    };
    let mut app = make_test_app_for_tabs();
    app.viewport_height = 100.0;
    app.active_tab = ActiveTab::StagedUnstaged;
    app.scroll_offset_y = 60.0;
    app.selected_section = Some(ContextSection::Unstaged);
    app.selected_paths.insert("u0.rs".to_string());
    app.last_selected_path = Some((ContextSection::Unstaged, "u0.rs".to_string()));
    app.context_menu = Some(ContextMenuState {
        position: Point::ORIGIN,
        section: ContextSection::Unstaged,
        paths: vec!["u0.rs".to_string()],
        can_diff: true,
        can_merge: false,
    });

    // Unmerged 発生で自動切替
    let unmerged_snap = ChangesSnapshot {
        unmerged: (0..10)
            .map(|i| make_fc(&format!("c{i}.rs"), "UU"))
            .collect(),
        unstaged: (0..20).map(|i| make_fc(&format!("u{i}.rs"), "M")).collect(),
        ..Default::default()
    };
    let _ = app.update(Message::SnapshotLoaded {
        request_id: app.request_id,
        result: Box::new(Ok(unmerged_snap)),
    });
    assert_eq!(app.active_tab, ActiveTab::Unmerged);
    assert_eq!(app.changes_scroll_offset, 60.0);
    assert!(app.selected_section.is_none());
    assert!(app.selected_paths.is_empty());
    assert!(app.last_selected_path.is_none());
    assert!(app.context_menu.is_none());
    assert_eq!(app.scroll_offset_y, 0.0);

    // Unmerged 側でスクロール・選択・コンテキストメニューを設定
    app.scroll_offset_y = 40.0;
    app.selected_section = Some(ContextSection::Unmerged);
    app.selected_paths.insert("c0.rs".to_string());
    app.last_selected_path = Some((ContextSection::Unmerged, "c0.rs".to_string()));
    app.context_menu = Some(ContextMenuState {
        position: Point::ORIGIN,
        section: ContextSection::Unmerged,
        paths: vec!["c0.rs".to_string()],
        can_diff: false,
        can_merge: true,
    });

    // Unmerged 解消で StagedUnstaged へ自動復帰
    let resolved_snap = ChangesSnapshot {
        unstaged: (0..20).map(|i| make_fc(&format!("u{i}.rs"), "M")).collect(),
        ..Default::default()
    };
    let _ = app.update(Message::SnapshotLoaded {
        request_id: app.request_id,
        result: Box::new(Ok(resolved_snap)),
    });
    assert_eq!(app.active_tab, ActiveTab::StagedUnstaged);
    assert_eq!(app.unmerged_scroll_offset, 40.0);
    assert!(app.selected_section.is_none());
    assert!(app.selected_paths.is_empty());
    assert!(app.last_selected_path.is_none());
    assert!(app.context_menu.is_none());
    assert_eq!(app.scroll_offset_y, 60.0);
}

/// `Ignored` 初回取得失敗時に `ignored_loaded` が `false` へ戻りラベルが `Ignored (-)` になることを検証する。
#[test]
fn test_ignored_initial_fetch_error_resets_loaded_flag_and_label() {
    let mut app = make_test_app_for_tabs();
    assert!(!app.ignored_loaded);
    assert!(!app.ignored_fetched);
    assert_eq!(app.ignored_tab_label(), "Ignored (-)");

    // 初回 Ignored タブ切替でローディング状態になる
    let _ = app.update(Message::SwitchTab(ActiveTab::Ignored));
    assert!(app.ignored_loaded);
    assert!(!app.ignored_fetched);
    assert_eq!(app.ignored_tab_label(), "Ignored (...)");

    // 取得失敗でフラグとラベルが未取得状態へ戻る
    let _ = app.update(Message::SnapshotLoaded {
        request_id: app.request_id,
        result: Box::new(Err("git status failed".to_string())),
    });
    assert!(!app.ignored_loaded);
    assert!(!app.ignored_fetched);
    assert_eq!(app.ignored_tab_label(), "Ignored (-)");
}

/// 同一セクション内の連続 `Shift+Click` でアンカー（`last_selected_path`）が移動しないことを検証する。
#[test]
fn test_shift_click_keeps_anchor_within_same_section() {
    let make_fc = |p: &str| FileChange {
        path: p.to_string(),
        orig_path: None,
        status_code: "M".to_string(),
        is_untracked: false,
        is_submodule: false,
        submodule_summary: None,
    };
    let mut app = make_test_app_for_tabs();
    app.snapshot.unstaged = vec![
        make_fc("a.rs"),
        make_fc("b.rs"),
        make_fc("c.rs"),
        make_fc("d.rs"),
    ];

    // アンカーを b.rs (index 1) に設定
    app.modifiers = Modifiers::empty();
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Unstaged,
        index: 1,
    });
    assert_eq!(
        app.last_selected_path,
        Some((ContextSection::Unstaged, "b.rs".to_string()))
    );

    // Shift+Click で d.rs (index 3) まで範囲選択 -> アンカーは b.rs のまま
    app.modifiers = Modifiers::SHIFT;
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Unstaged,
        index: 3,
    });
    assert_eq!(
        app.last_selected_path,
        Some((ContextSection::Unstaged, "b.rs".to_string()))
    );
    assert_eq!(app.selected_paths.len(), 3);
    assert!(app.selected_paths.contains("b.rs"));
    assert!(app.selected_paths.contains("c.rs"));
    assert!(app.selected_paths.contains("d.rs"));

    // 続けて Shift+Click で a.rs (index 0) を選択 -> b.rs をアンカーに a.rs..=b.rs が選択される
    let _ = app.update(Message::RowClicked {
        section: ContextSection::Unstaged,
        index: 0,
    });
    assert_eq!(
        app.last_selected_path,
        Some((ContextSection::Unstaged, "b.rs".to_string()))
    );
    assert_eq!(app.selected_paths.len(), 2);
    assert!(app.selected_paths.contains("a.rs"));
    assert!(app.selected_paths.contains("b.rs"));
}

/// `CreateStash` 実行中に `WindowFocused` を受けてもリフレッシュが発火しないことを検証する。
#[test]
fn test_window_focused_ignored_while_create_stash_loading() {
    use crate::views::components::create_stash::{CreateStashMsg, CreateStashState};

    let mut app = make_test_app_for_tabs();
    let initial_req = app.request_id;
    let mut state = CreateStashState::new(PathBuf::from("."));
    let _ = state.update(CreateStashMsg::Submit);
    assert!(state.is_loading());
    app.active_modal = Some(ActiveModal::CreateStash(state));

    let _ = app.update(Message::WindowFocused);
    assert!(!app.loading);
    assert_eq!(app.request_id, initial_req);
}

/// `EscapePressed` でモーダル → コンテキストメニューの順に 1 段階ずつ閉じることを検証する。
#[test]
fn test_escape_closes_modal_then_context_menu() {
    let mut app = make_test_app_for_tabs();
    app.active_modal = Some(ActiveModal::Error("boom".to_string()));
    app.context_menu = Some(ContextMenuState {
        position: Point::new(10.0, 20.0),
        section: ContextSection::Unstaged,
        paths: vec!["a.rs".to_string()],
        can_diff: true,
        can_merge: false,
    });

    let _ = app.update(Message::EscapePressed);
    assert!(app.active_modal.is_none());
    assert!(app.context_menu.is_some());

    let _ = app.update(Message::EscapePressed);
    assert!(app.context_menu.is_none());
}
