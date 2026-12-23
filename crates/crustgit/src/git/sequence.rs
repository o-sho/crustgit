//! Git コマンド列の同期順次実行モジュール（非同期版 [`super::stream`] と対になる責務）。

use std::path::Path;
use std::process::Stdio;

use super::command::new_git_command;
use super::output::format_git_command_error;
use crate::logger;

/// Git コマンド列を同期的に順次実行し、最初に失敗したコマンドのエラーメッセージを返します。
pub fn run_git_sequence(working_dir: &Path, commands: &[Vec<String>]) -> Result<(), String> {
    for args in commands {
        logger::log_line("CHANGES_GIT", &format!("git {}", args.join(" ")));
        let output = new_git_command(working_dir, false)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| format!("Failed to run git: {e}"))?;
        if !output.status.success() {
            return Err(format_git_command_error(
                &output,
                &format!("git {}", args.join(" ")),
            ));
        }
    }
    Ok(())
}
