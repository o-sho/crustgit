//! Logs 画面の変更ファイル一覧取得・`git diff-tree` / `--remerge-diff` パース・正規化。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;

use crate::git::constants::empty_tree_hash_for;
use crate::git::output::format_git_command_error;
use crate::git::repo::GitRepo;

use super::data::LogFileChange;

/// 単一または複数コミット選択時の変更ファイル一覧（ステータス・行数増減・バイナリ・サブモジュール判定）を取得します。
///
/// `selected_oldest_to_newest` は古い順に並べたフルハッシュのスライスを渡してください。
/// 複数選択時かつ `include_oldest_parent == false` の場合は純粋な 2 点間（`oldest → newest`）を比較し、
/// 単一選択時または `include_oldest_parent == true` の場合は `oldest^1 → newest`（親がない場合は `EMPTY_TREE_HASH`）を比較します。
pub fn fetch_commit_file_changes(
    working_dir: &Path,
    selected_oldest_to_newest: &[String],
    include_oldest_parent: bool,
) -> Result<Vec<LogFileChange>, String> {
    if selected_oldest_to_newest.is_empty() {
        return Ok(Vec::new());
    }

    let mut name_status_cmd = GitRepo::new(working_dir).command(false);
    let mut numstat_cmd = GitRepo::new(working_dir).command(false);
    let mut raw_cmd = GitRepo::new(working_dir).command(false);

    let oldest = &selected_oldest_to_newest[0];
    let newest = &selected_oldest_to_newest[selected_oldest_to_newest.len() - 1];

    let base = if selected_oldest_to_newest.len() == 1 || include_oldest_parent {
        // oldest に第1親があるか確認し、初回コミット（親なし）の場合は EMPTY_TREE_HASH へフォールバックする
        let has_parent = GitRepo::new(working_dir)
            .command(false)
            .args(["rev-parse", "--verify", &format!("{oldest}^1")])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if has_parent {
            format!("{oldest}^1")
        } else {
            empty_tree_hash_for(oldest).to_string()
        }
    } else {
        oldest.clone()
    };

    name_status_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--name-status",
        "-z",
        &base,
        newest,
    ]);
    numstat_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--numstat",
        "-z",
        &base,
        newest,
    ]);
    raw_cmd.args([
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--raw",
        "-z",
        &base,
        newest,
    ]);

    let (ns_res, num_res, raw_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| name_status_cmd.output());
        let h_num = s.spawn(|| numstat_cmd.output());
        let h_raw = s.spawn(|| raw_cmd.output());
        (h_ns.join(), h_num.join(), h_raw.join())
    });

    let ns_out = ns_res
        .map_err(|_| "Worker thread panicked for git diff-tree --name-status".to_string())?
        .map_err(|e| format!("Failed to run git diff-tree --name-status: {e}"))?;
    if !ns_out.status.success() {
        return Err(format_git_command_error(
            &ns_out,
            "git diff-tree --name-status",
        ));
    }

    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git diff-tree --numstat".to_string())?
        .map_err(|e| format!("Failed to run git diff-tree --numstat: {e}"))?;
    if !num_out.status.success() {
        return Err(format_git_command_error(
            &num_out,
            "git diff-tree --numstat",
        ));
    }

    let submodule_paths = raw_res
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| parse_submodule_paths_from_raw_z(&o.stdout))
        .unwrap_or_default();

    let mut files = parse_diff_tree_outputs(&ns_out.stdout, &num_out.stdout, &submodule_paths);
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// 複数コミットの変更ファイル一覧を `git diff-tree --stdin`（`--name-status` / `--numstat` の 2 プロセス）で一括取得します。
pub fn fetch_commit_file_changes_batch(
    working_dir: &Path,
    full_hashes: &[String],
) -> Result<HashMap<String, Vec<LogFileChange>>, String> {
    use std::io::Write;

    if full_hashes.is_empty() {
        return Ok(HashMap::new());
    }

    let stdin_payload = format!("{}\n", full_hashes.join("\n"));

    let run_batch = |mode_flag: &str, label: &str| -> Result<Vec<u8>, String> {
        let mut child = GitRepo::new(working_dir)
            .command(false)
            .args([
                "diff-tree",
                "--stdin",
                "-r",
                "--root",
                "-m",
                "--first-parent",
                "-z",
                "--format=tformat:%x1e%H%x1e",
                mode_flag,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to spawn {label}: {e}"))?;

        let stdin = child.stdin.take();
        let payload = stdin_payload.as_bytes();
        let (write_res, output_res) = std::thread::scope(|s| {
            let writer = s.spawn(move || {
                if let Some(mut stdin) = stdin {
                    stdin.write_all(payload)
                } else {
                    Ok(())
                }
            });
            let output_res = child.wait_with_output();
            (writer.join(), output_res)
        });

        let output = output_res.map_err(|e| format!("Failed to wait for {label}: {e}"))?;
        if !output.status.success() {
            return Err(format_git_command_error(&output, label));
        }
        write_res
            .map_err(|_| format!("Stdin writer thread panicked for {label}"))?
            .map_err(|e| format!("Failed to write stdin for {label}: {e}"))?;
        Ok(output.stdout)
    };

    let (ns_res, num_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| run_batch("--name-status", "git diff-tree --stdin --name-status"));
        let h_num = s.spawn(|| run_batch("--numstat", "git diff-tree --stdin --numstat"));
        (h_ns.join(), h_num.join())
    });

    let ns_out = ns_res.map_err(|_| {
        "Worker thread panicked for git diff-tree --stdin --name-status".to_string()
    })??;
    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git diff-tree --stdin --numstat".to_string())??;

    fn trim_payload(mut bytes: &[u8]) -> &[u8] {
        while let Some(&first) = bytes.first() {
            if first == 0 || first == b'\n' {
                bytes = &bytes[1..];
            } else {
                break;
            }
        }
        while let Some(&last) = bytes.last() {
            if last == 0 || last == b'\n' {
                bytes = &bytes[..bytes.len() - 1];
            } else {
                break;
            }
        }
        bytes
    }

    fn split_sections(raw: &[u8]) -> HashMap<String, &[u8]> {
        let mut map = HashMap::new();
        let mut iter = raw.split(|&b| b == 0x1e);
        // 先頭の \x1e より前（通常は空）をスキップ
        let _ = iter.next();
        while let (Some(hash_bytes), Some(payload)) = (iter.next(), iter.next()) {
            let hash = String::from_utf8_lossy(hash_bytes).trim().to_string();
            if !hash.is_empty() {
                map.insert(hash, trim_payload(payload));
            }
        }
        map
    }

    let ns_map = split_sections(&ns_out);
    let num_map = split_sections(&num_out);
    let empty_subs = HashSet::new();

    let mut result = HashMap::with_capacity(full_hashes.len());
    for hash in full_hashes {
        let ns_slice = ns_map.get(hash).copied().unwrap_or(&[]);
        let num_slice = num_map.get(hash).copied().unwrap_or(&[]);
        let mut files = if ns_slice.is_empty() && num_slice.is_empty() {
            Vec::new()
        } else {
            parse_diff_tree_outputs(ns_slice, num_slice, &empty_subs)
        };
        sort_file_changes_by_path(&mut files);
        result.insert(hash.clone(), files);
    }

    Ok(result)
}

/// マージコミット作成時の手動修正・コンフリクト解消ファイルのみを `git show --remerge-diff` で取得します。
pub fn fetch_merge_resolution_file_changes(
    working_dir: &Path,
    merge_full_hash: &str,
) -> Result<Vec<LogFileChange>, String> {
    let (ns_res, num_res, raw_res) = std::thread::scope(|s| {
        let h_ns = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--name-status",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        let h_num = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--numstat",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        let h_raw = s.spawn(|| {
            GitRepo::new(working_dir)
                .command(false)
                .args([
                    "show",
                    "--remerge-diff",
                    "--format=",
                    "--raw",
                    "-z",
                    merge_full_hash,
                ])
                .stdin(Stdio::null())
                .output()
        });
        (h_ns.join(), h_num.join(), h_raw.join())
    });

    let ns_out = ns_res
        .map_err(|_| {
            "Worker thread panicked for git show --remerge-diff --name-status".to_string()
        })?
        .map_err(|e| format!("Failed to run git show --remerge-diff --name-status: {e}"))?;
    if !ns_out.status.success() {
        return Err(format_git_command_error(
            &ns_out,
            "git show --remerge-diff --name-status",
        ));
    }

    let num_out = num_res
        .map_err(|_| "Worker thread panicked for git show --remerge-diff --numstat".to_string())?
        .map_err(|e| format!("Failed to run git show --remerge-diff --numstat: {e}"))?;
    if !num_out.status.success() {
        return Err(format_git_command_error(
            &num_out,
            "git show --remerge-diff --numstat",
        ));
    }

    let submodule_paths = raw_res
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| parse_submodule_paths_from_raw_z(&o.stdout))
        .unwrap_or_default();

    let mut files = parse_diff_tree_outputs(&ns_out.stdout, &num_out.stdout, &submodule_paths);
    files = normalize_remerge_file_changes(files);
    sort_file_changes_by_path(&mut files);
    Ok(files)
}

/// `--remerge-diff` 出力における衝突サフィックス（例: `path~90aeae2 (msg)` / `path~HEAD`）を除去し、
/// 同一パスへ解決されたエントリを 1 行に統合します。
pub(super) fn normalize_remerge_file_changes(changes: Vec<LogFileChange>) -> Vec<LogFileChange> {
    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, LogFileChange> = HashMap::new();

    for mut item in changes {
        let norm_path = strip_remerge_conflict_suffix(&item.path).to_string();
        let norm_old = item
            .old_path
            .as_deref()
            .map(|p| strip_remerge_conflict_suffix(p).to_string());

        item.path = norm_path.clone();
        if let Some(ref old) = norm_old {
            if old == &item.path {
                // 仮想衝突パスからの R/C は実質同一パスの変更（または解決）として扱う
                item.old_path = None;
                if item.status == "R" || item.status == "C" {
                    item.status = "M".to_string();
                }
            } else {
                item.old_path = Some(old.clone());
            }
        }

        if let Some(existing) = merged.get_mut(&norm_path) {
            existing.status = merge_remerge_statuses(&existing.status, &item.status);
            if existing.old_path.is_none() {
                existing.old_path = item.old_path;
            }
            existing.added = match (existing.added, item.added) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            existing.deleted = match (existing.deleted, item.deleted) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            existing.is_binary |= item.is_binary;
            existing.is_submodule |= item.is_submodule;
        } else {
            order.push(norm_path.clone());
            merged.insert(norm_path, item);
        }
    }

    order
        .into_iter()
        .filter_map(|k| merged.remove(&k))
        .collect()
}

/// `--remerge-diff` の仮想ツリーで付与される衝突サフィックスを除去します。
///
/// 対象パターン:
/// - `<path>~<hex7+> (<subject>)` （`git show --remerge-diff` の標準形式）
/// - `<path>~<hex7+>`
/// - `<path>~HEAD` / `<path>~MERGE_HEAD`
///
/// 通常のファイル名に含まれる `~`（例: `foo~1.txt`, `file.txt~`）は誤爆しないようそのまま返します。
fn strip_remerge_conflict_suffix(path: &str) -> &str {
    let file_part_start = path.rfind('/').map(|idx| idx + 1).unwrap_or(0);
    let file_part = &path[file_part_start..];
    let Some(tilde_rel) = file_part.rfind('~') else {
        return path;
    };
    let suffix = &file_part[tilde_rel + 1..];
    if is_remerge_conflict_suffix(suffix) {
        &path[..file_part_start + tilde_rel]
    } else {
        path
    }
}

fn is_remerge_conflict_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    if suffix == "HEAD" || suffix == "MERGE_HEAD" {
        return true;
    }
    // `<hex7+> (<subject>)`
    if let Some((oid_part, rest)) = suffix.split_once(" (")
        && rest.ends_with(')')
        && is_short_or_full_hex_oid(oid_part)
    {
        return true;
    }
    // `<hex7+>`
    is_short_or_full_hex_oid(suffix)
}

fn is_short_or_full_hex_oid(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn merge_remerge_statuses(a: &str, b: &str) -> String {
    if a == b {
        return a.to_string();
    }
    // D と A/M/R/C/T が混在する場合は最終的にファイルが存在するため M へ統合
    match (a, b) {
        ("D", "A") | ("A", "D") | ("D", "M") | ("M", "D") => "M".to_string(),
        ("D", other) | (other, "D") => other.to_string(),
        ("M", _) | (_, "M") => "M".to_string(),
        _ => a.to_string(),
    }
}

/// 変更ファイル一覧をパス名の昇順（大文字・小文字を区別しない比較を優先）でソートします。
fn sort_file_changes_by_path(items: &mut [LogFileChange]) {
    items.sort_by(|a, b| {
        a.path
            .to_ascii_lowercase()
            .cmp(&b.path.to_ascii_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
}

/// `git diff-tree --raw -z` 出力からモード `160000`（gitlink / サブモジュール）のパス集合を抽出します。
pub fn parse_submodule_paths_from_raw_z(raw: &[u8]) -> HashSet<String> {
    let mut set = HashSet::new();
    let tokens: Vec<&[u8]> = raw.split(|&b| b == 0).filter(|t| !t.is_empty()).collect();
    let mut i = 0;
    while i < tokens.len() {
        let meta = String::from_utf8_lossy(tokens[i]);
        // 例: ":160000 160000 <old> <new> M"
        // オブジェクトハッシュ内の偶然の "160000" 一致を避けるため、先頭2つのモードフィールドのみを確認する
        let mut meta_parts = meta.split_whitespace();
        let old_mode = meta_parts.next().unwrap_or("").trim_start_matches(':');
        let new_mode = meta_parts.next().unwrap_or("");
        let status_char = meta
            .split_whitespace()
            .last()
            .and_then(|s| s.chars().next())
            .unwrap_or(' ');
        let is_gitlink = new_mode == "160000" || (status_char == 'D' && old_mode == "160000");
        if status_char == 'R' || status_char == 'C' {
            // リネーム・コピー時は old_path, new_path の 2 トークンを消費する
            if i + 2 < tokens.len() {
                if is_gitlink {
                    set.insert(String::from_utf8_lossy(tokens[i + 2]).to_string());
                }
                i += 3;
                continue;
            }
        } else if i + 1 < tokens.len() {
            if is_gitlink {
                set.insert(String::from_utf8_lossy(tokens[i + 1]).to_string());
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    set
}

/// `--name-status -z` と `--numstat -z` の出力を結合して `LogFileChange` のリストを構築します。
pub fn parse_diff_tree_outputs(
    name_status_raw: &[u8],
    numstat_raw: &[u8],
    submodule_paths: &HashSet<String>,
) -> Vec<LogFileChange> {
    let stats_map = parse_numstat_z(numstat_raw);
    let tokens: Vec<&[u8]> = name_status_raw
        .split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .collect();

    let mut changes = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let status_tok = String::from_utf8_lossy(tokens[i]).to_string();
        let status_head = status_tok.chars().next().unwrap_or('M');

        if status_head == 'R' || status_head == 'C' {
            // `-z` 指定時、R/C エントリは `old_path` と `new_path` の 2 トークンが続くため両方消費する
            if i + 2 < tokens.len() {
                let old_path = String::from_utf8_lossy(tokens[i + 1]).to_string();
                let new_path = String::from_utf8_lossy(tokens[i + 2]).to_string();
                let (added, deleted, is_binary) = stats_map
                    .get(&new_path)
                    .copied()
                    .unwrap_or((None, None, false));
                let is_submodule = submodule_paths.contains(&new_path);
                changes.push(LogFileChange {
                    status: status_head.to_string(),
                    path: new_path,
                    old_path: Some(old_path),
                    added,
                    deleted,
                    is_binary,
                    is_submodule,
                });
                i += 3;
                continue;
            }
        } else if i + 1 < tokens.len() {
            let path = String::from_utf8_lossy(tokens[i + 1]).to_string();
            let (added, deleted, is_binary) =
                stats_map.get(&path).copied().unwrap_or((None, None, false));
            let is_submodule = submodule_paths.contains(&path);
            changes.push(LogFileChange {
                status: status_head.to_string(),
                path,
                old_path: None,
                added,
                deleted,
                is_binary,
                is_submodule,
            });
            i += 2;
            continue;
        }
        i += 1;
    }

    changes
}

/// `--numstat -z` 出力をパースし、`path -> (added, deleted, is_binary)` のマップを返します。
fn parse_numstat_z(numstat_raw: &[u8]) -> HashMap<String, (Option<usize>, Option<usize>, bool)> {
    let mut map = HashMap::new();
    let tokens: Vec<&[u8]> = numstat_raw
        .split(|&b| b == 0)
        .filter(|t| !t.is_empty())
        .collect();

    let mut i = 0;
    while i < tokens.len() {
        let line = String::from_utf8_lossy(tokens[i]);
        let mut parts = line.split('\t');
        let added_str = parts.next().unwrap_or("");
        let deleted_str = parts.next().unwrap_or("");
        let rest_path = parts.next().unwrap_or("");

        let is_binary = added_str == "-" || deleted_str == "-";
        let added = if is_binary {
            None
        } else {
            added_str.parse::<usize>().ok()
        };
        let deleted = if is_binary {
            None
        } else {
            deleted_str.parse::<usize>().ok()
        };

        if rest_path.is_empty() {
            // `-z` のリネーム/コピー時は `<added>\t<deleted>\t\0<old_path>\0<new_path>\0` となるため 2 トークン消費する
            if i + 2 < tokens.len() {
                let new_path = String::from_utf8_lossy(tokens[i + 2]).to_string();
                merge_numstat_entry(&mut map, new_path, added, deleted, is_binary);
                i += 3;
                continue;
            }
        } else {
            merge_numstat_entry(&mut map, rest_path.to_string(), added, deleted, is_binary);
        }
        i += 1;
    }

    map
}

fn merge_numstat_entry(
    map: &mut HashMap<String, (Option<usize>, Option<usize>, bool)>,
    path: String,
    added: Option<usize>,
    deleted: Option<usize>,
    is_binary: bool,
) {
    map.entry(path)
        .and_modify(|e| {
            e.0 = match (e.0, added) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            e.1 = match (e.1, deleted) {
                (Some(a), Some(b)) => Some(a.saturating_add(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            e.2 |= is_binary;
        })
        .or_insert((added, deleted, is_binary));
}
