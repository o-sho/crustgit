//! リポジトリの特殊状態・ロックファイル・未マージファイル判定モジュール。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::command::new_git_command;
use super::query::resolve_git_dir;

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

/// `.git` ディレクトリ内の状態ファイルから特殊状態（Merging / CherryPicking / Reverting / Rebasing）を検出します。
pub fn detect_special_status(git_dir: &Path) -> Option<SpecialStatus> {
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

/// 指定した `.git` ディレクトリ直下に `index.lock` が存在する場合、そのパスを返します。
pub fn index_lock_path_in_git_dir(git_dir: &Path) -> Option<PathBuf> {
    let lock = git_dir.join("index.lock");
    if lock.exists() { Some(lock) } else { None }
}

/// `index.lock` ファイルが存在する場合、そのパスを返します。
pub fn index_lock_path(working_dir: &Path) -> Option<PathBuf> {
    let git_dir = resolve_git_dir(working_dir)?;
    index_lock_path_in_git_dir(&git_dir)
}

/// porcelain v1 の 2 バイトステータスコードがコンフリクト（未マージ）を表すか判定します。
fn is_conflicted_porcelain_bytes(x: u8, y: u8) -> bool {
    matches!(
        (x, y),
        (b'U', b'U')
            | (b'A', b'A')
            | (b'D', b'D')
            | (b'A', b'U')
            | (b'U', b'A')
            | (b'D', b'U')
            | (b'U', b'D')
    )
}

/// porcelain v1 の 2 文字ステータスコードがコンフリクト（未マージ）を表すか判定します。
#[cfg(test)]
pub fn is_conflicted_porcelain_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    bytes.len() == 2 && is_conflicted_porcelain_bytes(bytes[0], bytes[1])
}

/// `git status --porcelain -z` の出力に未マージ（コンフリクト）エントリが含まれるかを軽量に判定します。
pub fn porcelain_z_has_unmerged(raw: &[u8]) -> bool {
    let mut tokens = raw.split(|&b| b == 0).filter(|t| !t.is_empty());
    while let Some(token) = tokens.next() {
        if token.len() < 4 {
            continue;
        }
        let x = token[0];
        let y = token[1];
        // リネーム / コピー時は 2 つ目のトークン (<old_path>) を必ず消費する
        if x == b'R' || x == b'C' || y == b'R' || y == b'C' {
            let _ = tokens.next();
        }
        if is_conflicted_porcelain_bytes(x, y) {
            return true;
        }
    }
    false
}

/// 作業ツリーに未マージ（コンフリクト）ファイルが存在するかを確認します。
pub fn has_unmerged_files(working_dir: &Path) -> bool {
    let mut cmd = new_git_command(working_dir, false);
    cmd.args(["--no-optional-locks", "status", "--porcelain", "-z"])
        .stdin(Stdio::null());
    let Ok(out) = cmd.output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    porcelain_z_has_unmerged(&out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_porcelain_z_has_unmerged() {
        assert!(porcelain_z_has_unmerged(b"MM a.rs\0UU conflict.rs\0"));
        assert!(porcelain_z_has_unmerged(
            b"R  new.rs\0old.rs\0DU deleted.rs\0"
        ));
        assert!(!porcelain_z_has_unmerged(
            b"MM a.rs\0R  new.rs\0UU_fake_old.rs\0?? untracked.txt\0"
        ));
        assert!(!porcelain_z_has_unmerged(b""));
    }

    #[test]
    fn test_special_status_abort_args() {
        assert_eq!(SpecialStatus::Merging.abort_args(), &["merge", "--abort"]);
        assert_eq!(
            SpecialStatus::CherryPicking.abort_args(),
            &["cherry-pick", "--abort"]
        );
        assert_eq!(
            SpecialStatus::Reverting.abort_args(),
            &["revert", "--abort"]
        );
        assert_eq!(SpecialStatus::Rebasing.abort_args(), &["rebase", "--abort"]);
    }
}
