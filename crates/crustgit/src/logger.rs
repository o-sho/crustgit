//! ログ出力および排他制御ローテーションモジュール。
//!
//! アプリケーション全体の操作トリガー・結果・パニック情報を `crustgit.log` に記録します。
//! ログサイズ上限 (4MB) 超過時の自動ローテーションおよび複数プロセス間でのファイルロック制御を行います。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// ログファイルの最大サイズ（4MB）。
const MAX_LOG_SIZE: u64 = 4 * 1024 * 1024;

/// 解決済みログディレクトリ（プロセス内でキャッシュ）。
static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// ログファイルを格納するディレクトリパスを取得します。
///
/// 実行ファイルと同階層へ書き込み可能な場合はそのディレクトリを使用し、
/// Program Files 配下等で書き込めない場合は `%TEMP%\crustgit` へフォールバックします。
pub fn log_dir() -> PathBuf {
    LOG_DIR
        .get_or_init(|| {
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

            let test_file = exe_dir.join("crustgit.log");
            if OpenOptions::new()
                .create(true)
                .append(true)
                .open(&test_file)
                .is_ok()
            {
                return exe_dir;
            }

            let temp_dir = std::env::temp_dir().join("crustgit");
            let _ = fs::create_dir_all(&temp_dir);
            temp_dir
        })
        .clone()
}

/// `crustgit.log` の絶対パスを取得します。
pub fn log_file_path() -> PathBuf {
    log_dir().join("crustgit.log")
}

/// 起動時にログサイズを確認し、4MB を超えていれば `.old` にローテーションする。
pub fn init_logger() {
    let path = log_file_path();
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_SIZE {
            let old_path = log_dir().join("crustgit.log.old");
            let _ = fs::remove_file(&old_path);
            let _ = fs::rename(&path, &old_path);
        }
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        log_line("PANIC", &format!("{info}\n{backtrace}"));
        default_hook(info);
    }));
}

/// 指定したログレベルとメッセージをタイムスタンプおよび PID 付きで `crustgit.log` に書き込みます。
pub fn log_line(level: &str, message: &str) {
    let path = log_file_path();
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };

    // ロック取得失敗時はエラーを無視して処理を続行する（仕様準拠）
    let locked = file.try_lock().is_ok();

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let pid = std::process::id();
    let _ = writeln!(file, "[{secs}] [PID:{pid}] [{level}] {message}");

    if locked {
        let _ = file.unlock();
    }
}
