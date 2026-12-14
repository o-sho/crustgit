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

/// URL 内の userinfo 部（`scheme://user:pass@host` や `scheme://token@host`）を
/// `scheme://***@host` にマスキングします。
///
/// `scheme://` を伴わない SSH 形式（`git@github.com:...`）やメールアドレス、
/// パス・クエリ・フラグメント内の `@`（`https://github.com/@org/repo` 等）は変更しません。
pub fn mask_url_credentials(input: &str) -> String {
    if !input.contains("://") || !input.contains('@') {
        return input.to_string();
    }

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut last_copied = 0;
    let mut cursor = 0;

    while let Some(rel_idx) = input[cursor..].find("://") {
        let scheme_end = cursor + rel_idx;
        let mut scheme_start = scheme_end;
        while scheme_start > cursor {
            let b = bytes[scheme_start - 1];
            if b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.') {
                scheme_start -= 1;
            } else {
                break;
            }
        }

        let auth_start = scheme_end + 3;
        let valid_scheme =
            scheme_start < scheme_end && bytes[scheme_start].is_ascii_alphabetic();

        if !valid_scheme {
            cursor = auth_start;
            continue;
        }

        let auth_end = input[auth_start..]
            .char_indices()
            .find(|&(_, ch)| {
                ch.is_whitespace()
                    || ch.is_control()
                    || matches!(ch, '/' | '?' | '#' | '\'' | '"' | '`' | '<' | '>')
            })
            .map(|(idx, _)| auth_start + idx)
            .unwrap_or(input.len());

        let authority = &input[auth_start..auth_end];
        if let Some(at_rel) = authority.rfind('@') {
            if at_rel > 0 && at_rel + 1 < authority.len() {
                out.push_str(&input[last_copied..auth_start]);
                out.push_str("***");
                last_copied = auth_start + at_rel;
            }
        }

        cursor = auth_end;
    }

    if last_copied == 0 {
        return input.to_string();
    }
    out.push_str(&input[last_copied..]);
    out
}

/// 指定したログレベルとメッセージをタイムスタンプおよび PID 付きで `crustgit.log` に書き込みます。
/// URL に含まれる認証情報（userinfo 部）は自動的にマスキングされます。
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
    let sanitized = mask_url_credentials(message);
    let _ = writeln!(file, "[{secs}] [PID:{pid}] [{level}] {sanitized}");

    if locked {
        let _ = file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mask_url_credentials_https_with_auth() {
        assert_eq!(
            mask_url_credentials("https://user:secret_token@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git"
        );
        assert_eq!(
            mask_url_credentials("https://ghp_1234567890@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git"
        );
        assert_eq!(
            mask_url_credentials("http://user:p@ss@192.168.1.10:8080/repo.git"),
            "http://***@192.168.1.10:8080/repo.git"
        );
        assert_eq!(
            mask_url_credentials(
                "fatal: repository 'https://user:pass@github.com/org/repo.git/' not found"
            ),
            "fatal: repository 'https://***@github.com/org/repo.git/' not found"
        );
        assert_eq!(
            mask_url_credentials(
                "git push https://a:b@host1.example/r1 https://tok@host2.example/r2"
            ),
            "git push https://***@host1.example/r1 https://***@host2.example/r2"
        );
    }

    #[test]
    fn test_mask_url_credentials_normal_https_unchanged() {
        let url = "https://github.com/org/repo.git";
        assert_eq!(mask_url_credentials(url), url);

        let with_at_in_path = "https://github.com/@scope/pkg.git";
        assert_eq!(mask_url_credentials(with_at_in_path), with_at_in_path);

        let with_at_in_query = "https://example.com/path?user=foo@bar.com#sec@1";
        assert_eq!(mask_url_credentials(with_at_in_query), with_at_in_query);
    }

    #[test]
    fn test_mask_url_credentials_ssh_and_plain_text_unchanged() {
        let ssh = "git clone git@github.com:org/repo.git";
        assert_eq!(mask_url_credentials(ssh), ssh);

        let plain = "error: failed to push some refs to origin (user@example.com)";
        assert_eq!(mask_url_credentials(plain), plain);

        let ansi = "\x1b[31mfatal: Authentication failed for 'https://u:p@github.com/a/b.git'\x1b[0m";
        assert_eq!(
            mask_url_credentials(ansi),
            "\x1b[31mfatal: Authentication failed for 'https://***@github.com/a/b.git'\x1b[0m"
        );
    }
}
