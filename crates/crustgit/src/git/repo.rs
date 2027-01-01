//! 作業ディレクトリ (`working_dir`) を束ねる Git 操作ファサード構造体。

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use super::command::{new_git_command, new_git_command_with_askpass};
use super::query::{
    ahead_commit_count, has_uncommitted_changes, has_unpushed_merge_commits, has_upstream_branch,
    launch_git_gui_blame, resolve_default_remote, resolve_git_dir,
};
use super::refs::{RefConflictKind, RefTargetKind, check_ref_name_conflict};
use super::sequence::run_git_sequence;
use super::status::{SpecialStatus, detect_special_status, has_unmerged_files, index_lock_path};

/// リポジトリの作業ディレクトリを借用して各種 Git 操作を提供する軽量ラッパー。
#[derive(Debug, Clone, Copy)]
pub struct GitRepo<'a> {
    working_dir: &'a Path,
}

impl<'a> GitRepo<'a> {
    /// 作業ディレクトリパスから `GitRepo` を生成します。
    pub fn new(working_dir: &'a Path) -> Self {
        Self { working_dir }
    }

    /// 通常実行用の Git コマンドを生成します。
    pub fn command(&self, force_color: bool) -> Command {
        new_git_command(self.working_dir, force_color)
    }

    /// Askpass 認証委譲付きの Git コマンドを生成します。
    pub fn command_with_askpass(&self, force_color: bool) -> Command {
        new_git_command_with_askpass(self.working_dir, force_color)
    }

    /// `git cat-file -p -- <spec>` を実行し、その出力を返します。
    pub fn cat_file_output(&self, spec: &str) -> Result<Output, String> {
        self.command(false)
            .args(["cat-file", "-p", "--", spec])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("Failed to run git cat-file: {e}"))
    }

    /// `.git` ディレクトリパス（`.git` ファイルの場合は `gitdir:` 先）を解決します。
    pub fn git_dir(&self) -> Option<PathBuf> {
        resolve_git_dir(self.working_dir)
    }

    /// `index.lock` ファイルが存在する場合、そのパスを返します。
    pub fn index_lock_path(&self) -> Option<PathBuf> {
        index_lock_path(self.working_dir)
    }

    /// 進行中の特殊状態（Merging / CherryPicking / Reverting / Rebasing）を検出します。
    pub fn special_status(&self) -> Option<SpecialStatus> {
        let git_dir = self.git_dir()?;
        detect_special_status(&git_dir)
    }

    /// 作業ディレクトリに未コミットの変更が存在するかを返します。
    pub fn has_uncommitted_changes(&self) -> bool {
        has_uncommitted_changes(self.working_dir)
    }

    /// 作業ツリーに未マージ（コンフリクト）ファイルが存在するかを返します。
    pub fn has_unmerged_files(&self) -> bool {
        has_unmerged_files(self.working_dir)
    }

    /// 現在の HEAD ブランチに追跡リモートブランチが設定されているかを判定します。
    pub fn has_upstream_branch(&self) -> bool {
        has_upstream_branch(self.working_dir)
    }

    /// 追跡リモートブランチに対する先行コミット数 (`ahead`) を取得します。
    pub fn ahead_commit_count(&self) -> usize {
        ahead_commit_count(self.working_dir)
    }

    /// 追跡リモートブランチに対する未プッシュ範囲 (`@{u}..HEAD`) にマージコミットが含まれるかを判定します。
    pub fn has_unpushed_merge_commits(&self) -> bool {
        has_unpushed_merge_commits(self.working_dir)
    }

    /// 既定リモート名を取得します（`origin` 優先、なければ先頭 1 件）。
    pub fn default_remote(&self) -> Option<String> {
        resolve_default_remote(self.working_dir)
    }

    /// Git コマンド列を同期的に順次実行します。
    pub fn run_sequence(&self, commands: &[Vec<String>]) -> Result<(), String> {
        run_git_sequence(self.working_dir, commands)
    }

    /// 既存ローカルブランチ・タグと候補名の衝突を検査します。
    pub fn check_ref_name_conflict(
        &self,
        candidate: &str,
        target_kind: RefTargetKind,
        ignore_local_branch: Option<&str>,
    ) -> Result<(), RefConflictKind> {
        check_ref_name_conflict(
            self.working_dir,
            candidate,
            target_kind,
            ignore_local_branch,
        )
    }

    /// 指定ファイル（任意で指定コミット時点）に対して `git gui blame` を起動します。
    pub fn launch_blame(&self, rel_path: &str, commit_hash: Option<&str>) -> Result<(), String> {
        launch_git_gui_blame(self.working_dir, rel_path, commit_hash)
    }
}
