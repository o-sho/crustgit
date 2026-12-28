//! Sparse Checkout ビューのデータ取得・外部プロセス実行・ツリー構築ロジック。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::git::repo::GitRepo;

use super::{DispatchResult, SparseLoadResult, SparseTreeNode};

/// 指定された作業ディレクトリで実行する `git` コマンドを構築する。
fn git_command(working_dir: &Path, args: &[&str]) -> std::process::Command {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(args);
    cmd
}


/// コンソールプロセス（自身を `--exec` モードで起動）を実行し、Sparse Checkout の適用または無効化を行う。
pub(super) fn run_console_dispatch(
    working_dir: &Path,
    disable: bool,
    no_cone: bool,
    paths: Vec<String>,
) -> DispatchResult {
    let mut args: Vec<std::ffi::OsString> = vec![
        "sparse-checkout".into(),
        working_dir.as_os_str().to_os_string(),
        "--exec".into(),
    ];
    let mut tmp_path_to_cleanup: Option<PathBuf> = None;
    if disable {
        args.push("--disable".into());
    } else {
        if no_cone {
            args.push("--no-cone".into());
        }
        if !paths.is_empty() {
            let tmp_path = crate::temp_files::sparse_paths_temp_path(std::process::id());
            if let Err(e) = std::fs::write(&tmp_path, paths.join("\n")) {
                return DispatchResult {
                    error: Some(format!("Failed to write temporary paths file: {e}")),
                };
            }
            args.push("--paths-file".into());
            args.push(tmp_path.as_os_str().to_os_string());
            tmp_path_to_cleanup = Some(tmp_path);
        }
    }
    let result = match crate::process::spawn_self_and_wait(&args, None) {
        Ok(status) if status.success() => DispatchResult { error: None },
        Ok(status) => DispatchResult {
            error: Some(format!("Console process exited with status: {status}")),
        },
        Err(e) => DispatchResult { error: Some(e) },
    };
    if let Some(tmp_path) = tmp_path_to_cleanup {
        let _ = std::fs::remove_file(tmp_path);
    }
    result
}

/// リポジトリの現在の Sparse Checkout 設定と HEAD のファイルツリーを取得し、
/// UI 表示用のツリー構造を構築する。
pub(super) fn load_sparse_state(working_dir: &Path) -> SparseLoadResult {
    // 1. Sparse Checkout の有効状態と Cone モード設定を取得
    let enabled = git_command(working_dir, &["config", "--bool", "core.sparseCheckout"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "true")
        .unwrap_or(false);

    let is_cone = git_command(working_dir, &["config", "--bool", "core.sparseCheckoutCone"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() != "false")
        .unwrap_or(true);

    // 2. 有効な場合、現在設定されている sparse-checkout パターン一覧を取得
    let mut active_paths = HashSet::new();
    let mut has_custom_patterns = false;

    if enabled
        && let Ok(out) = git_command(working_dir, &["sparse-checkout", "list"]).output()
            && out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed.contains('*')
                        || trimmed.contains('?')
                        || trimmed.starts_with('!')
                        || trimmed.contains('[')
                    {
                        has_custom_patterns = true;
                    }
                    let normalized = trimmed.trim_start_matches('/').trim_end_matches('/');
                    if !normalized.is_empty() {
                        active_paths.insert(normalized.to_string());
                    }
                }
            }

    // 3. HEAD の全エントリ（ディレクトリ・ファイル）を NUL 区切りで取得
    let ls_out = match git_command(working_dir, &["ls-tree", "-r", "-t", "-z", "HEAD"]).output() {
        Ok(o) => o,
        Err(e) => {
            return SparseLoadResult {
                enabled,
                is_cone,
                has_custom_patterns,
                nodes: Vec::new(),
                error: Some(format!("Failed to run git ls-tree: {e}")),
            };
        }
    };

    if !ls_out.status.success() {
        let stderr = crate::git::output::sanitize_display_text(
            &crate::git::output::decode_git_output(&ls_out.stderr),
        )
        .trim()
        .to_string();
        return SparseLoadResult {
            enabled,
            is_cone,
            has_custom_patterns,
            nodes: Vec::new(),
            error: if stderr.is_empty() {
                None
            } else {
                Some(stderr)
            },
        };
    }

    // 4. ls-tree 出力をパースしてツリー構造を構築
    let mut entries: Vec<(String, bool)> = Vec::new();
    for record in ls_out.stdout.split(|&b| b == 0) {
        if record.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(record);
        if let Some((meta, path)) = s.split_once('\t') {
            let is_dir = meta.split_whitespace().nth(1) == Some("tree");
            entries.push((path.to_string(), is_dir));
        }
    }

    let nodes = build_tree(entries, &active_paths);
    SparseLoadResult {
        enabled,
        is_cone,
        has_custom_patterns,
        nodes,
        error: None,
    }
}

/// ツリー構築用の中間ノード（`BTreeMap` により名前順でソートされる）。
#[derive(Default)]
struct TempNode {
    is_dir: bool,
    children: BTreeMap<String, TempNode>,
}

/// `(パス, ディレクトリフラグ)` の一覧から階層構造の `SparseTreeNode` リストを構築する。
pub(super) fn build_tree(entries: Vec<(String, bool)>, active_paths: &HashSet<String>) -> Vec<SparseTreeNode> {
    let mut root = TempNode::default();
    for (path, is_dir) in entries {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        let mut cur = &mut root;
        for (idx, part) in parts.iter().enumerate() {
            let is_last = idx + 1 == parts.len();
            let entry = cur.children.entry((*part).to_string()).or_default();
            if !is_last || is_dir {
                entry.is_dir = true;
            }
            cur = entry;
        }
    }
    convert_temp_children(root.children, "", active_paths, false)
}

/// 中間ノードのマップを再帰的に `SparseTreeNode` へ変換する。
/// ディレクトリを先に、ファイルを後に並べて返す。
fn convert_temp_children(
    map: BTreeMap<String, TempNode>,
    prefix: &str,
    active_paths: &HashSet<String>,
    parent_checked: bool,
) -> Vec<SparseTreeNode> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for (name, temp) in map {
        let full_path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let checked = parent_checked || active_paths.contains(&full_path);
        let children = convert_temp_children(temp.children, &full_path, active_paths, checked);
        let full_path_lower = full_path.to_lowercase();
        let node = SparseTreeNode {
            name,
            full_path,
            full_path_lower,
            is_dir: temp.is_dir,
            checked,
            expanded: false,
            children,
        };
        if node.is_dir {
            dirs.push(node);
        } else {
            files.push(node);
        }
    }
    dirs.extend(files);
    dirs
}
