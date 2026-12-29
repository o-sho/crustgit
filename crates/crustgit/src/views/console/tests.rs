//! コンソール画面および補助ロジックのユニットテスト。

use std::path::Path;

use super::data::*;
use super::*;

/// Git URL 判定が有効な URL を受け入れ、オプション注入（`--`）や `ext::` プロトコル・改行混入を拒否することを検証する。
#[test]
fn test_is_git_url() {
    assert!(is_git_url("https://github.com/user/repo.git"));
    assert!(is_git_url("git@github.com:user/repo.git"));
    assert!(is_git_url("ssh://git@example.com/repo.git"));
    assert!(!is_git_url("hello world"));
    assert!(!is_git_url("--upload-pack=evil"));
    assert!(!is_git_url("ext::sh -c evil"));
    assert!(!is_git_url(
        "https://github.com/user/repo.git\n--upload-pack=evil"
    ));
}

/// URL からリポジトリ名を抽出し、空文字・ハイフン始まり・`..` を拒否することを検証する。
#[test]
fn test_extract_repo_name() {
    assert_eq!(
        extract_repo_name("https://github.com/user/crustgit.git"),
        Some("crustgit".to_string())
    );
    assert_eq!(
        extract_repo_name("git@github.com:user/my-app/"),
        Some("my-app".to_string())
    );
    assert_eq!(extract_repo_name(""), None);
    assert_eq!(extract_repo_name("https://example.com/-evil.git"), None);
    assert_eq!(extract_repo_name("https://example.com/.."), None);
}

/// `git clone` コマンド生成が `--` 区切りと `--branch` / `--single-branch` 指定・入力バリデーションを満たすことを検証する。
#[test]
fn test_console_clone_build_commands_uses_double_dash_and_validates() {
    let mut view = ConsoleView::new(
        Action::Clone,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    view.mode = ConsoleMode::Clone {
        url: "https://github.com/user/crustgit.git".to_string(),
        use_dir_name: true,
        dir_name: "my-dir".to_string(),
        dir_name_edited: true,
        use_depth: true,
        depth: "1".to_string(),
        use_branch: false,
        branch: String::new(),
        clone_submodules: false,
        sparse_checkout: false,
    };
    let cmds = view.build_git_commands().unwrap();
    assert_eq!(
        cmds,
        vec![vec![
            "clone",
            "--progress",
            "--depth",
            "1",
            "--",
            "https://github.com/user/crustgit.git",
            "my-dir",
        ]]
    );

    // Branch/Tag 指定時は --branch <ref> --single-branch を付与すること
    if let ConsoleMode::Clone {
        use_branch, branch, ..
    } = &mut view.mode
    {
        *use_branch = true;
        *branch = "release/v1.0".to_string();
    }
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "clone",
            "--progress",
            "--depth",
            "1",
            "--branch",
            "release/v1.0",
            "--single-branch",
            "--",
            "https://github.com/user/crustgit.git",
            "my-dir",
        ]]
    );

    // Branch/Tag チェック ON でも空欄時は省略されること（案B）
    if let ConsoleMode::Clone { branch, .. } = &mut view.mode {
        *branch = "   ".to_string();
    }
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "clone",
            "--progress",
            "--depth",
            "1",
            "--",
            "https://github.com/user/crustgit.git",
            "my-dir",
        ]]
    );

    // 不正な Branch/Tag 名は拒否されること
    if let ConsoleMode::Clone { branch, .. } = &mut view.mode {
        *branch = "-evil-ref".to_string();
    }
    assert!(view.build_git_commands().is_err());

    // 元の有効状態に戻してから URL / ディレクトリ名チェック
    if let ConsoleMode::Clone {
        use_branch, branch, ..
    } = &mut view.mode
    {
        *use_branch = false;
        branch.clear();
    }

    // `-` 始まりの URL やディレクトリ名は拒否されること
    if let ConsoleMode::Clone { url, .. } = &mut view.mode {
        *url = "--upload-pack=evil".to_string();
    }
    assert!(view.build_git_commands().is_err());

    if let ConsoleMode::Clone { url, dir_name, .. } = &mut view.mode {
        *url = "https://github.com/user/crustgit.git".to_string();
        *dir_name = "-evil-dir".to_string();
    }
    assert!(view.build_git_commands().is_err());
}

/// Switch / Merge / DeleteRemoteBranch / Push の各コマンド生成で `--` 区切りが正しく付与されることを検証する。
#[test]
fn test_console_push_switch_merge_delete_remote_branch_double_dash() {
    let mut view = ConsoleView::new(
        Action::Switch,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        Some("tags/v1.0.0".to_string()),
        false,
    );
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "switch",
            "--progress",
            "--detach",
            "--",
            "refs/tags/v1.0.0"
        ]]
    );

    view.mode = ConsoleMode::Switch {
        target: "refs/tags/v2.0.0".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "switch",
            "--progress",
            "--detach",
            "--",
            "refs/tags/v2.0.0"
        ]]
    );

    view.mode = ConsoleMode::Switch {
        target: "remotes/origin/main".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "switch",
            "--progress",
            "--track",
            "--",
            "refs/remotes/origin/main"
        ]]
    );

    view.mode = ConsoleMode::Switch {
        target: "refs/remotes/origin/topic".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "switch",
            "--progress",
            "--track",
            "--",
            "refs/remotes/origin/topic"
        ]]
    );

    view.mode = ConsoleMode::Switch {
        target: "refs/heads/main".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["switch", "--progress", "--", "main"]]
    );

    view.mode = ConsoleMode::Switch {
        target: "feature/local".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["switch", "--progress", "--", "feature/local"]]
    );

    view.mode = ConsoleMode::Switch {
        target: "-evil".to_string(),
    };
    assert!(view.build_git_commands().is_err());

    view.mode = ConsoleMode::Merge {
        target: "feature/x".to_string(),
        ff_only: true,
        no_commit: false,
        squash: false,
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["merge", "--progress", "--ff-only", "--", "feature/x"]]
    );

    view.mode = ConsoleMode::Merge {
        target: "refs/heads/feature/x".to_string(),
        ff_only: false,
        no_commit: false,
        squash: false,
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["merge", "--progress", "--", "refs/heads/feature/x"]]
    );

    view.mode = ConsoleMode::DeleteRemoteBranch {
        remote: "origin".to_string(),
        branch: "feat/y".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "push",
            "--progress",
            "--delete",
            "--",
            "origin",
            "refs/heads/feat/y"
        ]]
    );

    view.mode = ConsoleMode::DeleteRemoteBranch {
        remote: "origin".to_string(),
        branch: "refs/heads/feat/y".to_string(),
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "push",
            "--progress",
            "--delete",
            "--",
            "origin",
            "refs/heads/feat/y"
        ]]
    );

    view.mode = ConsoleMode::Push {
        force_with_lease: true,
        include_tags: false,
        needs_remote_setup: true,
        set_upstream: true,
        remote_name: "origin".to_string(),
        remote_url: "https://github.com/user/repo.git".to_string(),
        target_ref: None,
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![
            vec![
                "remote",
                "add",
                "--",
                "origin",
                "https://github.com/user/repo.git"
            ],
            vec![
                "push",
                "--progress",
                "-u",
                "--force-with-lease",
                "--",
                "origin",
                "HEAD"
            ],
        ]
    );
}

/// `cleanup_target_arg` がリポジトリルートでは None、サブディレクトリでは相対パスを返すことを検証する。
#[test]
fn test_cleanup_target_arg() {
    assert_eq!(
        cleanup_target_arg(Path::new("/repo"), Path::new("/repo")),
        None
    );
    assert_eq!(
        cleanup_target_arg(Path::new("/repo"), Path::new("/repo/src/sub")),
        Some("src/sub".to_string())
    );
}

/// `git push` 出力から rejected エラー（non-fast-forward 等）を検出できることを検証する。
#[test]
fn test_detect_push_rejected() {
    assert!(detect_push_rejected(&[
        " ! [rejected] main -> main (non-fast-forward)".to_string()
    ]));
    assert!(!detect_push_rejected(
        &["Everything up-to-date".to_string()]
    ));
}

/// 各 `ConsoleMode` について、認証情報（askpass）を必要とするかどうかが正しく判定されることを検証する。
#[test]
fn test_console_mode_requires_askpass() {
    assert!(
        ConsoleMode::Clone {
            url: String::new(),
            use_dir_name: false,
            dir_name: String::new(),
            dir_name_edited: false,
            use_depth: false,
            depth: String::new(),
            use_branch: false,
            branch: String::new(),
            clone_submodules: false,
            sparse_checkout: false,
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::Fetch {
            all: false,
            prune: false,
            tags: false,
            prune_tags: false,
            recurse_submodules: false,
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::Pull {
            ff_only: true,
            rebase: false,
            autostash: false,
            recurse_submodules: false,
            has_uncommitted: false,
            ahead_count: 0,
            has_unpushed_merges: false,
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::Push {
            force_with_lease: false,
            include_tags: false,
            needs_remote_setup: false,
            set_upstream: false,
            remote_name: String::new(),
            remote_url: String::new(),
            target_ref: None,
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "feat".to_string(),
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::SubmoduleUpdate {
            remote: false,
            recursive: false,
            paths: vec![],
        }
        .requires_askpass()
    );
    assert!(
        ConsoleMode::SparseCheckout {
            disable: false,
            no_cone: false,
            paths: vec![],
        }
        .requires_askpass()
    );

    assert!(!ConsoleMode::Init.requires_askpass());
    assert!(
        !ConsoleMode::Cleanup {
            mode: CleanupMode::IgnoredOnly,
        }
        .requires_askpass()
    );
    assert!(
        !ConsoleMode::Switch {
            target: "main".to_string(),
        }
        .requires_askpass()
    );
    assert!(
        !ConsoleMode::Merge {
            target: "main".to_string(),
            ff_only: true,
            no_commit: false,
            squash: false,
        }
        .requires_askpass()
    );
}

/// 各 `ConsoleMode` について、インデックスロックを必要とするかどうかが正しく判定されることを検証する。
#[test]
fn test_console_mode_requires_index_lock() {
    assert!(
        !ConsoleMode::Push {
            force_with_lease: false,
            include_tags: false,
            needs_remote_setup: false,
            set_upstream: false,
            remote_name: String::new(),
            remote_url: String::new(),
            target_ref: None,
        }
        .requires_index_lock()
    );
    assert!(
        !ConsoleMode::Fetch {
            all: false,
            prune: false,
            tags: false,
            prune_tags: false,
            recurse_submodules: false,
        }
        .requires_index_lock()
    );
    assert!(!ConsoleMode::Init.requires_index_lock());
    assert!(
        !ConsoleMode::DeleteRemoteBranch {
            remote: "origin".to_string(),
            branch: "feat".to_string(),
        }
        .requires_index_lock()
    );
    assert!(
        !ConsoleMode::Clone {
            url: String::new(),
            use_dir_name: false,
            dir_name: String::new(),
            dir_name_edited: false,
            use_depth: false,
            depth: String::new(),
            use_branch: false,
            branch: String::new(),
            clone_submodules: false,
            sparse_checkout: false,
        }
        .requires_index_lock()
    );

    assert!(
        ConsoleMode::Pull {
            ff_only: true,
            rebase: false,
            autostash: false,
            recurse_submodules: false,
            has_uncommitted: false,
            ahead_count: 0,
            has_unpushed_merges: false,
        }
        .requires_index_lock()
    );
    assert!(
        ConsoleMode::Merge {
            target: "main".to_string(),
            ff_only: true,
            no_commit: false,
            squash: false,
        }
        .requires_index_lock()
    );
    assert!(
        ConsoleMode::Switch {
            target: "main".to_string(),
        }
        .requires_index_lock()
    );
    assert!(
        ConsoleMode::Cleanup {
            mode: CleanupMode::IgnoredOnly,
        }
        .requires_index_lock()
    );
    assert!(
        ConsoleMode::SubmoduleUpdate {
            remote: false,
            recursive: false,
            paths: vec![],
        }
        .requires_index_lock()
    );
    assert!(
        ConsoleMode::SparseCheckout {
            disable: false,
            no_cone: false,
            paths: vec![],
        }
        .requires_index_lock()
    );
}

/// `git fetch` コマンド生成時の各オプション組み合わせと、`--prune-tags` の `--prune` 依存制御を検証する。
#[test]
fn test_fetch_build_git_commands_and_prune_tags_dependency() {
    let tmp = crate::test_support::TestTempDir::new("crustgit_console_fetch");
    let mut view = ConsoleView::new(
        Action::Fetch,
        tmp.path().to_path_buf(),
        tmp.path().to_path_buf(),
        None,
        false,
    );
    view.lang = crate::i18n::Lang::En;
    view.mode = ConsoleMode::Fetch {
        all: false,
        prune: false,
        tags: false,
        prune_tags: false,
        recurse_submodules: false,
    };

    // 既定: すべて OFF
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["fetch".to_string(), "--progress".to_string()]]
    );

    // --prune が OFF のときは --prune-tags を有効化できない
    let _ = view.update(Message::FetchPruneTagsToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec!["fetch".to_string(), "--progress".to_string()]]
    );

    // --all / --prune / --prune-tags / --tags / --recurse-submodules をすべて ON
    let _ = view.update(Message::FetchAllToggled(true));
    let _ = view.update(Message::FetchPruneToggled(true));
    let _ = view.update(Message::FetchPruneTagsToggled(true));
    let _ = view.update(Message::FetchTagsToggled(true));
    let _ = view.update(Message::FetchRecurseSubmodulesToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "fetch".to_string(),
            "--progress".to_string(),
            "--all".to_string(),
            "--prune".to_string(),
            "--tags".to_string(),
            "--prune-tags".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );

    // --prune を OFF にすると --prune-tags も自動解除される
    let _ = view.update(Message::FetchPruneToggled(false));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "fetch".to_string(),
            "--progress".to_string(),
            "--all".to_string(),
            "--tags".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );

    // 防御的確認: 内部状態が prune: false, prune_tags: true でも --prune を必ず併用する
    view.mode = ConsoleMode::Fetch {
        all: false,
        prune: false,
        tags: false,
        prune_tags: true,
        recurse_submodules: false,
    };
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "fetch".to_string(),
            "--progress".to_string(),
            "--prune".to_string(),
            "--prune-tags".to_string(),
        ]]
    );

    // 実行完了後（Finished）はメッセージによる変更を無視する
    view.phase = ExecPhase::Finished {
        exit_code: 0,
        has_warning: false,
    };
    let _ = view.update(Message::FetchAllToggled(true));
    let _ = view.update(Message::FetchPruneToggled(true));
    let _ = view.update(Message::FetchTagsToggled(true));
    let _ = view.update(Message::FetchPruneTagsToggled(false));
    let _ = view.update(Message::FetchRecurseSubmodulesToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "fetch".to_string(),
            "--progress".to_string(),
            "--prune".to_string(),
            "--prune-tags".to_string(),
        ]]
    );
}

/// `git pull` コマンド生成時の `--ff-only` / `--rebase` 排他制御と完了後の操作無視を検証する。
#[test]
fn test_pull_build_git_commands() {
    let tmp = crate::test_support::TestTempDir::new("crustgit_console_pull");
    let mut view = ConsoleView::new(
        Action::Pull,
        tmp.path().to_path_buf(),
        tmp.path().to_path_buf(),
        None,
        false,
    );
    view.lang = crate::i18n::Lang::En;
    view.mode = ConsoleMode::Pull {
        rebase: false,
        ff_only: true,
        autostash: false,
        recurse_submodules: false,
        ahead_count: 0,
        has_uncommitted: false,
        has_unpushed_merges: false,
    };

    // 既定: --ff-only のみ ON
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--ff-only".to_string(),
        ]]
    );

    // --recurse-submodules を ON
    let _ = view.update(Message::PullRecurseSubmodulesToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--ff-only".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );

    // --rebase を ON にすると --ff-only は自動解除される
    let _ = view.update(Message::PullRebaseToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--rebase".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );

    // --autostash を ON / OFF できる（他オプションと独立）
    let _ = view.update(Message::PullAutostashToggled(true));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--rebase".to_string(),
            "--autostash".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );
    let _ = view.update(Message::PullAutostashToggled(false));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--rebase".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );

    // 実行完了後（Finished）はメッセージによる変更を無視する
    view.phase = ExecPhase::Finished {
        exit_code: 0,
        has_warning: false,
    };
    let _ = view.update(Message::PullFfOnlyToggled(true));
    let _ = view.update(Message::PullAutostashToggled(true));
    let _ = view.update(Message::PullRecurseSubmodulesToggled(false));
    assert_eq!(
        view.build_git_commands().unwrap(),
        vec![vec![
            "pull".to_string(),
            "--progress".to_string(),
            "--rebase".to_string(),
            "--recurse-submodules".to_string(),
        ]]
    );
}

/// `git pull` 出力からコンフリクト（通常マージおよび autostash、ANSI 色付き含む）を検出できることを検証する。
#[test]
fn test_detect_pull_conflict() {
    assert!(detect_pull_conflict(&[
        "CONFLICT (content): Merge conflict in src/main.rs".to_string(),
    ]));
    assert!(detect_pull_conflict(&[
        "\x1b[31mApplying autostash resulted in conflicts.\x1b[0m".to_string(),
    ]));
    assert!(!detect_pull_conflict(&["Already up to date.".to_string(),]));
}

/// `git pull --autostash` が exit_code 0 でもコンフリクト文言があれば `pull_conflict_detected` が立つことを検証する。
#[test]
fn test_pull_autostash_conflict_with_exit_code_zero_sets_flag() {
    let mut view = ConsoleView::new(
        Action::Pull,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    assert!(matches!(view.mode, ConsoleMode::Pull { .. }));
    view.handle_stream_event(GitStreamEvent::AppendLine(
        "Applying autostash resulted in conflicts.".to_string(),
    ));
    view.handle_stream_event(GitStreamEvent::Finished {
        exit_code: 0,
        has_warning: true,
    });
    assert!(view.pull_conflict_detected);

    let mut ok_view = ConsoleView::new(
        Action::Pull,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    ok_view.handle_stream_event(GitStreamEvent::AppendLine(
        "Already up to date.".to_string(),
    ));
    ok_view.handle_stream_event(GitStreamEvent::Finished {
        exit_code: 0,
        has_warning: false,
    });
    assert!(!ok_view.pull_conflict_detected);
}

/// 対象ブランチ / タグ指定時の `git push` コマンド生成と、非カレントブランチ拒否時の Pull 提案抑止を検証する。
#[test]
fn test_push_target_branch_and_tag_build_commands() {
    let mut branch_view = ConsoleView::new(
        Action::Push,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        Some("refs/heads/feature/new".to_string()),
        false,
    );
    if let ConsoleMode::Push {
        needs_remote_setup,
        remote_name,
        target_ref,
        set_upstream,
        ..
    } = &mut branch_view.mode
    {
        *needs_remote_setup = false;
        *remote_name = "origin".to_string();
        assert_eq!(
            target_ref.as_ref(),
            Some(&PushTarget::Branch("feature/new".to_string()))
        );
        assert!(*set_upstream);
    } else {
        panic!("expected ConsoleMode::Push");
    }

    // 既定: -u 付きで完全修飾 refs/heads/<branch> を Push
    assert_eq!(
        branch_view.build_git_commands().unwrap(),
        vec![vec![
            "push",
            "--progress",
            "-u",
            "--",
            "origin",
            "refs/heads/feature/new",
        ]]
    );

    // -u OFF + --force-with-lease + --tags
    let _ = branch_view.update(Message::PushSetUpstreamToggled(false));
    let _ = branch_view.update(Message::PushForceWithLeaseToggled(true));
    let _ = branch_view.update(Message::PushIncludeTagsToggled(true));
    assert_eq!(
        branch_view.build_git_commands().unwrap(),
        vec![vec![
            "push",
            "--progress",
            "--force-with-lease",
            "--tags",
            "--",
            "origin",
            "refs/heads/feature/new",
        ]]
    );

    // 非カレントブランチの Push 拒否時は、カレントに対する Pull 提案を抑止する
    branch_view.handle_stream_event(GitStreamEvent::AppendLine(
        " ! [rejected] feature/new -> feature/new (non-fast-forward)".to_string(),
    ));
    branch_view.handle_stream_event(GitStreamEvent::Finished {
        exit_code: 1,
        has_warning: false,
    });
    assert_eq!(
        branch_view.pull_reject_suggestion,
        PullRejectSuggestion::None
    );

    // プレフィックスなし --target は既存互換でタグとして解釈する
    let mut tag_view = ConsoleView::new(
        Action::Push,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        Some("v1.0.0".to_string()),
        false,
    );
    if let ConsoleMode::Push {
        remote_name,
        target_ref,
        set_upstream,
        ..
    } = &mut tag_view.mode
    {
        *remote_name = "origin".to_string();
        assert_eq!(
            target_ref.as_ref(),
            Some(&PushTarget::Tag("v1.0.0".to_string()))
        );
        assert!(!*set_upstream);
    } else {
        panic!("expected ConsoleMode::Push");
    }
    assert_eq!(
        tag_view.build_git_commands().unwrap(),
        vec![vec![
            "push",
            "--progress",
            "--",
            "origin",
            "refs/tags/v1.0.0"
        ]]
    );
}

/// ログ行数が `MAX_LOG_LINES` を超えた際に古い行が破棄され、パース結果がキャッシュされることを検証する。
#[test]
fn test_console_log_limit_and_span_cache() {
    let mut view = ConsoleView::new(
        Action::Init,
        PathBuf::from("/tmp"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    for i in 0..(MAX_LOG_LINES + 5) {
        view.push_log(format!("line {i}"));
    }
    assert_eq!(view.logs.len(), MAX_LOG_LINES);
    assert_eq!(view.logs.front().unwrap().raw, "line 5");
    assert_eq!(
        view.logs.back().unwrap().raw,
        format!("line {}", MAX_LOG_LINES + 4)
    );

    view.push_log("fatal: cached error".to_string());
    let last = view.logs.back().unwrap();
    assert!(last.fallback_color.is_some());
    assert_eq!(last.spans.len(), 1);
    assert_eq!(last.spans[0].text, "fatal: cached error");
}
