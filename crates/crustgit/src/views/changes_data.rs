//! Changes 画面用 Git 状態データ読み込みモジュール。
//!
//! `git status --porcelain -z` や Stash リスト、特殊状態（MERGING, CHERRY-PICKING等）の解析を行い、
//! Changes 画面描画用のスナップショット構造体（ChangesSnapshot）を生成します。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::encoding::detect_and_decode;
use crate::git_runner::{new_git_command, resolve_git_dir};

/// Git リポジトリの特殊状態（マージ中、チェリーピック中等）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialStatus {
    /// マージ実行中（`MERGE_HEAD` 存在）。
    Merging,
    /// チェリーピック実行中（`CHERRY_PICK_HEAD` 存在）。
    CherryPicking,
    /// リバート実行中（`REVERT_HEAD` 存在）。
    Reverting,
    /// リベース実行中（`rebase-merge` / `rebase-apply` 存在）。
    Rebasing,
}

impl SpecialStatus {
    /// 特殊状態の中断（Abort）用 Git 引数を取得します。
    pub fn abort_args(self) -> &'static [&'static str] {
        match self {
            SpecialStatus::Merging => &["merge", "--abort"],
            SpecialStatus::CherryPicking => &["cherry-pick", "--abort"],
            SpecialStatus::Reverting => &["revert", "--abort"],
            SpecialStatus::Rebasing => &["rebase", "--abort"],
        }
    }
}

/// Submodule（gitlink）の差分・状態サマリー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleSummary {
    /// 比較元（HEAD または Index）に記録されているコミットハッシュ。
    pub old_commit: Option<String>,
    /// 比較先（Index またはサブモジュール実体 HEAD）のコミットハッシュ。
    pub new_commit: Option<String>,
    /// サブモジュール内に追跡済みファイルの変更があるか。
    pub has_modified_content: bool,
    /// サブモジュール内に未追跡ファイルがあるか。
    pub has_untracked_content: bool,
}

/// 個々の変更ファイル情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// 2文字の porcelain ステータスコード（例: `M `, ` M`, `??`, `UU`）。
    pub status_code: String,
    /// ファイルの相対パス（リネーム時は変更後パス）。
    pub path: String,
    /// リネーム・コピー元の相対パス（`R` / `C` の場合のみ）。
    pub orig_path: Option<String>,
    /// 未追跡ファイル（`??`）かどうか。
    pub is_untracked: bool,
    /// Submodule（gitlink / モード `160000`）かどうか。
    pub is_submodule: bool,
    /// Submodule の状態サマリー（`is_submodule == true` の場合）。
    pub submodule_summary: Option<SubmoduleSummary>,
}

/// Stash エントリ情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    /// Stash セレクタ（例: `stash@{0}`）。
    pub selector: String,
    /// Stash の要約メッセージ。
    pub message: String,
}

/// ヘッダー表示用ブランチ/追跡情報。
#[derive(Debug, Clone, Default)]
pub struct BranchHeaderInfo {
    /// ブランチ名（Detached HEAD 時はタグ名または短縮ハッシュ）。
    pub label: String,
    /// Detached HEAD 状態かどうか。
    pub is_detached: bool,
    /// 初回コミット前（Unborn HEAD）かどうか。
    pub is_unborn: bool,
    /// 現在のブランチの上流追跡ブランチ名（例: `"origin/main"`）。
    pub upstream_branch: Option<String>,
    /// 上流に対する先行コミット数（`ahead`）。
    pub ahead: u32,
    /// 上流に対する遅延コミット数（`behind`）。
    pub behind: u32,
}

/// Changes 画面に表示する全体状態のスナップショット。
#[derive(Debug, Clone, Default)]
pub struct ChangesSnapshot {
    /// 現在のブランチ・追跡状態。
    pub branch: BranchHeaderInfo,
    /// 進行中の特殊状態（マージ中・リベース中等）。
    pub special_status: Option<SpecialStatus>,
    /// `index.lock` が残留している場合のファイルパス。
    pub index_lock_path: Option<PathBuf>,
    /// 特殊状態時の既定コミットメッセージ（`MERGE_MSG` 等）。
    pub default_commit_message: Option<String>,
    /// 現在の Stash 一覧。
    pub stashes: Vec<StashEntry>,
    /// コンフリクト中の未マージファイル一覧。
    pub unmerged: Vec<FileChange>,
    /// ステージ済み変更ファイル一覧。
    pub staged: Vec<FileChange>,
    /// 未ステージ変更・未追跡ファイル一覧。
    pub unstaged: Vec<FileChange>,
    /// `.gitignore` 等で無視されているファイル一覧（`show_ignored` 有効時のみ取得）。
    pub ignored: Vec<FileChange>,
}

impl ChangesSnapshot {
    /// 変更ファイルが一切存在しないか（クリーンか）を返します。
    #[allow(dead_code)]
    pub fn is_clean(&self) -> bool {
        self.unmerged.is_empty() && self.staged.is_empty() && self.unstaged.is_empty()
    }
}

/// 作業ディレクトリから最新の ChangesSnapshot を取得・生成します。
pub fn load_changes_snapshot(
    working_dir: &Path,
    show_ignored: bool,
) -> Result<ChangesSnapshot, String> {
    let git_dir = resolve_git_dir(working_dir);
    let special_status = git_dir.as_deref().and_then(detect_special_status);
    let index_lock_path = git_dir.as_deref().and_then(|gd| {
        let p = gd.join("index.lock");
        if p.exists() { Some(p) } else { None }
    });

    let (stashes, status_out) = std::thread::scope(|s| {
        let h_stashes = s.spawn(|| load_stash_list(working_dir));
        let h_status = s.spawn(|| {
            let mut cmd = new_git_command(working_dir, false);
            cmd.args(["--no-optional-locks", "status", "--porcelain=v2", "-z", "--branch", "-uall"]);
            if show_ignored {
                cmd.arg("--ignored");
            }
            cmd.stdin(Stdio::null());
            cmd.output()
                .map_err(|e| format!("Failed to run git status: {e}"))
        });

        let stashes = h_stashes.join().unwrap_or_default();
        let status_out = h_status
            .join()
            .unwrap_or_else(|_| Err("git status worker panicked".to_string()));
        (stashes, status_out)
    });

    let out = status_out?;
    if !out.status.success() {
        let stderr = crate::git_runner::format_git_command_error(&out, "git status");
        if stderr.to_ascii_lowercase().contains("dubious ownership") {
            let lang = crate::settings::AppSettings::load().language;
            let hint = crate::i18n::tr_dubious_ownership_hint(
                lang,
                &working_dir.display().to_string(),
            );
            return Err(format!("{stderr}\n\n{hint}"));
        }
        return Err(stderr);
    }

    let (mut branch, mut unmerged, mut staged, mut unstaged, mut ignored) =
        parse_porcelain_v2_z(&out.stdout);
    if branch.is_detached && !branch.is_unborn {
        branch.label = resolve_detached_label(working_dir);
    }

    let current_branch = if !branch.is_detached && !branch.is_unborn {
        Some(branch.label.as_str())
    } else {
        None
    };
    let default_commit_message = git_dir
        .as_deref()
        .and_then(|gd| read_special_commit_message(gd, special_status, current_branch))
        .or_else(|| {
            // 特殊状態（MERGE_MSG 等）も SQUASH_MSG も存在しない通常状態に限り、commit.template をフォールバックとして読み込む
            // 優先順位: MERGE_MSG 等 > SQUASH_MSG > commit.template
            if special_status.is_none() {
                load_commit_template(working_dir)
            } else {
                None
            }
        });

    enrich_submodule_info(working_dir, &mut unmerged, &mut staged, &mut unstaged);
    let sort_by_path = |items: &mut Vec<FileChange>| {
        items.sort_by(|a, b| {
            a.path
                .bytes()
                .map(|byte| byte.to_ascii_lowercase())
                .cmp(b.path.bytes().map(|byte| byte.to_ascii_lowercase()))
                .then_with(|| a.path.cmp(&b.path))
        });
    };
    sort_by_path(&mut unmerged);
    sort_by_path(&mut staged);
    sort_by_path(&mut unstaged);
    sort_by_path(&mut ignored);

    Ok(ChangesSnapshot {
        branch,
        special_status,
        index_lock_path,
        default_commit_message,
        stashes,
        unmerged,
        staged,
        unstaged,
        ignored,
    })
}

/// `.git` ディレクトリ内の状態ファイルから特殊状態（Merging / CherryPicking / Reverting / Rebasing）を検出します。
fn detect_special_status(git_dir: &Path) -> Option<SpecialStatus> {
    if git_dir.join("MERGE_HEAD").exists() {
        return Some(SpecialStatus::Merging);
    }
    if git_dir.join("CHERRY_PICK_HEAD").exists() {
        return Some(SpecialStatus::CherryPicking);
    }
    if git_dir.join("REVERT_HEAD").exists() {
        return Some(SpecialStatus::Reverting);
    }
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        return Some(SpecialStatus::Rebasing);
    }
    None
}

/// 特殊状態中または `git merge --squash` 後の既定コミットメッセージ（`MERGE_MSG`, `rebase-merge/message`, `SQUASH_MSG` 等）から `#` コメント行を除去して読み込みます。
fn read_special_commit_message(
    git_dir: &Path,
    status: Option<SpecialStatus>,
    current_branch: Option<&str>,
) -> Option<String> {
    let candidates: Vec<PathBuf> = match status {
        Some(SpecialStatus::Rebasing) => vec![
            git_dir.join("rebase-merge").join("message"),
            git_dir.join("rebase-apply").join("final-commit"),
            git_dir.join("MERGE_MSG"),
        ],
        Some(_) => vec![git_dir.join("MERGE_MSG")],
        // 通常状態でも `git merge --squash` 実行後は `SQUASH_MSG` が生成されるため読み込む
        None => vec![git_dir.join("SQUASH_MSG")],
    };
    let branch_for_merge = if status == Some(SpecialStatus::Merging) {
        current_branch
    } else {
        None
    };
    for path in candidates {
        if let Ok(content) = fs::read_to_string(&path)
            && let Some(msg) = clean_merge_msg(&content, branch_for_merge) {
                return Some(msg);
            }
    }
    None
}

/// `git config --path --get commit.template` からテンプレートファイルを取得して読み込みます。
/// 相対パスの場合は `working_dir` 基準で解決し、未設定・存在しない・読み込み失敗時は `None` を返します。
fn load_commit_template(working_dir: &Path) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["config", "--path", "--get", "commit.template"]);
    cmd.stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let raw_path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if raw_path.is_empty() {
        return None;
    }
    let path = PathBuf::from(&raw_path);
    let resolved = if path.is_absolute() {
        path
    } else {
        working_dir.join(path)
    };
    fs::read_to_string(&resolved)
        .ok()
        .map(|s| crate::git_runner::sanitize_display_text(&s))
}

/// `.git/MERGE_MSG` 等の内容を整形します（`into <current_branch>` 補完および `# Conflicts:` セクションの保持）。
pub fn clean_merge_msg(content: &str, current_branch: Option<&str>) -> Option<String> {
    let sanitized = crate::git_runner::sanitize_display_text(content);
    let mut out_lines: Vec<String> = Vec::new();
    let mut in_conflicts = false;

    for line in sanitized.lines() {
        let trimmed_start = line.trim_start();
        if let Some(after_hash) = trimmed_start.strip_prefix('#') {
            if after_hash.trim() == "Conflicts:" {
                in_conflicts = true;
                out_lines.push(line.to_string());
                continue;
            }
            if in_conflicts {
                // `#\t<file>` や `# <file>` の競合ファイル行は `#` 付きのまま保持し、それ以外の案内コメントは除外する
                if after_hash.starts_with('\t') || after_hash.starts_with("  ") {
                    out_lines.push(line.to_string());
                    continue;
                }
                in_conflicts = false;
            }
            // 一般的な Git 案内コメント行は除外
            continue;
        }
        in_conflicts = false;
        out_lines.push(line.to_string());
    }

    // 1行目の `into <current_branch>` 補完
    if let Some(branch) = current_branch
        && let Some(first) = out_lines.first_mut() {
            let t = first.trim();
            if t.starts_with("Merge ") && !t.contains(" into ") {
                *first = format!("{t} into {branch}");
            }
        }

    let text = out_lines.join("\n").trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Detached HEAD 時の表示ラベル（タグ完全一致、または短縮コミットハッシュ）を取得します。
fn resolve_detached_label(working_dir: &Path) -> String {
    let mut tag_cmd = new_git_command(working_dir, false);
    tag_cmd
        .args(["describe", "--tags", "--exact-match", "HEAD"])
        .stdin(Stdio::null());
    if let Ok(out) = tag_cmd.output()
        && out.status.success() {
            let tag = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !tag.is_empty() {
                return tag;
            }
        }

    let mut hash_cmd = new_git_command(working_dir, false);
    hash_cmd
        .args(["rev-parse", "--short", "HEAD"])
        .stdin(Stdio::null());
    match hash_cmd.output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        _ => "HEAD (unborn)".to_string(),
    }
}

/// `git stash list` を実行して `StashEntry` の一覧を取得します。
fn load_stash_list(working_dir: &Path) -> Vec<StashEntry> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["stash", "list", "--format=%gd|%s"])
        .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (sel, msg) = line.split_once('|')?;
            Some(StashEntry {
                selector: sel.trim().to_string(),
                message: msg.trim().to_string(),
            })
        })
        .collect()
}

/// 直前のコミットメッセージ（`git log -1 --pretty=%B`）を取得します。
pub fn load_last_commit_message(working_dir: &Path) -> Option<String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["log", "-1", "--pretty=%B"]).stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

/// 指定ファイルがバイナリファイルかを判定します（先頭8KBの `\0` チェック）。
pub fn is_file_binary(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut buf = vec![0u8; 8192];
    let Ok(n) = file.read(&mut buf) else {
        return false;
    };
    buf.truncate(n);
    detect_and_decode(&buf).format.is_binary
}

/// 指定リビジョン（例: `":0"`, `"HEAD"`）のファイルがバイナリかを判定します（先頭8KBチェック）。
pub fn is_revision_binary(working_dir: &Path, rev: &str, rel_path: &str) -> bool {
    let spec = format!("{rev}:{rel_path}");
    let Ok(out) = new_git_command(working_dir, false)
        .args(["cat-file", "-p", "--", &spec])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let slice = &out.stdout[..out.stdout.len().min(8192)];
    detect_and_decode(slice).format.is_binary
}

/// `git status --porcelain=v2 -z --branch` のヌル終端バイナリ出力をパースし、
/// `(BranchHeaderInfo, unmerged, staged, unstaged, ignored)` を返します。
pub fn parse_porcelain_v2_z(
    raw: &[u8],
) -> (
    BranchHeaderInfo,
    Vec<FileChange>,
    Vec<FileChange>,
    Vec<FileChange>,
    Vec<FileChange>,
) {
    let mut branch = BranchHeaderInfo::default();
    let mut unmerged = Vec::new();
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut ignored = Vec::new();

    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());
    while let Some(token) = tokens.next() {
        let entry = String::from_utf8_lossy(token);

        if let Some(rest) = entry.strip_prefix("# ") {
            if let Some(oid) = rest.strip_prefix("branch.oid ") {
                if oid == "(initial)" {
                    branch.is_unborn = true;
                }
            } else if let Some(head) = rest.strip_prefix("branch.head ") {
                if head == "(detached)" {
                    branch.is_detached = true;
                } else {
                    branch.label = head.to_string();
                    branch.is_detached = false;
                }
            } else if let Some(up) = rest.strip_prefix("branch.upstream ") {
                let trimmed = up.trim();
                if !trimmed.is_empty() {
                    branch.upstream_branch = Some(trimmed.to_string());
                }
            } else if let Some(ab) = rest.strip_prefix("branch.ab ") {
                for part in ab.split_whitespace() {
                    if let Some(a) = part.strip_prefix('+') {
                        branch.ahead = a.parse().unwrap_or(0);
                    } else if let Some(b) = part.strip_prefix('-') {
                        branch.behind = b.parse().unwrap_or(0);
                    }
                }
            }
            continue;
        }

        if let Some(path) = entry.strip_prefix("? ") {
            unstaged.push(FileChange {
                status_code: "??".to_string(),
                path: path.to_string(),
                orig_path: None,
                is_untracked: true,
                is_submodule: false,
                submodule_summary: None,
            });
            continue;
        }

        if let Some(path) = entry.strip_prefix("! ") {
            ignored.push(FileChange {
                status_code: "!!".to_string(),
                path: path.to_string(),
                orig_path: None,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            });
            continue;
        }

        if entry.starts_with("1 ") {
            let mut parts = entry.splitn(9, ' ');
            let _tag = parts.next();
            let xy = parts.next().unwrap_or("..");
            let sub = parts.next().unwrap_or("....");
            let m_h = parts.next().unwrap_or("");
            let m_i = parts.next().unwrap_or("");
            let m_w = parts.next().unwrap_or("");
            for _ in 0..2 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else {
                continue;
            };
            let is_sub = sub.starts_with('S')
                || m_h == "160000"
                || m_i == "160000"
                || m_w == "160000";
            let mut chars = xy.chars();
            let x = match chars.next().unwrap_or('.') {
                '.' => ' ',
                c => c,
            };
            let y = match chars.next().unwrap_or('.') {
                '.' => ' ',
                c => c,
            };
            if x != ' ' {
                staged.push(FileChange {
                    status_code: format!("{x} "),
                    path: path.to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: is_sub,
                    submodule_summary: None,
                });
            }
            if y != ' ' {
                unstaged.push(FileChange {
                    status_code: format!(" {y}"),
                    path: path.to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: is_sub,
                    submodule_summary: None,
                });
            }
            continue;
        }
        if entry.starts_with("2 ") {
            let mut parts = entry.splitn(10, ' ');
            let _tag = parts.next();
            let xy = parts.next().unwrap_or("..");
            let sub = parts.next().unwrap_or("....");
            let m_h = parts.next().unwrap_or("");
            let m_i = parts.next().unwrap_or("");
            let m_w = parts.next().unwrap_or("");
            for _ in 0..3 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else {
                continue;
            };
            let orig_path = tokens
                .next()
                .map(|t| String::from_utf8_lossy(t).into_owned());
            let is_sub = sub.starts_with('S')
                || m_h == "160000"
                || m_i == "160000"
                || m_w == "160000";
            let mut chars = xy.chars();
            let x = match chars.next().unwrap_or('.') {
                '.' => ' ',
                c => c,
            };
            let y = match chars.next().unwrap_or('.') {
                '.' => ' ',
                c => c,
            };
            if x != ' ' {
                staged.push(FileChange {
                    status_code: format!("{x} "),
                    path: path.to_string(),
                    orig_path,
                    is_untracked: false,
                    is_submodule: is_sub,
                    submodule_summary: None,
                });
            }
            if y != ' ' {
                unstaged.push(FileChange {
                    status_code: format!(" {y}"),
                    path: path.to_string(),
                    orig_path: None,
                    is_untracked: false,
                    is_submodule: is_sub,
                    submodule_summary: None,
                });
            }
            continue;
        }

        if entry.starts_with("u ") {
            let mut parts = entry.splitn(11, ' ');
            let _tag = parts.next();
            let xy = parts.next().unwrap_or("UU");
            let sub = parts.next().unwrap_or("....");
            let m1 = parts.next().unwrap_or("");
            let m2 = parts.next().unwrap_or("");
            let m3 = parts.next().unwrap_or("");
            let m_w = parts.next().unwrap_or("");
            for _ in 0..3 {
                let _ = parts.next();
            }
            let Some(path) = parts.next() else {
                continue;
            };
            let is_sub = sub.starts_with('S')
                || m1 == "160000"
                || m2 == "160000"
                || m3 == "160000"
                || m_w == "160000";
            unmerged.push(FileChange {
                status_code: xy.to_string(),
                path: path.to_string(),
                orig_path: None,
                is_untracked: false,
                is_submodule: is_sub,
                submodule_summary: None,
            });
        }
    }

    if branch.is_unborn && branch.label.is_empty() {
        branch.label = "HEAD (unborn)".to_string();
    }

    (branch, unmerged, staged, unstaged, ignored)
}

/// `git status --porcelain -z` のヌル終端バイナリ出力をパースし、(unmerged, staged, unstaged, ignored) に分類します。
pub fn parse_porcelain_z(
    raw: &[u8],
) -> (
    Vec<FileChange>,
    Vec<FileChange>,
    Vec<FileChange>,
    Vec<FileChange>,
) {
    let mut unmerged = Vec::new();
    let mut staged = Vec::new();
    let mut unstaged = Vec::new();
    let mut ignored = Vec::new();

    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());
    while let Some(token) = tokens.next() {
        let entry = String::from_utf8_lossy(token);
        if entry.len() < 4 {
            continue;
        }
        let x = entry.chars().next().unwrap_or(' ');
        let y = entry.chars().nth(1).unwrap_or(' ');
        let path = entry[3..].to_string();

        // リネーム / コピー時は2つ目のトークン (<old_path>) を必ず消費する
        let orig_path = if x == 'R' || x == 'C' || y == 'R' || y == 'C' {
            tokens
                .next()
                .map(|t| String::from_utf8_lossy(t).into_owned())
        } else {
            None
        };

        let code = format!("{x}{y}");
        let is_conflicted = matches!(code.as_str(), "UU" | "AA" | "DD" | "AU" | "UA" | "DU" | "UD");
        if is_conflicted {
            unmerged.push(FileChange {
                status_code: code,
                path,
                orig_path,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            });
            continue;
        }

        if code == "!!" {
            ignored.push(FileChange {
                status_code: "!!".to_string(),
                path,
                orig_path: None,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            });
            continue;
        }

        if code == "??" {
            unstaged.push(FileChange {
                status_code: "??".to_string(),
                path,
                orig_path: None,
                is_untracked: true,
                is_submodule: false,
                submodule_summary: None,
            });
            continue;
        }

        if x != ' ' && x != '?' {
            staged.push(FileChange {
                status_code: format!("{x} "),
                path: path.clone(),
                orig_path,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            });
        }
        if y != ' ' && y != '?' {
            unstaged.push(FileChange {
                status_code: format!(" {y}"),
                path,
                orig_path: None,
                is_untracked: false,
                is_submodule: false,
                submodule_summary: None,
            });
        }
    }

    (unmerged, staged, unstaged, ignored)
}

/// `git ls-files -s -z` および `git ls-tree -r -z HEAD` から gitlink（モード `160000`）を検出し、
/// 該当する `FileChange` に `is_submodule` と `submodule_summary` を付与します。
fn enrich_submodule_info(
    working_dir: &Path,
    unmerged: &mut [FileChange],
    staged: &mut [FileChange],
    unstaged: &mut [FileChange],
) {
    if unmerged.is_empty() && staged.is_empty() && unstaged.is_empty() {
        return;
    }
    let has_submodule = unmerged.iter().any(|i| i.is_submodule)
        || staged.iter().any(|i| i.is_submodule)
        || unstaged.iter().any(|i| i.is_submodule);
    if !has_submodule {
        return;
    }

    let index_gitlinks = collect_gitlinks_from_index(working_dir);
    let head_gitlinks = collect_gitlinks_from_head(working_dir);

    for item in unmerged.iter_mut() {
        let key = item.path.trim_end_matches('/');
        if index_gitlinks.contains_key(key) || head_gitlinks.contains_key(key) {
            item.is_submodule = true;
            item.submodule_summary = Some(SubmoduleSummary {
                old_commit: head_gitlinks.get(key).cloned(),
                new_commit: index_gitlinks.get(key).cloned(),
                has_modified_content: false,
                has_untracked_content: false,
            });
        }
    }

    for item in staged.iter_mut() {
        let key = item.path.trim_end_matches('/');
        if index_gitlinks.contains_key(key) || head_gitlinks.contains_key(key) {
            item.is_submodule = true;
            item.submodule_summary = Some(SubmoduleSummary {
                old_commit: head_gitlinks.get(key).cloned(),
                new_commit: index_gitlinks.get(key).cloned(),
                has_modified_content: false,
                has_untracked_content: false,
            });
        }
    }

    for item in unstaged.iter_mut() {
        if item.is_untracked {
            continue;
        }
        let key = item.path.trim_end_matches('/');
        if index_gitlinks.contains_key(key) || head_gitlinks.contains_key(key) {
            item.is_submodule = true;
            let old_commit = index_gitlinks
                .get(key)
                .cloned()
                .or_else(|| head_gitlinks.get(key).cloned());
            let submod_dir = working_dir.join(key);
            let (new_commit, has_modified_content, has_untracked_content) =
                read_submodule_worktree_state(&submod_dir);
            item.submodule_summary = Some(SubmoduleSummary {
                old_commit,
                new_commit,
                has_modified_content,
                has_untracked_content,
            });
        }
    }
}

/// `git ls-files -s -z` からモード `160000` のパスとコミットハッシュを収集します。
fn collect_gitlinks_from_index(working_dir: &Path) -> std::collections::HashMap<String, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["ls-files", "-s", "-z"]).stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return std::collections::HashMap::new();
    };
    if !out.status.success() {
        return std::collections::HashMap::new();
    }
    parse_gitlinks_ls_z(&out.stdout, false)
}

/// `git ls-tree -r -z HEAD` からモード `160000` のパスとコミットハッシュを収集します。
fn collect_gitlinks_from_head(working_dir: &Path) -> std::collections::HashMap<String, String> {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["ls-tree", "-r", "-z", "HEAD"])
        .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return std::collections::HashMap::new();
    };
    if !out.status.success() {
        return std::collections::HashMap::new();
    }
    parse_gitlinks_ls_z(&out.stdout, true)
}

/// `ls-files -s -z` または `ls-tree -r -z` の出力からモード `160000` エントリを抽出します。
fn parse_gitlinks_ls_z(
    raw: &[u8],
    is_ls_tree: bool,
) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for entry in raw.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        let s = String::from_utf8_lossy(entry);
        let Some((meta, path)) = s.split_once('\t') else {
            continue;
        };
        let parts: Vec<&str> = meta.split_whitespace().collect();
        if parts.len() < 3 || parts[0] != "160000" {
            continue;
        }
        let hash = if is_ls_tree { parts[2] } else { parts[1] };
        map.insert(path.trim_end_matches('/').to_string(), hash.to_string());
    }
    map
}

/// サブモジュール実体ディレクトリの HEAD ハッシュと dirty 状態（追跡変更・未追跡ファイル）を取得します。
fn read_submodule_worktree_state(submod_dir: &Path) -> (Option<String>, bool, bool) {
    if !submod_dir.exists() {
        return (None, false, false);
    }

    let new_commit = {
        let mut cmd = new_git_command(submod_dir, false);
        cmd.args(["rev-parse", "HEAD"]).stdin(Stdio::null());
        cmd.output().ok().and_then(|o| {
            if o.status.success() {
                let h = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if h.is_empty() { None } else { Some(h) }
            } else {
                None
            }
        })
    };

    let (mut has_modified, mut has_untracked) = (false, false);
    let mut cmd = new_git_command(submod_dir, false);
    cmd.args(["--no-optional-locks", "status", "--porcelain"]).stdin(Stdio::null());
    if let Ok(out) = cmd.output()
        && out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if line.starts_with("??") {
                    has_untracked = true;
                } else if !line.trim().is_empty() {
                    has_modified = true;
                }
            }
        }

    (new_commit, has_modified, has_untracked)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn test_clean_merge_msg_with_conflicts_and_into_branch() {
        let raw = "Merge branch 'test2'\n\n# Conflicts:\n#\tsrc/main.rs\n#\tsrc/config.rs\n# Please enter a commit message.\n";
        let cleaned = clean_merge_msg(raw, Some("main")).unwrap();
        assert_eq!(
            cleaned,
            "Merge branch 'test2' into main\n\n# Conflicts:\n#    src/main.rs\n#    src/config.rs"
        );
    }

    #[test]
    fn test_clean_merge_msg_space_indent_and_non_merge() {
        let raw = "feat: cherry-pick target\n\n# Conflicts:\n#   src/space.rs\n#\tsrc/tab.rs\n# Please enter a commit message.\n";
        let cleaned = clean_merge_msg(raw, None).unwrap();
        assert_eq!(
            cleaned,
            "feat: cherry-pick target\n\n# Conflicts:\n#   src/space.rs\n#    src/tab.rs"
        );
    }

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

    #[test]
    fn test_read_squash_msg_when_no_special_status() {
        let dir = std::env::temp_dir().join(format!(
            "crustgit_test_squash_msg_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let squash_path = dir.join("SQUASH_MSG");
        fs::write(
            &squash_path,
            "Squashed commit of the following:\n\ncommit 1234567\nAuthor: Test <test@example.com>\n\n    feat: add squash support\n# Please enter the commit message.\n",
        )
        .unwrap();

        let msg = read_special_commit_message(&dir, None, Some("main"));
        assert_eq!(
            msg.as_deref(),
            Some("Squashed commit of the following:\n\ncommit 1234567\nAuthor: Test <test@example.com>\n\n    feat: add squash support")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_porcelain_v2_z_detects_submodule_by_160000_mode_when_sub_is_n() {
        let raw = b"u DD N... 160000 160000 000000 000000 1111111111111111111111111111111111111111 2222222222222222222222222222222222222222 0000000000000000000000000000000000000000 libs/deleted_sub\0";
        let (_branch, unmerged, _staged, _unstaged, _ignored) = parse_porcelain_v2_z(raw);
        assert_eq!(unmerged.len(), 1);
        assert_eq!(unmerged[0].path, "libs/deleted_sub");
        assert_eq!(unmerged[0].status_code, "DD");
        assert!(unmerged[0].is_submodule);
    }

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
}
