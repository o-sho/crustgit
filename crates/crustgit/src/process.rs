//! 自バイナリのサブプロセス起動および OS ファイラ起動の共通ユーティリティ。

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};

use crate::git::command::strip_unc_prefix;
use crate::logger;

/// Windows でコンソールウィンドウを表示しないプロセス作成フラグ (`CREATE_NO_WINDOW`)。
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 自身の実行バイナリを起動するための `Command` を構築します。
///
/// - `std::env::current_exe()` を解決します。
/// - 親プロセスから継承した `CRUSTGIT_ASKPASS` を必ず除去します。
/// - Windows では `CREATE_NO_WINDOW` (`0x08000000`) を適用します。
/// - `working_dir` 指定時は `strip_unc_prefix` を適用した `current_dir` を設定します。
fn build_self_command<I, S>(args: I, working_dir: Option<&Path>) -> Result<Command, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let exe = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.env_remove("CRUSTGIT_ASKPASS");
    if let Some(dir) = working_dir {
        cmd.current_dir(strip_unc_prefix(dir));
    }
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(cmd)
}

/// 自身の実行バイナリを非ブロッキング（デタッチ）で起動する共通ヘルパー。
fn spawn_self_detached_inner<I, S>(
    args: I,
    working_dir: Option<&Path>,
    null_stdio: bool,
) -> Result<(), String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args_vec: Vec<std::ffi::OsString> = args
        .into_iter()
        .map(|a| a.as_ref().to_os_string())
        .collect();
    let mut cmd = build_self_command(&args_vec, working_dir).inspect_err(|msg| {
        logger::log_line("ERROR", msg);
    })?;
    if null_stdio {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    }
    cmd.spawn().map(|_| ()).map_err(|e| {
        let msg = format!("Failed to spawn sub-process ({args_vec:?}): {e}");
        logger::log_line("ERROR", &msg);
        msg
    })
}

/// 自身の実行バイナリを非ブロッキング（デタッチ）で起動します。
///
/// 解決・起動に失敗した場合は `logger::log_line("ERROR", ...)` に記録し、`Err` を返します。
/// 失敗時のエラーログには `args` がそのまま出力されるため、トークンやパスワード等の機密情報を
/// CLI 引数として渡さないでください。
pub fn spawn_self_detached<I, S>(args: I, working_dir: Option<&Path>) -> Result<(), String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    spawn_self_detached_inner(args, working_dir, false)
}

/// 自身の実行バイナリを `stdin`/`stdout`/`stderr` を `Stdio::null()` に設定し、
/// 非ブロッキング（デタッチ）で起動します。
///
/// 解決・起動に失敗した場合は `logger::log_line("ERROR", ...)` に記録し、`Err` を返します。
/// 失敗時のエラーログには `args` がそのまま出力されるため、トークンやパスワード等の機密情報を
/// CLI 引数として渡さないでください。
pub fn spawn_self_detached_null_stdio<I, S>(
    args: I,
    working_dir: Option<&Path>,
) -> Result<(), String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    spawn_self_detached_inner(args, working_dir, true)
}

/// 自身の実行バイナリを起動し、子プロセスの終了を待機して終了ステータスを返します。
///
/// 解決・起動・待機に失敗した場合は `logger::log_line("ERROR", ...)` に記録し、`Err` を返します。
/// 失敗時のエラーログには `args` がそのまま出力されるため、トークンやパスワード等の機密情報を
/// CLI 引数として渡さないでください。
pub fn spawn_self_and_wait<I, S>(args: I, working_dir: Option<&Path>) -> Result<ExitStatus, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let args_vec: Vec<std::ffi::OsString> = args
        .into_iter()
        .map(|a| a.as_ref().to_os_string())
        .collect();
    let mut cmd = build_self_command(&args_vec, working_dir).inspect_err(|msg| {
        logger::log_line("ERROR", msg);
    })?;
    let mut child = cmd.spawn().map_err(|e| {
        let msg = format!("Failed to spawn sub-process ({args_vec:?}): {e}");
        logger::log_line("ERROR", &msg);
        msg
    })?;
    child.wait().map_err(|e| {
        let msg = format!("Failed to wait for sub-process ({args_vec:?}): {e}");
        logger::log_line("ERROR", &msg);
        msg
    })
}

/// 指定されたパスを OS のファイラ（Windows: `explorer.exe` / 非 Windows: `xdg-open`）で開きます。
///
/// `select_file` が `true` の場合、Windows では `/select,<path>` でファイルを選択し、
/// 非 Windows では親ディレクトリを開きます。
pub fn open_in_explorer(path: &Path, select_file: bool) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let clean = strip_unc_prefix(path);
        let normalized = clean.to_string_lossy().replace('/', "\\");
        let Some(root) =
            std::env::var_os("SystemRoot").filter(|r| !r.is_empty() && Path::new(r).is_absolute())
        else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "SystemRoot environment variable is not set",
            ));
        };
        let explorer_path = Path::new(&root).join("explorer.exe");
        let mut cmd = Command::new(explorer_path);
        if select_file {
            cmd.arg(format!("/select,{normalized}"));
        } else {
            cmd.arg(normalized);
        }
        cmd.spawn()?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = if select_file {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        Command::new("xdg-open").arg(target).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_self_command_removes_askpass_and_sets_working_dir() {
        let tmp = std::env::temp_dir();
        let cmd = build_self_command(["--version"], Some(&tmp)).expect("should build command");
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(
            envs.iter()
                .any(|(k, v)| *k == OsStr::new("CRUSTGIT_ASKPASS") && v.is_none()),
            "CRUSTGIT_ASKPASS should be explicitly removed"
        );
        assert_eq!(
            cmd.get_current_dir(),
            Some(strip_unc_prefix(&tmp).as_path())
        );
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(args, vec![OsStr::new("--version")]);
    }
}
