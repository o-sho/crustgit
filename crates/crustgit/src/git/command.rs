//! Git 実行ファイル解決および `std::process::Command` 生成・環境変数制御モジュール。

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(target_os = "windows")]
const GIT_EXE_NAME: &str = "git.exe";
#[cfg(not(target_os = "windows"))]
const GIT_EXE_NAME: &str = "git";

static GIT_EXECUTABLE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Windows 標準インストール先や OS 既定パスから `git` 実行ファイルの候補パス一覧を生成します。
fn default_git_install_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(pf) = std::env::var_os(env_key) {
                let base = PathBuf::from(pf);
                candidates.push(base.join(r"Git\cmd\git.exe"));
                candidates.push(base.join(r"Git\bin\git.exe"));
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(local);
            candidates.push(base.join(r"Programs\Git\cmd\git.exe"));
            candidates.push(base.join(r"Programs\Git\bin\git.exe"));
        }
        candidates
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            PathBuf::from("/usr/bin/git"),
            PathBuf::from("/usr/local/bin/git"),
        ]
    }
}

/// 指定した `PATH` 文字列と標準インストール先候補から、安全な `git` 実行ファイルの絶対パスを解決します。
///
/// Binary Planting / Untrusted Search Path 対策として、`PATH` 内の空要素・`.`・`..`・相対パスは除外します。
fn resolve_git_executable_from(
    path_var: Option<&std::ffi::OsStr>,
    standard_candidates: &[PathBuf],
    exe_name: &str,
) -> Option<PathBuf> {
    if let Some(pv) = path_var {
        for dir in std::env::split_paths(pv) {
            if dir.as_os_str().is_empty() || !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    for candidate in standard_candidates {
        if candidate.is_absolute() && candidate.is_file() {
            return Some(candidate.clone());
        }
    }

    None
}

/// 正規の `git` 実行ファイル絶対パスを解決してキャッシュし、参照を返します。
///
/// 初回呼び出し時に `PATH`（`.` や相対パスを除外）および標準インストール先から探索し、
/// 以降の呼び出しでは起動中のカレントディレクトリ変更に影響されない固定パスを返します。
pub fn resolve_git_executable() -> Option<&'static Path> {
    GIT_EXECUTABLE
        .get_or_init(|| {
            let path_var = std::env::var_os("PATH");
            let std_candidates = default_git_install_candidates();
            resolve_git_executable_from(path_var.as_deref(), &std_candidates, GIT_EXE_NAME)
        })
        .as_deref()
}

/// 解決済みの `git` 実行ファイル絶対パスで `Command` を生成します（Windows では `CREATE_NO_WINDOW` 付与）。
///
/// 解決に失敗した場合でも `"git"` へのフォールバック（カレントディレクトリや未検証パスの探索）は行いません。
pub fn new_bare_git_command() -> Command {
    let program = resolve_git_executable()
        .map(|p| p.as_os_str())
        .unwrap_or_default();
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// `\\?\` および `\\?\UNC\` プレフィックスを正規化したパスを返します（MSYS2ベースのGitが解釈できないため）。
pub fn strip_unc_prefix(path: &Path) -> std::path::PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// 指定した作業ディレクトリで構成済みの Git コマンドを生成します。
pub fn new_git_command(working_dir: &Path, force_color: bool) -> Command {
    let clean_dir = strip_unc_prefix(working_dir);
    let mut cmd = new_bare_git_command();
    cmd.current_dir(&clean_dir);
    cmd.arg("-c").arg("core.quotepath=false");
    if force_color {
        cmd.arg("-c").arg("color.ui=always");
    } else {
        cmd.arg("-c").arg("color.ui=false");
    }
    apply_common_git_env(&mut cmd);
    cmd
}

/// 共通の Git 環境変数（`CREATE_NO_WINDOW`, `LC_ALL=C.UTF-8`, `GIT_TERMINAL_PROMPT=0`）を適用します。
///
/// 最小権限の原則に基づき、通常コマンドには Askpass 関連環境変数を付与しません。
/// 親プロセスから継承された `CRUSTGIT_ASKPASS` による誤起動を防ぐため明示的に除去します。
pub fn apply_common_git_env(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd.env("LC_ALL", "C.UTF-8");
    cmd.env("GIT_EDITOR", ":");
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env_remove("CRUSTGIT_ASKPASS");
}

/// 認証プロンプトを自アプリの Askpass ダイアログへ委譲するための環境変数を適用します。
///
/// `Clone`, `Fetch`, `Pull`, `Push`, `DeleteRemoteBranch`, `SubmoduleUpdate`, `SparseCheckout` 等、
/// リモート通信に伴い認証が必要となり得るコマンドにのみ使用します。
pub fn apply_askpass_git_env(cmd: &mut Command) {
    cmd.env("SSH_ASKPASS_REQUIRE", "force");
    cmd.env("CRUSTGIT_ASKPASS", "1");

    if let Ok(exe) = std::env::current_exe() {
        cmd.env("GIT_ASKPASS", &exe);
        cmd.env("SSH_ASKPASS", &exe);
    }
}

/// 親プロセス環境から継承した Askpass 関連環境変数をすべて除去し、サイレント実行（`GIT_TERMINAL_PROMPT=0`）を強制します。
pub fn suppress_askpass_git_env(cmd: &mut Command) {
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.env_remove("GIT_ASKPASS");
    cmd.env_remove("SSH_ASKPASS");
    cmd.env_remove("SSH_ASKPASS_REQUIRE");
    cmd.env_remove("CRUSTGIT_ASKPASS");
}

/// 指定した作業ディレクトリで構成済みの Git コマンド（Askpass 認証委譲付き）を生成します。
pub fn new_git_command_with_askpass(working_dir: &Path, force_color: bool) -> Command {
    let mut cmd = new_git_command(working_dir, force_color);
    apply_askpass_git_env(&mut cmd);
    cmd
}

/// コマンドライン長上限（Windows 32KB）を回避するための 1 チャンクあたりの最大パス文字数合計。
const GIT_CMD_MAX_PATH_BYTES: usize = 8192;

/// `prefix`（例: `["add", "--"]`）と `paths` から、安全な引数長ごとに分割した Git コマンド列を構築します。
pub fn build_chunked_git_commands(prefix: &[&str], paths: &[String]) -> Vec<Vec<String>> {
    if paths.is_empty() {
        return Vec::new();
    }
    let mut cmds = Vec::new();
    let mut current: Vec<String> = prefix.iter().map(|s| (*s).to_string()).collect();
    let mut current_bytes = 0usize;
    let prefix_len = prefix.len();

    for p in paths {
        let p_bytes = p.len() + 1;
        if current.len() > prefix_len && current_bytes + p_bytes > GIT_CMD_MAX_PATH_BYTES {
            cmds.push(current);
            current = prefix.iter().map(|s| (*s).to_string()).collect();
            current_bytes = 0;
        }
        current_bytes += p_bytes;
        current.push(p.clone());
    }
    if current.len() > prefix_len {
        cmds.push(current);
    }
    cmds
}

/// `git --version` を実行してシステム Git のバージョン文字列を取得します。
pub fn get_git_version() -> String {
    let Some(git_exe) = resolve_git_executable() else {
        return "git not found (git executable not found in trusted paths)".to_string();
    };
    let mut cmd = Command::new(git_exe);
    cmd.arg("--version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Ok(out) => format!(
            "git error ({}): {}",
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("git not found ({e})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_git_executable_skips_dot_and_relative_paths() {
        let base = crate::test_support::TestTempDir::new("crustgit_test_git_resolve");
        let rel_dir = base.join("rel_fake");
        let safe_dir = base.join("safe_bin");
        let fallback_dir = base.join("fallback_bin");
        std::fs::create_dir_all(&rel_dir).unwrap();
        std::fs::create_dir_all(&safe_dir).unwrap();
        std::fs::create_dir_all(&fallback_dir).unwrap();

        let exe_name = "fake_git_test";
        let fake_in_rel = rel_dir.join(exe_name);
        let safe_exe = safe_dir.join(exe_name);
        let fallback_exe = fallback_dir.join(exe_name);
        std::fs::write(&fake_in_rel, b"").unwrap();
        std::fs::write(&safe_exe, b"").unwrap();
        std::fs::write(&fallback_exe, b"").unwrap();

        // `.` や相対パスが PATH 先頭にあってもスキップされ、安全な絶対パスが選択されること
        let path_entries = [
            PathBuf::from("."),
            PathBuf::from(""),
            PathBuf::from("rel_fake"),
            safe_dir.clone(),
        ];
        let joined_path = std::env::join_paths(path_entries).unwrap();
        let resolved = resolve_git_executable_from(
            Some(joined_path.as_os_str()),
            std::slice::from_ref(&fallback_exe),
            exe_name,
        );
        assert_eq!(resolved.as_deref(), Some(safe_exe.as_path()));

        // PATH に存在しない場合は標準インストール先候補へフォールバックすること
        let empty_dir = base.join("empty_bin");
        std::fs::create_dir_all(&empty_dir).unwrap();
        let only_empty = std::env::join_paths([PathBuf::from("."), empty_dir]).unwrap();
        let resolved_fallback = resolve_git_executable_from(
            Some(only_empty.as_os_str()),
            std::slice::from_ref(&fallback_exe),
            exe_name,
        );
        assert_eq!(resolved_fallback.as_deref(), Some(fallback_exe.as_path()));

        // どこにも存在しない場合は None を返すこと（"." フォールバックしない）
        let missing = resolve_git_executable_from(
            Some(std::ffi::OsStr::new(".")),
            &[base.join("nonexistent_git")],
            exe_name,
        );
        assert_eq!(missing, None);
    }

    #[test]
    fn test_resolve_git_executable_returns_absolute_path_and_version() {
        let exe = resolve_git_executable().expect("git executable should be resolved");
        assert!(exe.is_absolute());
        let ver = get_git_version();
        assert!(ver.starts_with("git version "), "unexpected version: {ver}");
    }

    #[test]
    fn test_git_command_askpass_env_scoping() {
        use std::collections::HashMap;
        use std::ffi::OsStr;

        let collect_envs = |cmd: &Command| -> HashMap<String, Option<String>> {
            cmd.get_envs()
                .map(|(k, v)| {
                    (
                        k.to_string_lossy().into_owned(),
                        v.map(|val| val.to_string_lossy().into_owned()),
                    )
                })
                .collect()
        };

        // 通常コマンド: GIT_TERMINAL_PROMPT=0 のみ設定し、Askpass 系環境変数は付与しない
        let normal_cmd = new_git_command(Path::new("."), false);
        let normal_envs = collect_envs(&normal_cmd);
        assert_eq!(
            normal_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        assert_eq!(
            normal_envs.get("LC_ALL"),
            Some(&Some("C.UTF-8".to_string()))
        );
        assert_eq!(normal_envs.get("GIT_EDITOR"), Some(&Some(":".to_string())));
        assert_eq!(normal_envs.get("CRUSTGIT_ASKPASS"), Some(&None));
        assert!(!normal_envs.contains_key("GIT_ASKPASS"));
        assert!(!normal_envs.contains_key("SSH_ASKPASS"));
        assert!(!normal_envs.contains_key("SSH_ASKPASS_REQUIRE"));

        // Askpass 付きコマンド: 必要な Askpass 関連環境変数がすべて付与される
        let mut askpass_cmd = new_git_command_with_askpass(Path::new("."), false);
        let askpass_envs = collect_envs(&askpass_cmd);
        assert_eq!(
            askpass_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        assert_eq!(
            askpass_envs.get("SSH_ASKPASS_REQUIRE"),
            Some(&Some("force".to_string()))
        );
        assert_eq!(
            askpass_envs.get("CRUSTGIT_ASKPASS"),
            Some(&Some("1".to_string()))
        );
        assert!(matches!(askpass_envs.get("GIT_ASKPASS"), Some(Some(_))));
        assert!(matches!(askpass_envs.get("SSH_ASKPASS"), Some(Some(_))));

        // サイレント実行抑止: Askpass 関連環境変数がすべて除去される
        suppress_askpass_git_env(&mut askpass_cmd);
        let suppressed_envs = collect_envs(&askpass_cmd);
        assert_eq!(
            suppressed_envs.get("GIT_TERMINAL_PROMPT"),
            Some(&Some("0".to_string()))
        );
        for key in [
            "GIT_ASKPASS",
            "SSH_ASKPASS",
            "SSH_ASKPASS_REQUIRE",
            "CRUSTGIT_ASKPASS",
        ] {
            assert_eq!(
                suppressed_envs.get(key),
                Some(&None),
                "{key} should be removed"
            );
        }
        let _ = OsStr::new("");
    }

    #[test]
    fn test_strip_unc_prefix() {
        assert_eq!(
            strip_unc_prefix(Path::new(r"\\?\C:\repo")),
            PathBuf::from(r"C:\repo")
        );
        assert_eq!(
            strip_unc_prefix(Path::new(r"\\?\UNC\server\share\repo")),
            PathBuf::from(r"\\server\share\repo")
        );
        assert_eq!(
            strip_unc_prefix(Path::new(r"\\server\share\repo")),
            PathBuf::from(r"\\server\share\repo")
        );
        assert_eq!(
            strip_unc_prefix(Path::new(r"C:\repo")),
            PathBuf::from(r"C:\repo")
        );
    }
}
