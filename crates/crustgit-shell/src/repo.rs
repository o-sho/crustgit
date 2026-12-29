//! Git リポジトリ状態判定およびメタデータ解決モジュール。
//!
//! エクスプローラー上の選択パスから `.git` ディレクトリやサブモジュール・ワークツリーの判定、
//! HEAD ブランチ/タグ名/コミットハッシュのパース、特殊状態（マージ中・リベース中等）を軽量に検査します。

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Component, Path, PathBuf};

/// リポジトリの特殊な進行中状態（メニュー最上部に警告ヘッダーとして表示）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoWarning {
    /// マージ実行中（`MERGE_HEAD` 存在時）。
    Merging,
    /// チェリーピック実行中（`CHERRY_PICK_HEAD` 存在時）。
    CherryPicking,
    /// リバート実行中（`REVERT_HEAD` 存在時）。
    Reverting,
    /// リベース実行中（`rebase-merge` または `rebase-apply` 存在時）。
    Rebasing,
}

impl RepoWarning {
    /// コンテキストメニューに表示する警告ラベル文字列を返します。
    pub fn label(self) -> &'static str {
        match self {
            RepoWarning::Merging => "MERGING",
            RepoWarning::CherryPicking => "CHERRY-PICKING",
            RepoWarning::Reverting => "REVERTING",
            RepoWarning::Rebasing => "REBASING",
        }
    }
}

/// 対象パスの Git リポジトリ判定結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoState {
    /// Git リポジトリ配下ではない。
    NotGit,
    /// Git リポジトリ配下。
    Git {
        /// リポジトリの作業ツリールートディレクトリ。
        repo_root: PathBuf,
        /// 実際の `.git` ディレクトリ（worktree / submodule の場合は解決後のパス）。
        git_dir: PathBuf,
        /// メニューに表示する現在の HEAD ラベル（ブランチ名、タグ名、または短縮ハッシュ）。
        head_label: String,
        /// マージ中・リベース中などの警告状態（通常時は `None`）。
        warning: Option<RepoWarning>,
    },
}

/// アンカーパスから上位ディレクトリを辿ってGitリポジトリ状態を判定する。
pub fn inspect_path(anchor_path: &Path, is_dir: bool) -> RepoState {
    let start_dir = if is_dir {
        anchor_path
    } else {
        match anchor_path.parent() {
            Some(parent) => parent,
            None => return RepoState::NotGit,
        }
    };

    for dir in start_dir.ancestors() {
        let dot_git = dir.join(".git");
        if let Ok(meta) = fs::metadata(&dot_git) {
            let git_dir = if meta.is_dir() {
                dot_git
            } else if meta.is_file() {
                match resolve_gitdir_file(&dot_git, dir) {
                    Some(resolved) => resolved,
                    None => return RepoState::NotGit,
                }
            } else {
                continue;
            };

            let common_dir = resolve_common_dir(&git_dir);
            let warning = detect_warning(&git_dir);
            let head_label = resolve_head_label(&git_dir, &common_dir);

            return RepoState::Git {
                repo_root: dir.to_path_buf(),
                git_dir,
                head_label,
                warning,
            };
        }
    }

    RepoState::NotGit
}

/// `.git` ファイル（submodule / worktree）から `gitdir: <path>` を読み取り正規化する。
fn resolve_gitdir_file(dot_git_file: &Path, repo_root: &Path) -> Option<PathBuf> {
    let content = fs::read_to_string(dot_git_file).ok()?;
    for line in content.lines() {
        let trimmed = line.strip_prefix('\u{feff}').unwrap_or(line).trim();
        if let Some(rest) = trimmed.strip_prefix("gitdir:") {
            let raw_path = rest.trim();
            if raw_path.is_empty() {
                return None;
            }
            let p = Path::new(raw_path);
            let joined = if p.is_absolute() {
                p.to_path_buf()
            } else {
                repo_root.join(p)
            };
            let resolved = normalize_path(&joined);
            if !resolved.is_dir() {
                return None;
            }
            return Some(resolved);
        }
    }
    None
}

/// worktree 等の場合に `commondir` ファイルを解決する。存在しなければ `git_dir` 自身を返す。
fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let commondir_file = git_dir.join("commondir");
    if let Ok(content) = fs::read_to_string(&commondir_file) {
        let raw = content.trim();
        if !raw.is_empty() {
            let p = Path::new(raw);
            let joined = if p.is_absolute() {
                p.to_path_buf()
            } else {
                git_dir.join(p)
            };
            return normalize_path(&joined);
        }
    }
    git_dir.to_path_buf()
}

/// OS非依存で `.` と `..` を正規化する（`canonicalize` による `\\?\` プレフィックス付与を避けるため）。
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => match result.components().next_back() {
                Some(Component::Normal(_)) => {
                    result.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => result.push(comp),
            },
            other => result.push(other),
        }
    }
    result
}

/// 特殊状態ファイル（MERGE_HEAD等）の存在を高速に判定する。
fn detect_warning(git_dir: &Path) -> Option<RepoWarning> {
    if git_dir.join("MERGE_HEAD").exists() {
        return Some(RepoWarning::Merging);
    }
    if git_dir.join("CHERRY_PICK_HEAD").exists() {
        return Some(RepoWarning::CherryPicking);
    }
    if git_dir.join("REVERT_HEAD").exists() {
        return Some(RepoWarning::Reverting);
    }
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        return Some(RepoWarning::Rebasing);
    }
    None
}

/// `<git_dir>/HEAD` をパースして現在のブランチ名、タグ名、またはショートハッシュを返す。
fn resolve_head_label(git_dir: &Path, common_dir: &Path) -> String {
    let head_path = git_dir.join("HEAD");
    let content = match fs::read_to_string(&head_path) {
        Ok(c) => c,
        Err(_) => return "HEAD".to_string(),
    };
    let trimmed = content.trim();

    if let Some(ref_target) = trimmed.strip_prefix("ref:") {
        let ref_name = ref_target.trim();
        if let Some(branch) = ref_name.strip_prefix("refs/heads/") {
            return branch.to_string();
        }
        if let Some(tag) = ref_name.strip_prefix("refs/tags/") {
            return tag.to_string();
        }
        return ref_name.to_string();
    }

    let hash = trimmed;
    if hash.is_empty() {
        return "HEAD".to_string();
    }

    if let Some(tag) = find_loose_tag(&git_dir.join("refs").join("tags"), hash) {
        return tag;
    }
    if common_dir != git_dir
        && let Some(tag) = find_loose_tag(&common_dir.join("refs").join("tags"), hash)
    {
        return tag;
    }

    if let Some(tag) = find_packed_tag(&git_dir.join("packed-refs"), hash) {
        return tag;
    }
    if common_dir != git_dir
        && let Some(tag) = find_packed_tag(&common_dir.join("packed-refs"), hash)
    {
        return tag;
    }

    hash.chars().take(7).collect()
}

/// `refs/tags` の再帰走査における最大ディレクトリ階層数。
const MAX_TAG_SEARCH_DEPTH: usize = 16;

/// `refs/tags` の走査における最大エントリ数。
const MAX_TAG_SEARCH_ENTRIES: usize = 2000;

/// `refs/tags` ディレクトリ配下から、指定されたコミットハッシュを指すルーズタグ名を検索します。
fn find_loose_tag(tags_dir: &Path, target_hash: &str) -> Option<String> {
    if !tags_dir.is_dir() {
        return None;
    }
    let mut remaining_entries = MAX_TAG_SEARCH_ENTRIES;
    find_loose_tag_recursive(tags_dir, tags_dir, target_hash, 0, &mut remaining_entries)
}

/// `refs/tags` 配下を再帰的に走査し、`target_hash` に一致するタグ名（`v1/0` 等を含む）を返します。
fn find_loose_tag_recursive(
    base_dir: &Path,
    current_dir: &Path,
    target_hash: &str,
    depth: usize,
    remaining_entries: &mut usize,
) -> Option<String> {
    if depth > MAX_TAG_SEARCH_DEPTH || *remaining_entries == 0 {
        return None;
    }
    let entries = fs::read_dir(current_dir).ok()?;
    for entry in entries.flatten() {
        if *remaining_entries == 0 {
            return None;
        }
        *remaining_entries -= 1;

        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            if let Some(found) =
                find_loose_tag_recursive(base_dir, &path, target_hash, depth + 1, remaining_entries)
            {
                return Some(found);
            }
        } else if file_type.is_file()
            && let Ok(content) = fs::read_to_string(&path)
            && content.trim() == target_hash
        {
            // `base_dir` からの相対パスを `/` 区切りで結合してタグ名とする
            if let Ok(rel) = path.strip_prefix(base_dir) {
                let tag_name = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                return Some(tag_name);
            }
        }
    }
    None
}

/// `packed-refs` の逐次走査における最大行数（Explorer 応答性保護）。
const MAX_PACKED_REFS_LINES: usize = 20_000;

/// `packed-refs` の逐次走査における最大読み取りバイト数（Explorer 応答性保護）。
const MAX_PACKED_REFS_BYTES: u64 = 4 * 1024 * 1024;

/// `packed-refs` ファイルから、指定されたコミットハッシュを指すタグ名（軽量タグおよび注釈付きタグ）を検索します。
fn find_packed_tag(packed_refs_path: &Path, target_hash: &str) -> Option<String> {
    let file = fs::File::open(packed_refs_path).ok()?;
    let mut reader = BufReader::new(file);
    let mut buf = Vec::new();
    let mut lines_read = 0usize;
    let mut bytes_read = 0u64;
    let mut last_tag_name: Option<String> = None;
    let mut last_tag_hash: Option<String> = None;

    while lines_read < MAX_PACKED_REFS_LINES && bytes_read < MAX_PACKED_REFS_BYTES {
        buf.clear();
        let n = match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        lines_read += 1;
        bytes_read = bytes_read.saturating_add(n as u64);

        let line = String::from_utf8_lossy(&buf);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // `^<hash>` 行は直前の注釈付きタグが指す実際のコミットハッシュ
        if let Some(peeled) = trimmed.strip_prefix('^') {
            if peeled == target_hash
                && let Some(tag) = last_tag_name.take()
            {
                return Some(tag);
            }
            last_tag_name = None;
            last_tag_hash = None;
            continue;
        }

        if let (Some(tag), Some(hash)) = (last_tag_name.take(), last_tag_hash.take())
            && hash == target_hash
        {
            return Some(tag);
        }

        if let Some((hash, ref_name)) = trimmed.split_once(' ')
            && let Some(tag_name) = ref_name.strip_prefix("refs/tags/")
        {
            if hash == target_hash {
                return Some(tag_name.to_string());
            }
            last_tag_name = Some(tag_name.to_string());
            last_tag_hash = Some(hash.to_string());
        }
    }

    if let (Some(tag), Some(hash)) = (last_tag_name, last_tag_hash)
        && hash == target_hash
    {
        return Some(tag);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "crustgit_shell_test_{}_{}_{}",
                prefix,
                std::process::id(),
                id
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn test_not_git() {
        let tmp = TempDir::new("not_git");
        let file = tmp.path.join("hello.txt");
        fs::write(&file, "hi").unwrap();

        assert_eq!(inspect_path(&tmp.path, true), RepoState::NotGit);
        assert_eq!(inspect_path(&file, false), RepoState::NotGit);
    }

    #[test]
    fn test_standard_git_branch_and_subfolder() {
        let tmp = TempDir::new("std_branch");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/feature/login\n").unwrap();

        let sub = tmp.path.join("src").join("ui");
        fs::create_dir_all(&sub).unwrap();
        let file = sub.join("main.rs");
        fs::write(&file, "").unwrap();

        let state = inspect_path(&file, false);
        assert_eq!(
            state,
            RepoState::Git {
                repo_root: tmp.path.clone(),
                git_dir: git_dir.clone(),
                head_label: "feature/login".to_string(),
                warning: None,
            }
        );
    }

    #[test]
    fn test_detached_head_loose_tag_and_short_hash() {
        let tmp = TempDir::new("detached_tag");
        let git_dir = tmp.path.join(".git");
        let tags_dir = git_dir.join("refs").join("tags");
        fs::create_dir_all(&tags_dir).unwrap();

        let hash = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
        fs::write(git_dir.join("HEAD"), format!("{hash}\n")).unwrap();

        match inspect_path(&tmp.path, true) {
            RepoState::Git { head_label, .. } => assert_eq!(head_label, "a1b2c3d"),
            other => panic!("unexpected: {other:?}"),
        }

        let release_dir = tags_dir.join("release");
        fs::create_dir_all(&release_dir).unwrap();
        fs::write(release_dir.join("v1.2.0"), format!("{hash}\n")).unwrap();

        match inspect_path(&tmp.path, true) {
            RepoState::Git { head_label, .. } => assert_eq!(head_label, "release/v1.2.0"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn test_detached_head_packed_refs_annotated_tag() {
        let tmp = TempDir::new("packed_tag");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();

        let commit_hash = "1111111222222233333334444444555555566666";
        let tag_obj_hash = "aaaaaaaabbbbbbbbccccccccddddddddeeeeeeee";
        fs::write(git_dir.join("HEAD"), format!("{commit_hash}\n")).unwrap();
        fs::write(
            git_dir.join("packed-refs"),
            format!(
                "# pack-refs with: peeled:fully-peeled sorted\n\
                 {tag_obj_hash} refs/tags/v2.0.0\n\
                 ^{commit_hash}\n"
            ),
        )
        .unwrap();

        match inspect_path(&tmp.path, true) {
            RepoState::Git { head_label, .. } => assert_eq!(head_label, "v2.0.0"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn test_worktree_gitdir_file_and_commondir() {
        let tmp = TempDir::new("worktree");
        let main_git = tmp.path.join("main-repo").join(".git");
        let wt_git = main_git.join("worktrees").join("wt1");
        fs::create_dir_all(&wt_git).unwrap();

        let wt_dir = tmp.path.join("wt1");
        fs::create_dir_all(&wt_dir).unwrap();
        fs::write(
            wt_dir.join(".git"),
            "gitdir: ../main-repo/.git/worktrees/wt1\n",
        )
        .unwrap();
        fs::write(wt_git.join("commondir"), "../..\n").unwrap();

        let commit_hash = "deadbeef1234567890abcdef1234567890abcdef";
        fs::write(wt_git.join("HEAD"), format!("{commit_hash}\n")).unwrap();
        let tags_dir = main_git.join("refs").join("tags");
        fs::create_dir_all(&tags_dir).unwrap();
        fs::write(tags_dir.join("v0.9.0"), format!("{commit_hash}\n")).unwrap();

        match inspect_path(&wt_dir, true) {
            RepoState::Git {
                repo_root,
                git_dir,
                head_label,
                warning,
            } => {
                assert_eq!(repo_root, wt_dir);
                assert_eq!(git_dir, wt_git);
                assert_eq!(head_label, "v0.9.0");
                assert_eq!(warning, None);
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn test_warning_detection() {
        let tmp = TempDir::new("warnings");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();

        fs::write(git_dir.join("MERGE_HEAD"), "abc").unwrap();
        match inspect_path(&tmp.path, true) {
            RepoState::Git { warning, .. } => assert_eq!(warning, Some(RepoWarning::Merging)),
            _ => panic!("expected git"),
        }
        fs::remove_file(git_dir.join("MERGE_HEAD")).unwrap();

        fs::write(git_dir.join("CHERRY_PICK_HEAD"), "abc").unwrap();
        match inspect_path(&tmp.path, true) {
            RepoState::Git { warning, .. } => {
                assert_eq!(warning, Some(RepoWarning::CherryPicking))
            }
            _ => panic!("expected git"),
        }
        fs::remove_file(git_dir.join("CHERRY_PICK_HEAD")).unwrap();

        fs::write(git_dir.join("REVERT_HEAD"), "abc").unwrap();
        match inspect_path(&tmp.path, true) {
            RepoState::Git { warning, .. } => assert_eq!(warning, Some(RepoWarning::Reverting)),
            _ => panic!("expected git"),
        }
        fs::remove_file(git_dir.join("REVERT_HEAD")).unwrap();

        fs::create_dir_all(git_dir.join("rebase-merge")).unwrap();
        match inspect_path(&tmp.path, true) {
            RepoState::Git { warning, .. } => assert_eq!(warning, Some(RepoWarning::Rebasing)),
            _ => panic!("expected git"),
        }
    }

    #[test]
    fn test_detached_head_multibyte_utf8_no_panic() {
        let tmp = TempDir::new("multibyte_head");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();

        // 7バイト目付近がマルチバイト文字の境界になる不正な HEAD 内容
        fs::write(git_dir.join("HEAD"), "あいうえおかきくけこ\n").unwrap();

        match inspect_path(&tmp.path, true) {
            RepoState::Git { head_label, .. } => assert_eq!(head_label, "あいうえおかき"),
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn test_find_loose_tag_depth_limit() {
        let tmp = TempDir::new("tag_depth_limit");
        let tags_dir = tmp.path.join("tags");
        let mut deep_dir = tags_dir.clone();
        for i in 0..=MAX_TAG_SEARCH_DEPTH {
            deep_dir = deep_dir.join(format!("d{i}"));
        }
        fs::create_dir_all(&deep_dir).unwrap();

        let target_hash = "deadbeef00000000000000000000000000000001";
        fs::write(deep_dir.join("too-deep"), format!("{target_hash}\n")).unwrap();
        assert_eq!(find_loose_tag(&tags_dir, target_hash), None);

        let mut ok_dir = tags_dir.clone();
        for i in 0..MAX_TAG_SEARCH_DEPTH {
            ok_dir = ok_dir.join(format!("d{i}"));
        }
        fs::write(ok_dir.join("within-limit"), format!("{target_hash}\n")).unwrap();
        assert!(find_loose_tag(&tags_dir, target_hash).is_some());
    }

    #[test]
    fn test_find_loose_tag_entry_limit() {
        let tmp = TempDir::new("tag_entry_limit");
        let tags_dir = tmp.path.join("tags");
        fs::create_dir_all(&tags_dir).unwrap();

        let target_hash = "cafebabe00000000000000000000000000000002";
        for i in 0..10 {
            fs::write(
                tags_dir.join(format!("tag-{i:02}")),
                "0000000000000000000000000000000000000000\n",
            )
            .unwrap();
        }

        let mut remaining = 5;
        assert_eq!(
            find_loose_tag_recursive(&tags_dir, &tags_dir, target_hash, 0, &mut remaining),
            None
        );
        assert_eq!(remaining, 0);

        // 残り 0 の状態で一致するタグがあっても即座に None を返すこと
        fs::write(tags_dir.join("target"), format!("{target_hash}\n")).unwrap();
        let mut remaining = 0;
        assert_eq!(
            find_loose_tag_recursive(&tags_dir, &tags_dir, target_hash, 0, &mut remaining),
            None
        );
        assert_eq!(remaining, 0);
    }

    #[test]
    fn test_find_packed_tag_line_limit() {
        use std::io::Write;
        let tmp = TempDir::new("packed_tag_limit");
        let packed_path = tmp.path.join("packed-refs");
        let target_hash = "deadbeef00000000000000000000000000000099";

        // 上限を超える位置にあるタグは検出されないこと
        {
            let mut file = fs::File::create(&packed_path).unwrap();
            for i in 0..MAX_PACKED_REFS_LINES {
                writeln!(
                    file,
                    "0000000000000000000000000000000000000000 refs/tags/dummy-{i}"
                )
                .unwrap();
            }
            writeln!(file, "{target_hash} refs/tags/beyond-limit").unwrap();
        }
        assert_eq!(find_packed_tag(&packed_path, target_hash), None);

        // 上限内の位置にあるタグは検出されること
        {
            let mut file = fs::File::create(&packed_path).unwrap();
            for i in 0..10 {
                writeln!(
                    file,
                    "0000000000000000000000000000000000000000 refs/tags/dummy-{i}"
                )
                .unwrap();
            }
            writeln!(file, "{target_hash} refs/tags/within-limit").unwrap();
        }
        assert_eq!(
            find_packed_tag(&packed_path, target_hash),
            Some("within-limit".to_string())
        );
    }

    #[test]
    fn test_find_packed_tag_non_utf8_line() {
        let tmp = TempDir::new("packed_tag_non_utf8");
        let packed_path = tmp.path.join("packed-refs");
        let target_hash = "1234567890abcdef1234567890abcdef12345678";

        let mut content = Vec::new();
        content.extend_from_slice(b"# pack-refs with: peeled:fully-peeled sorted\n");
        content.extend_from_slice(
            b"0000000000000000000000000000000000000000 refs/tags/bad-\xff\xfe\n",
        );
        content.extend_from_slice(format!("{target_hash} refs/tags/after-non-utf8\n").as_bytes());
        fs::write(&packed_path, content).unwrap();

        assert_eq!(
            find_packed_tag(&packed_path, target_hash),
            Some("after-non-utf8".to_string())
        );
    }

    #[test]
    fn test_broken_gitdir_file_returns_not_git() {
        let tmp = TempDir::new("broken_gitdir");
        let repo_dir = tmp.path.join("repo");
        fs::create_dir_all(&repo_dir).unwrap();
        fs::write(repo_dir.join(".git"), "gitdir: ../missing-git-dir\n").unwrap();

        assert_eq!(inspect_path(&repo_dir, true), RepoState::NotGit);
    }

    #[test]
    fn test_gitdir_file_with_utf8_bom() {
        let tmp = TempDir::new("bom_gitdir");
        let actual_git = tmp.path.join("actual.git");
        fs::create_dir_all(&actual_git).unwrap();
        fs::write(actual_git.join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let repo_dir = tmp.path.join("repo");
        fs::create_dir_all(&repo_dir).unwrap();
        fs::write(repo_dir.join(".git"), "\u{feff}gitdir: ../actual.git\n").unwrap();

        assert_eq!(
            inspect_path(&repo_dir, true),
            RepoState::Git {
                repo_root: repo_dir,
                git_dir: actual_git,
                head_label: "main".to_string(),
                warning: None,
            }
        );
    }

    #[test]
    fn test_normalize_path_parent_dir_handling() {
        assert_eq!(
            normalize_path(Path::new("../../foo/bar")),
            PathBuf::from("../../foo/bar")
        );
        assert_eq!(
            normalize_path(Path::new("a/../../b")),
            PathBuf::from("../b")
        );
        assert_eq!(
            normalize_path(Path::new("a/b/../c/./d")),
            PathBuf::from("a/c/d")
        );
        assert_eq!(normalize_path(Path::new("/a/../../b")), PathBuf::from("/b"));
    }
}
