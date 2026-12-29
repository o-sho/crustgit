//! Changes 画面の外部ツール・Diff / Merge 起動およびエクスプローラー連携ヘルパー。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use iced::Task;

use crate::git::command::strip_unc_prefix;
use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::repo::GitRepo;
use crate::i18n::{TextKey, tr};
use crate::logger;
use crate::settings::{DiffMergeToolKind, detect_external_tools};

use super::data::{FileChange, is_file_binary};
use super::update::is_section_file_binary;
use super::{ActiveModal, ChangesApp, Message};

/// 指定パスをエクスプローラーで開きます（`select_file` が `true` の場合は `/select,` でファイルを選択）。
pub(super) fn open_in_explorer(path: &Path, select_file: bool) {
    if let Err(e) = crate::process::open_in_explorer(path, select_file) {
        logger::log_line(
            "ERROR",
            &format!("Failed to open explorer for {}: {e}", path.display()),
        );
    }
}

impl ChangesApp {
    /// 自身の実行ファイルを別サブコマンド（`logs`, `push`, `--internal-merge` 等）として起動します。
    pub(super) fn spawn_sub_exe(&self, args: &[&str]) {
        let _ = crate::process::spawn_self_detached(args, Some(&self.working_dir));
    }

    /// 対象ファイル（または Submodule）の Diff ビューを別プロセスで起動します。
    pub(super) fn launch_diff(&mut self, fc: &FileChange, is_staged: bool) {
        if fc.is_submodule {
            let (left_rev, right_rev, left_label, right_label) = if is_staged {
                let head = if !self.snapshot.branch.is_unborn {
                    "HEAD"
                } else {
                    EMPTY_TREE_HASH
                };
                (head, ":0", head, "Index (:0)")
            } else {
                (
                    ":0",
                    crate::views::WORKING_TREE_REV,
                    "Index (:0)",
                    "Working",
                )
            };
            crate::views::submodule_diff::spawn_submodule_diff(
                &crate::views::submodule_diff::SubmoduleDiffRequest {
                    working_dir: self.working_dir.clone(),
                    path: fc.path.clone(),
                    left_rev: left_rev.to_string(),
                    right_rev: right_rev.to_string(),
                    left_label: left_label.to_string(),
                    right_label: right_label.to_string(),
                },
            );
            return;
        }

        let req = build_diff_request(
            &self.working_dir,
            fc,
            is_staged,
            self.snapshot.branch.is_unborn,
        );

        match self.settings.tool_kind {
            DiffMergeToolKind::BuiltIn => {
                if is_section_file_binary(
                    &self.working_dir,
                    fc,
                    is_staged,
                    self.snapshot.branch.is_unborn,
                ) {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::BinaryFileSkipMessage).to_string(),
                    ));
                    return;
                }
                crate::views::diff_view::spawn_builtin_diff(&req);
            }
            DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
                let detected = detect_external_tools();
                if let Some(err) = crate::views::diff_view::launch_external_diff_with(
                    &req,
                    self.settings.tool_kind,
                    &detected,
                    self.lang(),
                ) {
                    self.active_modal = Some(ActiveModal::Error(err));
                }
            }
        }
    }

    /// 競合ファイルの Merge ビュー（内蔵または外部ツール）を起動します。
    pub(super) fn launch_merge(&mut self, rel_path: &str) -> Task<Message> {
        let full_path = self.working_dir.join(rel_path);
        if !fs::symlink_metadata(&full_path).is_ok_and(|m| !m.is_dir()) {
            self.active_modal = Some(ActiveModal::Error(
                tr(self.lang(), TextKey::MergeTargetFileNotFound).to_string(),
            ));
            return Task::none();
        }
        match self.settings.tool_kind {
            DiffMergeToolKind::BuiltIn => {
                if is_file_binary(&full_path) {
                    self.active_modal = Some(ActiveModal::Error(
                        tr(self.lang(), TextKey::BinaryFileSkipMessage).to_string(),
                    ));
                    return Task::none();
                }
                let wd = self.working_dir.to_string_lossy().to_string();
                self.spawn_sub_exe(&["--internal-merge", &wd, rel_path]);
                Task::none()
            }
            DiffMergeToolKind::VsCode | DiffMergeToolKind::WinMerge => {
                let detected = detect_external_tools();
                let exe = match self.settings.tool_kind {
                    DiffMergeToolKind::VsCode => match detected.vscode {
                        Some(p) => p,
                        None => {
                            self.active_modal = Some(ActiveModal::Error(
                                tr(self.lang(), TextKey::VsCodeNotDetected).to_string(),
                            ));
                            return Task::none();
                        }
                    },
                    DiffMergeToolKind::WinMerge => match detected.winmerge {
                        Some(p) => p,
                        None => {
                            self.active_modal = Some(ActiveModal::Error(
                                tr(self.lang(), TextKey::WinMergeNotDetected).to_string(),
                            ));
                            return Task::none();
                        }
                    },
                    DiffMergeToolKind::BuiltIn => return Task::none(),
                };
                let wd = self.working_dir.clone();
                let rel = rel_path.to_string();
                let tool_kind = self.settings.tool_kind;
                Task::perform(
                    async move { launch_external_merge(wd, rel, tool_kind, exe) },
                    Message::ExternalMergeFinished,
                )
            }
        }
    }
}

/// Staged / Unstaged ファイルから `DiffRequest` を構築します。
pub(super) fn build_diff_request(
    working_dir: &Path,
    fc: &FileChange,
    is_staged: bool,
    is_unborn: bool,
) -> crate::views::diff_view::DiffRequest {
    let (left_rev, left_label, right_rev, right_label) = if is_staged {
        if is_unborn {
            (EMPTY_TREE_HASH, "(Empty)", ":0", "Index (:0)")
        } else {
            ("HEAD", "HEAD", ":0", "Index (:0)")
        }
    } else if fc.is_untracked || fc.status_code == "??" {
        (
            EMPTY_TREE_HASH,
            "(Empty)",
            crate::views::diff_view::WORKING_TREE_REV,
            "Working (Untracked)",
        )
    } else {
        (
            ":0",
            "Index (:0)",
            crate::views::diff_view::WORKING_TREE_REV,
            "Working",
        )
    };

    crate::views::diff_view::DiffRequest {
        working_dir: working_dir.to_path_buf(),
        path: fc.path.clone(),
        old_path: fc.orig_path.clone(),
        left_rev: left_rev.to_string(),
        right_rev: right_rev.to_string(),
        left_label: left_label.to_string(),
        right_label: right_label.to_string(),
        remerge_diff: false,
    }
}

/// 外部マージツール（VS Code / WinMerge）向けの CLI 引数リストを構築します（`docs/architecture.md` 3.5節準拠）。
pub(super) fn build_external_merge_args(
    tool_kind: DiffMergeToolKind,
    local_path: &Path,
    base_path: &Path,
    remote_path: &Path,
    merged_path: &Path,
) -> Vec<std::ffi::OsString> {
    match tool_kind {
        DiffMergeToolKind::VsCode => vec![
            "--wait".into(),
            "--merge".into(),
            remote_path.as_os_str().to_os_string(),
            local_path.as_os_str().to_os_string(),
            base_path.as_os_str().to_os_string(),
            merged_path.as_os_str().to_os_string(),
        ],
        DiffMergeToolKind::WinMerge => vec![
            "/e".into(),
            "/u".into(),
            "/wl".into(),
            "/wm".into(),
            "/dl".into(),
            "Ours".into(),
            "/dm".into(),
            "Base".into(),
            "/dr".into(),
            "Theirs".into(),
            local_path.as_os_str().to_os_string(),
            base_path.as_os_str().to_os_string(),
            remote_path.as_os_str().to_os_string(),
            "/o".into(),
            merged_path.as_os_str().to_os_string(),
        ],
        DiffMergeToolKind::BuiltIn => Vec::new(),
    }
}

/// 3-way マージ用一時ファイル（Base/Ours/Theirs）を展開し外部マージツールを起動します。
fn launch_external_merge(
    working_dir: PathBuf,
    rel_path: String,
    tool_kind: DiffMergeToolKind,
    exe: PathBuf,
) -> Result<(), String> {
    let safe_rel = crate::temp_files::validate_safe_rel_path(&rel_path).map_err(|e| {
        let msg = format!("Rejected unsafe merge path: {e}");
        logger::log_line("ERROR", &msg);
        msg
    })?;

    let tmp_dir = crate::temp_files::merge_tmp_dir();
    let _ = fs::create_dir_all(&tmp_dir);
    crate::temp_files::cleanup_old_files_in_dir(
        &tmp_dir,
        std::time::Duration::from_secs(24 * 60 * 60),
    );

    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

    let merged_path = strip_unc_prefix(&working_dir).join(safe_rel);

    let base_bytes = fetch_stage_bytes(&working_dir, 1, &rel_path);
    let local_bytes = fetch_stage_bytes(&working_dir, 2, &rel_path);
    let remote_bytes = fetch_stage_bytes(&working_dir, 3, &rel_path);

    let (base_path, local_path, remote_path) = match write_external_merge_temp_files(
        &tmp_dir,
        &rel_path,
        pid,
        seq,
        &base_bytes,
        &local_bytes,
        &remote_bytes,
    ) {
        Ok(paths) => paths,
        Err(e) => {
            let msg = format!("Failed to write external merge temp files for {rel_path}: {e}");
            logger::log_line("ERROR", &msg);
            return Err(msg);
        }
    };

    let args = build_external_merge_args(
        tool_kind,
        &local_path,
        &base_path,
        &remote_path,
        &merged_path,
    );
    let mut cmd = Command::new(&exe);
    cmd.args(&args);
    if let Err(e) = cmd.spawn() {
        let msg = format!(
            "Failed to launch external merge tool ({}): {e}",
            exe.display()
        );
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    Ok(())
}

/// 指定ステージ番号（`1`=Base, `2`=Ours, `3`=Theirs）の Blob バイト列を `git cat-file -p` で取得します。
fn fetch_stage_bytes(working_dir: &Path, stage: u8, rel_path: &str) -> Vec<u8> {
    let spec = format!(":{stage}:{rel_path}");
    match GitRepo::new(working_dir)
        .command(false)
        .args(["cat-file", "-p", "--", &spec])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => out.stdout,
        _ => Vec::new(),
    }
}

/// 3-way マージ用の一時ファイル（Base/Ours/Theirs）を書き込み、失敗時は作成済みファイルをベストエフォートで削除します。
fn write_external_merge_temp_files(
    tmp_dir: &Path,
    rel_path: &str,
    pid: u32,
    seq: usize,
    base_bytes: &[u8],
    local_bytes: &[u8],
    remote_bytes: &[u8],
) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let mut created: Vec<PathBuf> = Vec::with_capacity(3);
    for (side, bytes) in [
        ("base", base_bytes),
        ("ours", local_bytes),
        ("theirs", remote_bytes),
    ] {
        match write_temp_merge_file_with_fallback(tmp_dir, rel_path, side, pid, seq, "merge", bytes)
        {
            Ok(path) => created.push(path),
            Err(e) => {
                for p in &created {
                    let _ = crate::temp_files::remove_file_force(p);
                }
                return Err(e);
            }
        }
    }
    let mut iter = created.into_iter();
    Ok((
        iter.next().expect("base temp path"),
        iter.next().expect("ours temp path"),
        iter.next().expect("theirs temp path"),
    ))
}

/// 外部 Merge 用の一時ファイルを書き込み、読み取り専用属性を付与します。
///
/// Primary パス（ファイル名先頭 + `MAX_PATH` 制限内）で失敗した場合は最短フォールバック名で1回リトライします。
fn write_temp_merge_file_with_fallback(
    tmp_dir: &Path,
    raw_rel_path: &str,
    side: &str,
    pid: u32,
    seq: usize,
    fallback_stem: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let primary = crate::temp_files::build_bounded_diff_temp_path(
        tmp_dir,
        raw_rel_path,
        side,
        pid,
        seq,
        fallback_stem,
    );
    let written = match fs::write(&primary, bytes) {
        Ok(()) => primary,
        Err(primary_err) => {
            logger::log_line(
                "WARN",
                &format!(
                    "Primary temp merge file write failed ({}): {primary_err}; retrying with fallback name",
                    primary.display()
                ),
            );
            let fallback = crate::temp_files::fallback_diff_temp_path(tmp_dir, side, pid, seq);
            fs::write(&fallback, bytes)
                .map(|()| fallback.clone())
                .map_err(|fallback_err| {
                    format!(
                        "Failed to write temp merge file ({}) and fallback ({}): {primary_err} / {fallback_err}",
                        primary.display(),
                        fallback.display()
                    )
                })?
        }
    };

    match fs::metadata(&written) {
        Ok(meta) => {
            let mut perms = meta.permissions();
            perms.set_readonly(true);
            if let Err(e) = fs::set_permissions(&written, perms) {
                logger::log_line(
                    "WARN",
                    &format!(
                        "Failed to set readonly on temp merge file ({}): {e}",
                        written.display()
                    ),
                );
            }
        }
        Err(e) => {
            logger::log_line(
                "WARN",
                &format!(
                    "Failed to read metadata for temp merge file ({}): {e}",
                    written.display()
                ),
            );
        }
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp_files::MAX_SAFE_TEMP_PATH_UNITS;
    use crate::test_support::TestTempDir;

    fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    #[test]
    fn test_write_external_merge_temp_files_respects_max_path_and_sets_readonly() {
        let dir = TestTempDir::new("crustgit_external_merge_bounded");
        let long_ascii = format!("src/{}.rs", "a".repeat(260));
        let (base, ours, theirs) = write_external_merge_temp_files(
            &dir,
            &long_ascii,
            12345,
            1,
            b"base",
            b"ours",
            b"theirs",
        )
        .unwrap();

        for (p, expected) in [
            (&base, b"base".as_slice()),
            (&ours, b"ours".as_slice()),
            (&theirs, b"theirs".as_slice()),
        ] {
            let units = utf16_len(&p.to_string_lossy());
            assert!(
                units <= MAX_SAFE_TEMP_PATH_UNITS,
                "expected <= {MAX_SAFE_TEMP_PATH_UNITS}, got {units}: {}",
                p.display()
            );
            assert_eq!(p.extension().and_then(|e| e.to_str()), Some("rs"));
            assert_eq!(fs::read(p).unwrap(), expected);
            assert!(fs::metadata(p).unwrap().permissions().readonly());
        }
    }

    #[test]
    fn test_write_external_merge_temp_files_japanese_long_name() {
        let dir = TestTempDir::new("crustgit_external_merge_jp");
        let long_jp = format!("フォルダ/{}.txt", "あ".repeat(200));
        let (base, ours, theirs) =
            write_external_merge_temp_files(&dir, &long_jp, 12345, 2, b"b", b"o", b"t").unwrap();

        for p in [&base, &ours, &theirs] {
            let units = utf16_len(&p.to_string_lossy());
            assert!(
                units <= MAX_SAFE_TEMP_PATH_UNITS,
                "expected <= {MAX_SAFE_TEMP_PATH_UNITS}, got {units}: {}",
                p.display()
            );
            assert!(
                matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("txt") | Some("tmp")
                ),
                "unexpected extension for {}",
                p.display()
            );
            assert!(fs::metadata(p).unwrap().permissions().readonly());
        }
    }
}
