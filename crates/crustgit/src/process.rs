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

/// Windows の `SHOpenFolderAndSelectItems` を使ってエクスプローラーでファイルを選択表示します。
///
/// 成功した場合は `true`、COM 初期化失敗・`pidl` 生成失敗・API エラーの場合は `false` を返します。
#[cfg(target_os = "windows")]
fn try_sh_open_folder_and_select_item(normalized: &OsStr) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

    // crustgit 本体に windows / windows-sys 依存を増やさずビルド時間と依存グラフを軽量に保つため、
    // シグネチャが不変の Win32 API のみを直接 FFI 宣言している。
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ILCreateFromPathW(psz_path: *const u16) -> *mut c_void;
        fn ILFindLastID(pidl: *const c_void) -> *const c_void;
        fn ILFree(pidl: *mut c_void);
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const c_void,
            cidl: u32,
            apidl: *const *const c_void,
            dw_flags: u32,
        ) -> i32;
    }

    let Some(parent) = Path::new(normalized)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
    else {
        return false;
    };

    let parent_wide: Vec<u16> = parent
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let file_wide: Vec<u16> = normalized.encode_wide().chain(std::iter::once(0)).collect();

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct PidlGuard(*mut c_void);
    impl Drop for PidlGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { ILFree(self.0) };
            }
        }
    }

    let co_hr = unsafe {
        CoInitializeEx(
            null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        )
    };
    let need_uninit = match co_hr {
        S_OK | S_FALSE => true,
        RPC_E_CHANGED_MODE => false,
        _ => return false,
    };
    let _com_guard = ComGuard(need_uninit);

    let parent_pidl = PidlGuard(unsafe { ILCreateFromPathW(parent_wide.as_ptr()) });
    if parent_pidl.0.is_null() {
        return false;
    }
    let file_pidl = PidlGuard(unsafe { ILCreateFromPathW(file_wide.as_ptr()) });
    if file_pidl.0.is_null() {
        return false;
    }

    let child_pidl = unsafe { ILFindLastID(file_pidl.0) };
    if child_pidl.is_null() {
        return false;
    }

    let items = [child_pidl];
    let hr = unsafe { SHOpenFolderAndSelectItems(parent_pidl.0, 1, items.as_ptr(), 0) };
    hr >= 0
}

#[cfg(target_os = "windows")]
fn spawn_explorer_exe(normalized: &OsStr, select_file: bool) -> std::io::Result<()> {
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
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(normalized);
        cmd.arg(arg);
    } else {
        cmd.arg(normalized);
    }
    cmd.spawn()?;
    Ok(())
}

/// 指定されたパスを OS のファイラ（Windows: Shell API / `explorer.exe` / 非 Windows: `xdg-open`）で開きます。
///
/// `select_file` が `true` の場合、Windows では GUI スレッドのブロックや COM 干渉を避けるため別スレッドで
/// `SHOpenFolderAndSelectItems` によるファイル選択表示を試み、失敗した場合は `/select,<path>` 付きの
/// `explorer.exe` 起動へフォールバックします。
/// 非 Windows では親ディレクトリを開きます。
pub fn open_in_explorer(path: &Path, select_file: bool) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        let clean = strip_unc_prefix(path);
        let wide: Vec<u16> = clean
            .as_os_str()
            .encode_wide()
            .map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c })
            .collect();
        let normalized = std::ffi::OsString::from_wide(&wide);
        if select_file {
            std::thread::spawn(move || {
                if !try_sh_open_folder_and_select_item(&normalized)
                    && let Err(e) = spawn_explorer_exe(&normalized, true)
                {
                    crate::logger::log_line(
                        "ERROR",
                        &format!(
                            "Failed to open explorer for {}: {e}",
                            normalized.to_string_lossy()
                        ),
                    );
                }
            });
            return Ok(());
        }
        spawn_explorer_exe(&normalized, false)?;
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
