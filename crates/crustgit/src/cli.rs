//! CLI コマンドライン引数解析と起動モード判定モジュール。
//!
//! `clap` クレートを用いて CLI 引数をパースし、
//! 通常のアクション実行、内部エディタモード、ASKPASS 認証モード等の起動モード（LaunchMode）へ判定ルーティングします。

use std::path::PathBuf;

use clap::{Parser, ValueEnum};

/// CrustGit で実行可能な操作アクション。
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Action {
    Clone,
    Init,
    #[value(name = "branch-tag")]
    BranchTag,
    Fetch,
    Pull,
    Push,
    Cleanup,
    Changes,
    Submodules,
    #[value(name = "sparse-checkout")]
    SparseCheckout,
    Logs,
    Settings,
    About,
    Blame,
    #[value(name = "submodule-update")]
    SubmoduleUpdate,
    Switch,
    Merge,
    Rename,
    #[value(name = "delete-remote-branch")]
    DeleteRemoteBranch,
    #[value(name = "stash-manager")]
    StashManager,
    #[value(name = "git-config")]
    GitConfig,
}

/// CrustGit CLI コマンドライン引数構造体。
#[derive(Debug, Parser)]
#[command(name = "crustgit", version, about = "CrustGit GUI Wrapper")]
pub struct CliArgs {
    /// Internal headless rebase todo reword mode
    #[arg(long = "internal-reword-todo", value_name = "TODO_FILE")]
    pub internal_reword_todo: Option<PathBuf>,

    /// Internal headless commit message apply mode
    #[arg(long = "internal-apply-msg", value_name = "TARGET_MSG_FILE")]
    pub internal_apply_msg: Option<PathBuf>,

    /// Action to execute (e.g. clone, init, settings, about, changes, logs)
    #[arg(value_enum)]
    pub action: Option<Action>,

    /// Working directory path
    pub working_dir: Option<PathBuf>,

    /// Anchor path (selected file or folder)
    pub anchor_path: Option<PathBuf>,

    /// Target ref (branch/tag) for dispatch actions
    #[arg(long)]
    pub target: Option<String>,

    /// Skip configuration phase and execute immediately
    #[arg(long)]
    pub exec: bool,

    /// Update submodules to remote tracking branch (--remote)
    #[arg(long)]
    pub remote: bool,

    /// Disable --recursive for submodule update
    #[arg(long = "no-recursive")]
    pub no_recursive: bool,

    /// Disable sparse-checkout (--disable)
    #[arg(long)]
    pub disable: bool,

    /// Use non-cone mode for sparse-checkout (--no-cone)
    #[arg(long = "no-cone")]
    pub no_cone: bool,

    /// Target paths (e.g. for submodule-update)
    #[arg(long = "path")]
    pub paths: Vec<String>,

    /// File containing target paths (one per line)
    #[arg(long = "paths-file")]
    pub paths_file: Option<PathBuf>,
}

/// 解析結果として得られるアプリの起動モード。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchMode {
    Askpass {
        prompt: String,
    },
    InternalRewordTodo {
        todo_file: PathBuf,
    },
    InternalApplyMsg {
        target_msg_file: PathBuf,
    },
    /// 内部簡易 Diff ビューア起動モード（別プロセス独立ウィンドウ）。
    InternalDiff {
        working_dir: PathBuf,
        path: String,
        old_path: Option<String>,
        left_rev: String,
        right_rev: String,
        left_label: String,
        right_label: String,
        remerge_diff: bool,
    },
    /// 内部 Submodule Diff 専用ビューア起動モード（別プロセス独立ウィンドウ）。
    InternalSubmoduleDiff {
        working_dir: PathBuf,
        path: String,
        left_rev: String,
        right_rev: String,
        left_label: String,
        right_label: String,
    },
    /// 内部簡易 Merge ビューア起動モード（別プロセス独立ウィンドウ）。
    InternalMerge {
        working_dir: PathBuf,
        path: String,
    },
    Action {
        action: Action,
        working_dir: PathBuf,
        anchor_path: PathBuf,
        target: Option<String>,
        exec: bool,
        remote: bool,
        no_recursive: bool,
        disable: bool,
        no_cone: bool,
        paths: Vec<String>,
    },
}

/// `--internal-diff` 専用 CLI 引数構造体（`Action` 位置引数との衝突を回避するため分離）。
#[derive(Debug, Parser)]
#[command(name = "crustgit")]
struct InternalDiffCliArgs {
    /// 内部 Diff モード識別フラグ
    #[arg(long = "internal-diff")]
    _internal_diff: bool,
    /// リポジトリ作業ディレクトリ
    working_dir: PathBuf,
    /// 表示対象のリポジトリ相対パス
    path: String,
    /// 比較元リビジョン
    #[arg(long = "left-rev")]
    left_rev: Option<String>,
    /// 比較先リビジョン
    #[arg(long = "right-rev")]
    right_rev: Option<String>,
    /// リネーム・コピー時の変更前パス
    #[arg(long = "old-path")]
    old_path: Option<String>,
    /// ヘッダー表示用の左側ラベル
    #[arg(long = "left-label")]
    left_label: Option<String>,
    /// ヘッダー表示用の右側ラベル
    #[arg(long = "right-label")]
    right_label: Option<String>,
    /// マージコミットの `--remerge-diff` モードを有効にするフラグ
    #[arg(long = "remerge-diff")]
    remerge_diff: bool,
}

/// `--internal-submodule-diff` 専用 CLI 引数構造体（`Action` 位置引数との衝突を回避するため分離）。
#[derive(Debug, Parser)]
#[command(name = "crustgit")]
struct InternalSubmoduleDiffCliArgs {
    /// 内部 Submodule Diff モード識別フラグ
    #[arg(long = "internal-submodule-diff")]
    _internal_submodule_diff: bool,
    /// リポジトリ作業ディレクトリ
    working_dir: PathBuf,
    /// 表示対象のリポジトリ相対パス
    path: String,
    /// 比較元リビジョン
    #[arg(long = "left-rev")]
    left_rev: Option<String>,
    /// 比較先リビジョン
    #[arg(long = "right-rev")]
    right_rev: Option<String>,
    /// ヘッダー表示用の左側ラベル
    #[arg(long = "left-label")]
    left_label: Option<String>,
    /// ヘッダー表示用の右側ラベル
    #[arg(long = "right-label")]
    right_label: Option<String>,
}

/// `--internal-merge` 専用 CLI 引数構造体（`Action` 位置引数との衝突を回避するため分離）。
#[derive(Debug, Parser)]
#[command(name = "crustgit")]
struct InternalMergeCliArgs {
    /// 内部 Merge モード識別フラグ
    #[arg(long = "internal-merge")]
    _internal_merge: bool,
    /// リポジトリ作業ディレクトリ
    working_dir: PathBuf,
    /// 競合対象のリポジトリ相対パス
    path: String,
}

/// 環境変数およびコマンドライン引数からアプリケーションの起動モードを判定・パースします。
pub fn parse_launch_mode() -> Result<LaunchMode, String> {
    let is_askpass =
        std::env::var_os("CRUSTGIT_ASKPASS").as_deref() == Some(std::ffi::OsStr::new("1"));
    parse_launch_mode_from(std::env::args_os(), is_askpass)
}

/// 指定された引数イテレータと `CRUSTGIT_ASKPASS` フラグから起動モードを判定・パースします。
fn parse_launch_mode_from<I, T>(args: I, is_askpass: bool) -> Result<LaunchMode, String>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString>,
{
    let args_vec: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();

    // 1. 明示的な内部ビューアフラグを最優先で判定
    if args_vec.iter().any(|a| a == "--internal-submodule-diff") {
        return parse_internal_submodule_diff_args(args_vec.iter());
    }
    if args_vec.iter().any(|a| a == "--internal-diff") {
        return parse_internal_diff_args(args_vec.iter());
    }
    if args_vec.iter().any(|a| a == "--internal-merge") {
        let parsed =
            InternalMergeCliArgs::try_parse_from(args_vec.iter()).map_err(|e| e.to_string())?;
        return Ok(LaunchMode::InternalMerge {
            working_dir: parsed.working_dir,
            path: parsed.path,
        });
    }

    // 2. 通常 CLI 引数をパースし、内部モードまたは明示サブコマンドを優先判定
    let cli_res = CliArgs::try_parse_from(args_vec.iter());
    if let Ok(cli) = &cli_res {
        if let Some(todo_file) = &cli.internal_reword_todo {
            return Ok(LaunchMode::InternalRewordTodo {
                todo_file: todo_file.clone(),
            });
        }
        if let Some(target_msg_file) = &cli.internal_apply_msg {
            return Ok(LaunchMode::InternalApplyMsg {
                target_msg_file: target_msg_file.clone(),
            });
        }
        if let Some(action) = cli.action {
            let working_dir = cli
                .working_dir
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let anchor_path = cli
                .anchor_path
                .clone()
                .unwrap_or_else(|| working_dir.clone());
            let mut paths = cli.paths.clone();
            if let Some(pf) = &cli.paths_file
                && let Ok(content) = std::fs::read_to_string(pf)
            {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        paths.push(trimmed.to_string());
                    }
                }
            }
            return Ok(LaunchMode::Action {
                action,
                working_dir,
                anchor_path,
                target: cli.target.clone(),
                exec: cli.exec,
                remote: cli.remote,
                no_recursive: cli.no_recursive,
                disable: cli.disable,
                no_cone: cli.no_cone,
                paths,
            });
        }
    }

    // 3. 上記のいずれにも一致せず、CRUSTGIT_ASKPASS=1 かつプロンプト1件のみの場合は Askpass モード
    if is_askpass && args_vec.len() == 2 {
        let prompt = args_vec[1].to_string_lossy().into_owned();
        return Ok(LaunchMode::Askpass { prompt });
    }

    // 4. それ以外は通常のパース結果（引数なし時は About）またはパースエラーを返す
    let cli = cli_res.map_err(|e| e.to_string())?;
    let action = cli.action.unwrap_or(Action::About);
    let working_dir = cli
        .working_dir
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let anchor_path = cli.anchor_path.unwrap_or_else(|| working_dir.clone());

    Ok(LaunchMode::Action {
        action,
        working_dir,
        anchor_path,
        target: cli.target,
        exec: cli.exec,
        remote: cli.remote,
        no_recursive: cli.no_recursive,
        disable: cli.disable,
        no_cone: cli.no_cone,
        paths: cli.paths,
    })
}

/// `--internal-diff` 用のコマンドライン引数をパースし、`LaunchMode::InternalDiff` を構築します。
fn parse_internal_diff_args<I, T>(args: I) -> Result<LaunchMode, String>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let parsed = InternalDiffCliArgs::try_parse_from(args).map_err(|e| e.to_string())?;
    let left_rev = parsed.left_rev.unwrap_or_default();
    let right_rev = parsed.right_rev.unwrap_or_default();
    let left_label = parsed.left_label.unwrap_or_else(|| left_rev.clone());
    let right_label = parsed.right_label.unwrap_or_else(|| right_rev.clone());
    Ok(LaunchMode::InternalDiff {
        working_dir: parsed.working_dir,
        path: parsed.path,
        old_path: parsed.old_path,
        left_rev,
        right_rev,
        left_label,
        right_label,
        remerge_diff: parsed.remerge_diff,
    })
}

/// `--internal-submodule-diff` 用のコマンドライン引数をパースし、`LaunchMode::InternalSubmoduleDiff` を構築します。
fn parse_internal_submodule_diff_args<I, T>(args: I) -> Result<LaunchMode, String>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    let parsed = InternalSubmoduleDiffCliArgs::try_parse_from(args).map_err(|e| e.to_string())?;
    let left_rev = parsed.left_rev.unwrap_or_default();
    let right_rev = parsed.right_rev.unwrap_or_default();
    let left_label = parsed.left_label.unwrap_or_else(|| left_rev.clone());
    let right_label = parsed.right_label.unwrap_or_else(|| right_rev.clone());
    Ok(LaunchMode::InternalSubmoduleDiff {
        working_dir: parsed.working_dir,
        path: parsed.path,
        left_rev,
        right_rev,
        left_label,
        right_label,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_clone_action() {
        let args = CliArgs::try_parse_from(["crustgit", "clone", r"C:\Projects", r"C:\Projects"])
            .expect("should parse");
        assert_eq!(args.action, Some(Action::Clone));
        assert_eq!(args.working_dir, Some(PathBuf::from(r"C:\Projects")));
        assert_eq!(args.anchor_path, Some(PathBuf::from(r"C:\Projects")));
        assert!(!args.exec);
    }

    #[test]
    fn test_parse_dispatch_exec() {
        let args = CliArgs::try_parse_from([
            "crustgit",
            "switch",
            r"C:\Repo",
            "--target",
            "feature/login",
            "--exec",
        ])
        .expect("should parse");
        assert_eq!(args.action, Some(Action::Switch));
        assert_eq!(args.target.as_deref(), Some("feature/login"));
        assert!(args.exec);
    }

    #[test]
    fn test_parse_blame_with_and_without_target() {
        let without_target =
            CliArgs::try_parse_from(["crustgit", "blame", r"C:\Repo", r"C:\Repo\src\main.rs"])
                .expect("should parse blame without --target");
        assert_eq!(without_target.action, Some(Action::Blame));
        assert_eq!(without_target.working_dir, Some(PathBuf::from(r"C:\Repo")));
        assert_eq!(
            without_target.anchor_path,
            Some(PathBuf::from(r"C:\Repo\src\main.rs"))
        );
        assert_eq!(without_target.target, None);

        let with_target = CliArgs::try_parse_from([
            "crustgit",
            "blame",
            r"C:\Repo",
            "src/main.rs",
            "--target",
            "abc123def",
        ])
        .expect("should parse blame with --target");
        assert_eq!(with_target.action, Some(Action::Blame));
        assert_eq!(with_target.working_dir, Some(PathBuf::from(r"C:\Repo")));
        assert_eq!(with_target.anchor_path, Some(PathBuf::from("src/main.rs")));
        assert_eq!(with_target.target.as_deref(), Some("abc123def"));
    }

    #[test]
    fn test_internal_flags_override_askpass_env() {
        // CRUSTGIT_ASKPASS=1 環境下でも --internal-reword-todo が優先されること
        let reword = parse_launch_mode_from(
            ["crustgit.exe", "--internal-reword-todo", "git-rebase-todo"],
            true,
        )
        .expect("should parse --internal-reword-todo");
        assert!(matches!(reword, LaunchMode::InternalRewordTodo { .. }));

        // CRUSTGIT_ASKPASS=1 環境下でも --internal-apply-msg が優先されること
        let apply_msg = parse_launch_mode_from(
            ["crustgit.exe", "--internal-apply-msg", "COMMIT_EDITMSG"],
            true,
        )
        .expect("should parse --internal-apply-msg");
        assert!(matches!(apply_msg, LaunchMode::InternalApplyMsg { .. }));

        // CRUSTGIT_ASKPASS=1 環境下でも --internal-diff が優先されること
        let diff = parse_launch_mode_from(
            ["crustgit.exe", "--internal-diff", r"C:\Repo", "src/main.rs"],
            true,
        )
        .expect("should parse --internal-diff");
        assert!(matches!(diff, LaunchMode::InternalDiff { .. }));

        // CRUSTGIT_ASKPASS=1 環境下でも --internal-submodule-diff が優先されること
        let submod_diff = parse_launch_mode_from(
            [
                "crustgit.exe",
                "--internal-submodule-diff",
                r"C:\Repo",
                "libs/core",
                "--left-rev",
                "HEAD",
                "--right-rev",
                "__WORKING_TREE__",
            ],
            true,
        )
        .expect("should parse --internal-submodule-diff");
        assert!(matches!(
            submod_diff,
            LaunchMode::InternalSubmoduleDiff { .. }
        ));

        // 明示フラグ・サブコマンドがなくプロンプト1件のみのとき Askpass になること
        let askpass = parse_launch_mode_from(
            ["crustgit.exe", "Password for 'https://example.com':"],
            true,
        )
        .expect("should parse askpass");
        assert!(matches!(askpass, LaunchMode::Askpass { .. }));
    }

    #[test]
    fn test_paths_file_is_read_and_not_deleted() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "crustgit_cli_paths_file_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).expect("should create temp dir");
        let paths_file = tmp_dir.join("paths.txt");
        std::fs::write(&paths_file, "src/main.rs\n\n  crates/core  \n")
            .expect("should write paths file");

        let mode = parse_launch_mode_from(
            [
                std::ffi::OsStr::new("crustgit"),
                std::ffi::OsStr::new("sparse-checkout"),
                std::ffi::OsStr::new("/tmp/repo"),
                std::ffi::OsStr::new("--paths-file"),
                paths_file.as_os_str(),
            ],
            false,
        )
        .expect("should parse sparse-checkout with --paths-file");

        match mode {
            LaunchMode::Action { action, paths, .. } => {
                assert_eq!(action, Action::SparseCheckout);
                assert_eq!(
                    paths,
                    vec!["src/main.rs".to_string(), "crates/core".to_string()]
                );
            }
            other => panic!("unexpected launch mode: {other:?}"),
        }

        assert!(
            paths_file.exists(),
            "--paths-file should not be deleted by parse_launch_mode_from"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
