//! アプリケーション設定保持および外部 Diff/Merge ツール自動検出モジュール。
//!
//! JSON 形式での設定読み書き (`%APPDATA%/CrustGit/settings.json`) および
//! システム上の VS Code / WinMerge の自動検出を行います。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// 使用する Diff / Merge ツールの種類。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum DiffMergeToolKind {
    VsCode,
    WinMerge,
    #[default]
    #[serde(other)]
    BuiltIn,
}

/// 使用する Blame ツールの種類。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum BlameToolKind {
    GitGui,
    #[default]
    #[serde(other)]
    BuiltIn,
}

use crate::i18n::Lang;
use crate::theme::ThemePreference;

/// コミットメッセージ履歴の最大保持件数。
pub const MAX_COMMIT_MESSAGE_HISTORY: usize = 20;

/// アプリケーション設定データ構造体。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppSettings {
    pub tool_kind: DiffMergeToolKind,
    pub blame_tool: BlameToolKind,
    pub language: Lang,
    pub theme: ThemePreference,
    pub commit_message_history: Vec<String>,
}

impl AppSettings {
    /// 設定ファイル `settings.json` の格納パスを取得します。
    pub fn config_path() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata)
                .join("CrustGit")
                .join("settings.json");
        }
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("settings.json")))
            .unwrap_or_else(|| PathBuf::from("settings.json"))
    }

    /// 設定ファイルから AppSettings を読み込みます。ファイルが存在しないか失敗した場合はデフォルト値を返します。
    pub fn load() -> Self {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    /// AppSettings を設定ファイルにアトミックに書き込み保存します。
    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        Self::save_to_path(self, &path)
    }

    /// 指定パスへ AppSettings を一時ファイル経由で書き込み保存します。
    fn save_to_path(&self, path: &Path) -> Result<(), String> {
        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let json =
            serde_json::to_string_pretty(self).map_err(|e| format!("Failed to serialize: {e}"))?;

        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("settings.{}.{seq}.tmp", std::process::id());
        let tmp_path = match path.parent() {
            Some(parent) => parent.join(&tmp_name),
            None => PathBuf::from(&tmp_name),
        };

        if let Err(e) = fs::write(&tmp_path, &json) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed to write temp settings: {e}"));
        }

        #[cfg(unix)]
        {
            if let Err(e) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!("Failed to rename settings: {e}"));
            }
        }

        #[cfg(not(unix))]
        {
            if let Err(rename_err) = fs::rename(&tmp_path, path) {
                // Windows 等で既存ファイルへの rename が失敗した場合のフォールバック:
                // 一時ファイルの内容で差し替え、一時ファイルは確実に削除する。
                let fallback_res = fs::copy(&tmp_path, path)
                    .map(|_| ())
                    .or_else(|_| fs::write(path, &json));
                let _ = fs::remove_file(&tmp_path);
                if let Err(fallback_err) = fallback_res {
                    return Err(format!(
                        "Failed to write settings (rename: {rename_err}; fallback: {fallback_err})"
                    ));
                }
            }
        }

        Ok(())
    }

    /// コミットメッセージを履歴の先頭に記録します（重複排除・最大20件）。
    pub fn record_commit_message(&mut self, msg: &str) {
        let trimmed = msg.trim();
        if trimmed.is_empty() {
            return;
        }
        self.commit_message_history.retain(|m| m != trimmed);
        self.commit_message_history.insert(0, trimmed.to_string());
        self.commit_message_history
            .truncate(MAX_COMMIT_MESSAGE_HISTORY);
    }
}

/// システム上から検出された外部ツール情報。
#[derive(Debug, Clone, Default)]
pub struct DetectedTools {
    pub vscode: Option<PathBuf>,
    pub winmerge: Option<PathBuf>,
}

/// システム上の外部 Diff/Merge ツール (VS Code, WinMerge) を自動検出します。
pub fn detect_external_tools() -> DetectedTools {
    DetectedTools {
        vscode: detect_vscode(),
        winmerge: detect_winmerge(),
    }
}

/// VS Code (`Code.exe`) の実行ファイルパスを探索検出します。
fn detect_vscode() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join(r"Programs\Microsoft VS Code\Code.exe"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join(r"Microsoft VS Code\Code.exe"));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(pf86).join(r"Microsoft VS Code\Code.exe"));
    }
    if let Some(found) = first_existing(&candidates) {
        return Some(found);
    }
    if let Some(found) = find_in_path(&["Code.exe", "code.cmd", "code"]) {
        if found
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("code.cmd"))
            && let Some(exe) = found
                .parent()
                .and_then(|p| p.parent())
                .map(|d| d.join("Code.exe"))
            && exe.is_file()
        {
            return Some(exe);
        }
        return Some(found);
    }
    query_app_paths_reg("Code.exe")
}

/// WinMerge (`WinMergeU.exe`) の実行ファイルパスを探索検出します。
fn detect_winmerge() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(pf).join(r"WinMerge\WinMergeU.exe"));
    }
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        candidates.push(PathBuf::from(pf86).join(r"WinMerge\WinMergeU.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join(r"Programs\WinMerge\WinMergeU.exe"));
    }
    if let Some(found) = first_existing(&candidates) {
        return Some(found);
    }
    if let Some(found) = find_in_path(&["WinMergeU.exe"]) {
        return Some(found);
    }
    query_app_paths_reg("WinMergeU.exe")
}

/// 候補パスの中から最初に実在するファイルを返します。
fn first_existing(paths: &[PathBuf]) -> Option<PathBuf> {
    paths.iter().find(|p| p.is_file()).cloned()
}

/// PATH 環境変数のディレクトリ群から該当する実行ファイルを検索します。
///
/// Binary Planting / Untrusted Search Path 対策として、空要素および相対パスは除外します。
fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    find_in_path_from(Some(path_var.as_os_str()), names)
}

/// 指定した `PATH` 文字列から該当する実行ファイルを検索します（空要素・相対パスは除外）。
fn find_in_path_from(path_var: Option<&std::ffi::OsStr>, names: &[&str]) -> Option<PathBuf> {
    let path_var = path_var?;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() || !dir.is_absolute() {
            continue;
        }
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Windows レジストリ (`App Paths`) から指定実行ファイルのインストールパスを検索します。
fn query_app_paths_reg(exe_name: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let root = std::env::var_os("SystemRoot")
            .filter(|r| !r.is_empty() && Path::new(r).is_absolute())?;
        let reg_path = Path::new(&root).join("System32").join("reg.exe");

        for root in ["HKLM", "HKCU"] {
            let key =
                format!(r"{root}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}");
            let mut cmd = Command::new(&reg_path);
            cmd.args(["query", &key, "/ve"])
                .stdin(Stdio::null())
                .creation_flags(0x08000000);
            if let Ok(out) = cmd.output()
                && out.status.success()
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    if let Some((_, val)) = line.split_once("REG_SZ") {
                        let trimmed = val.trim().trim_matches('"');
                        let p = Path::new(trimmed);
                        if p.is_file() {
                            return Some(p.to_path_buf());
                        }
                    }
                }
            }
        }
    }
    let _ = exe_name;
    let _ = Path::new("");
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_settings_roundtrip() {
        let s = AppSettings {
            tool_kind: DiffMergeToolKind::WinMerge,
            blame_tool: BlameToolKind::GitGui,
            language: Lang::Ja,
            commit_message_history: vec![
                "feat: 全角メッセージのテスト🎉\n複数行も保持".to_string(),
                "fix: bug".to_string(),
            ],
            ..Default::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        let parsed: AppSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(s, parsed);
    }

    #[test]
    fn test_settings_missing_blame_tool_defaults_to_builtin() {
        let legacy_json =
            r#"{"tool_kind":"VsCode","language":"Ja","theme":"Dark","commit_message_history":[]}"#;
        let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.tool_kind, DiffMergeToolKind::VsCode);
        assert_eq!(parsed.blame_tool, BlameToolKind::BuiltIn);

        let unknown_json = r#"{"blame_tool":"UnknownTool"}"#;
        let parsed_unknown: AppSettings = serde_json::from_str(unknown_json).unwrap();
        assert_eq!(parsed_unknown.blame_tool, BlameToolKind::BuiltIn);
    }

    #[test]
    fn test_record_commit_message_dedup_and_limit() {
        let mut s = AppSettings::default();
        for i in 1..=22 {
            s.record_commit_message(&format!("メッセージ {i}"));
        }
        assert_eq!(s.commit_message_history.len(), 20);
        assert_eq!(s.commit_message_history[0], "メッセージ 22");
        assert_eq!(s.commit_message_history[19], "メッセージ 3");

        // 重複は先頭に移動する
        s.record_commit_message("  メッセージ 5  ");
        assert_eq!(s.commit_message_history.len(), 20);
        assert_eq!(s.commit_message_history[0], "メッセージ 5");
        assert_eq!(s.commit_message_history[1], "メッセージ 22");

        // 空白のみは無視
        s.record_commit_message("   \n\t  ");
        assert_eq!(s.commit_message_history.len(), 20);
    }

    #[test]
    fn test_settings_default_is_builtin() {
        let s = AppSettings::default();
        assert_eq!(s.tool_kind, DiffMergeToolKind::BuiltIn);
    }

    #[test]
    fn test_save_to_path_atomic_overwrite() {
        let dir = crate::test_support::TestTempDir::new("crustgit_settings_test");
        let path = dir.join("settings.json");

        let mut s = AppSettings {
            tool_kind: DiffMergeToolKind::VsCode,
            ..Default::default()
        };
        s.save_to_path(&path).unwrap();
        assert!(path.is_file());

        s.tool_kind = DiffMergeToolKind::WinMerge;
        s.save_to_path(&path).unwrap();

        let loaded: AppSettings =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.tool_kind, DiffMergeToolKind::WinMerge);

        // 一時ファイルが残っていないことを確認
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn test_find_in_path_ignores_relative_paths() {
        let dir = crate::test_support::TestTempDir::new("crustgit_find_in_path_test");
        let abs_dir = dir.join("bin");
        fs::create_dir_all(&abs_dir).unwrap();
        let exe = abs_dir.join("code.cmd");
        fs::write(&exe, b"@echo off\n").unwrap();

        let path_var =
            std::env::join_paths([PathBuf::from("."), PathBuf::from("relative/bin"), abs_dir])
                .unwrap();
        assert_eq!(
            find_in_path_from(Some(path_var.as_os_str()), &["Code.exe", "code.cmd"]),
            Some(exe)
        );

        let only_relative =
            std::env::join_paths([PathBuf::from("."), PathBuf::from("relative/bin")]).unwrap();
        assert_eq!(
            find_in_path_from(Some(only_relative.as_os_str()), &["code.cmd"]),
            None
        );
    }
}
