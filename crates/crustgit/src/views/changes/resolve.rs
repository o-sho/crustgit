//! Changes 画面の競合解決プラン構築・実行・判定ヘルパー。

use std::fs;
use std::path::Path;

use iced::Task;

use crate::git::command::build_chunked_git_commands;
use crate::git::repo::GitRepo;
use crate::i18n::{TextKey, tr};

use super::data::FileChange;
use super::{ActiveModal, ChangesApp, ContextSection, Message, ResolveMode};

impl ChangesApp {
    /// コンフリクト解決プランを構築し、Git コマンド列を非同期実行します。
    pub(super) fn execute_resolve(&mut self, mode: ResolveMode, paths: &[String]) -> Task<Message> {
        let plan = build_resolve_plan(
            mode,
            paths,
            |p| {
                self.find_file(ContextSection::Unmerged, p)
                    .map(|f| (f.status_code.as_str(), f.is_submodule))
            },
            |p| fs::symlink_metadata(self.working_dir.join(p)).is_ok_and(|m| !m.is_dir()),
            |p| fs::symlink_metadata(self.working_dir.join(p)).is_ok(),
            |p| {
                let submod = self.working_dir.join(p);
                submod.is_dir() && submod.join(".git").exists()
            },
            |p, stage| fetch_submodule_stage_entry(&self.working_dir, p, stage),
            |p| fetch_submodule_head_hash(&self.working_dir, p),
        );
        if plan.commands.is_empty() {
            if !plan.uninitialized_submodules.is_empty() {
                self.active_modal = Some(ActiveModal::Error(
                    tr(
                        self.lang(),
                        TextKey::UninitializedSubmoduleResolveCurrentError,
                    )
                    .to_string(),
                ));
            }
            return Task::none();
        }
        self.pending_resolved_submodules = plan.resolved_submodules;
        self.spawn_git_commands(plan.commands, false)
    }
}

/// テキスト 3-way マージの対象外（Submodule 競合・削除競合・片側追加競合）かどうかを判定します。
pub(super) fn is_non_text_merge_conflict(fc: &FileChange) -> bool {
    fc.is_submodule || matches!(fc.status_code.as_str(), "DU" | "UD" | "DD" | "AU" | "UA")
}

/// 競合解決の実行計画（Git コマンド列・事後案内対象サブモジュール・未初期化サブモジュール）。
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ResolvePlan {
    pub(super) commands: Vec<Vec<String>>,
    pub(super) resolved_submodules: Vec<String>,
    pub(super) uninitialized_submodules: Vec<String>,
}

/// `git ls-files -u -z -- <path>` のヌル終端出力から対象パス・ステージ（2: Ours, 3: Theirs）の `(mode, hash)` を取得します。
pub(super) fn parse_unmerged_stage_entry_z(
    raw: &[u8],
    target_path: &str,
    target_stage: u8,
) -> Option<(String, String)> {
    let target_stage_str = target_stage.to_string();
    let target_clean = target_path.trim_end_matches('/');
    for entry in raw.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let line = crate::git::output::decode_git_output(entry);
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        if path.trim_end_matches('/') != target_clean {
            continue;
        }
        let mut parts = meta.split_whitespace();
        let mode = parts.next()?;
        let hash = parts.next()?;
        let stage = parts.next()?;
        if stage == target_stage_str {
            return Some((mode.to_string(), hash.to_string()));
        }
    }
    None
}

/// Unmerged 状態エントリについて、指定ステージ（2: Ours, 3: Theirs）の `(mode, hash)` を取得します。
fn fetch_submodule_stage_entry(
    working_dir: &Path,
    path: &str,
    target_stage: u8,
) -> Option<(String, String)> {
    let out = GitRepo::new(working_dir)
        .command(false)
        .args(["ls-files", "-u", "-z", "--", path])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_unmerged_stage_entry_z(&out.stdout, path, target_stage)
}

/// 初期化済みサブモジュールの現在の `HEAD` コミットハッシュを取得します。
fn fetch_submodule_head_hash(working_dir: &Path, path: &str) -> Option<String> {
    let submod_dir = working_dir.join(path);
    if !submod_dir.is_dir() || !submod_dir.join(".git").exists() {
        return None;
    }
    let out = GitRepo::new(&submod_dir)
        .command(false)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let hash = crate::git::output::decode_git_output(&out.stdout)
        .trim()
        .to_string();
    (!hash.is_empty()).then_some(hash)
}

/// 競合解決モードと対象ファイル情報から実行する Git コマンド列と事後案内対象を構築します。
#[allow(clippy::too_many_arguments)]
pub(super) fn build_resolve_plan<'a, F, G, K, H, I, J>(
    mode: ResolveMode,
    paths: &[String],
    find_info: F,
    path_exists: G,
    submod_dir_exists: K,
    submod_initialized: H,
    find_stage_entry: I,
    find_submod_head_hash: J,
) -> ResolvePlan
where
    F: Fn(&str) -> Option<(&'a str, bool)>,
    G: Fn(&str) -> bool,
    K: Fn(&str) -> bool,
    H: Fn(&str) -> bool,
    I: Fn(&str, u8) -> Option<(String, String)>,
    J: Fn(&str) -> Option<String>,
{
    let mut plan = ResolvePlan::default();
    match mode {
        ResolveMode::Ours | ResolveMode::Theirs => {
            let (target_stage, side_flag) = if mode == ResolveMode::Ours {
                (2, "--ours")
            } else {
                (3, "--theirs")
            };
            let mut rm_paths = Vec::new();
            let mut co_paths = Vec::new();
            for p in paths {
                let (status, is_submodule) = find_info(p).unwrap_or(("", false));
                let is_delete_side = match mode {
                    ResolveMode::Ours => matches!(status, "DU" | "DD" | "UA"),
                    ResolveMode::Theirs => matches!(status, "UD" | "DD" | "AU"),
                    ResolveMode::Current => false,
                };
                if is_delete_side {
                    rm_paths.push(p.clone());
                } else if is_submodule {
                    if let Some((stage_mode, hash)) = find_stage_entry(p, target_stage) {
                        if stage_mode == "160000" {
                            let needs_sync =
                                find_submod_head_hash(p).as_deref() != Some(hash.as_str());
                            plan.commands.push(vec![
                                "update-index".into(),
                                format!("--cacheinfo=160000,{hash},{p}"),
                            ]);
                            if needs_sync {
                                plan.resolved_submodules.push(p.clone());
                            }
                        } else {
                            co_paths.push(p.clone());
                        }
                    }
                } else {
                    co_paths.push(p.clone());
                }
            }
            if !rm_paths.is_empty() {
                plan.commands
                    .extend(build_chunked_git_commands(&["rm", "-f", "--"], &rm_paths));
            }
            if !co_paths.is_empty() {
                plan.commands.extend(build_chunked_git_commands(
                    &["checkout", side_flag, "--"],
                    &co_paths,
                ));
                plan.commands
                    .extend(build_chunked_git_commands(&["add", "--"], &co_paths));
            }
        }
        ResolveMode::Current => {
            let mut rm_paths = Vec::new();
            let mut add_paths = Vec::new();
            for p in paths {
                let (_, is_submodule) = find_info(p).unwrap_or(("", false));
                if is_submodule {
                    if submod_initialized(p) {
                        add_paths.push(p.clone());
                    } else if !submod_dir_exists(p) {
                        rm_paths.push(p.clone());
                    } else {
                        plan.uninitialized_submodules.push(p.clone());
                    }
                } else if path_exists(p) {
                    add_paths.push(p.clone());
                } else {
                    rm_paths.push(p.clone());
                }
            }
            if !rm_paths.is_empty() {
                plan.commands
                    .extend(build_chunked_git_commands(&["rm", "-f", "--"], &rm_paths));
            }
            if !add_paths.is_empty() {
                plan.commands
                    .extend(build_chunked_git_commands(&["add", "--"], &add_paths));
            }
        }
    }
    plan
}

/// 通常ファイルに標準的な Git コンフリクトマーカー（`<<<<<<<` / `|||||||` / `>>>>>>>`）が残存しているかを判定します。
pub(super) fn file_has_conflict_markers(path: &Path) -> bool {
    use std::io::Read;
    const MAX_SCAN_BYTES: u64 = 5 * 1024 * 1024;
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut buf = Vec::new();
    if file.take(MAX_SCAN_BYTES).read_to_end(&mut buf).is_err() {
        return false;
    }
    let decoded = crate::encoding::detect_and_decode(&buf);
    if decoded.format.is_binary {
        return false;
    }
    decoded.text.lines().any(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.starts_with("<<<<<<< ")
            || line == "<<<<<<<"
            || line.starts_with("||||||| ")
            || line == "|||||||"
            || line.starts_with(">>>>>>> ")
            || line == ">>>>>>>"
    })
}

/// Submodule のコミットハッシュを 7 桁に短縮します（`None` の場合は `"none"`）。
pub(super) fn short_submodule_commit(commit: Option<&str>) -> &str {
    match commit {
        Some(s) => s.get(..7).unwrap_or(s),
        None => "none",
    }
}
