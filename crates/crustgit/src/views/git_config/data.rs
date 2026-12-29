//! Git Config の取得・パース・Active スコープ解決・ソートロジック。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::git::command::strip_unc_prefix;
use crate::git::output::{decode_git_output, format_git_command_error, sanitize_display_text};
use crate::git::repo::GitRepo;
use crate::logger::mask_url_credentials;

/// Git 設定のスコープ種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfigScope {
    Worktree,
    Local,
    Global,
    System,
    Other,
}

impl ConfigScope {
    /// `git config --show-scope` の生文字列から `ConfigScope` へ変換します。
    pub fn from_raw(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "worktree" => Self::Worktree,
            "local" => Self::Local,
            "global" => Self::Global,
            "system" => Self::System,
            _ => Self::Other,
        }
    }

    /// スコープ優先度（小さいほど高優先）。
    /// `Worktree` > `Local` > `Global` > `System` > `Other`
    pub fn priority(self) -> u8 {
        match self {
            Self::Worktree => 0,
            Self::Local => 1,
            Self::Global => 2,
            Self::System => 3,
            Self::Other => 4,
        }
    }
}

/// パース済みの Git 設定エントリ 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitConfigEntry {
    pub scope: ConfigScope,
    pub scope_raw: String,
    pub origin: String,
    pub origin_path: Option<PathBuf>,
    pub key: String,
    /// 値ありの場合は `Some(...)`（URL 認証情報マスク済み）、値なしフラグキーの場合は `None`。
    pub value: Option<String>,
    /// 単一行・表示用にサニタイズ済みの値。
    pub display_value: String,
}

/// `git config --list --show-origin --show-scope -z` の取得結果スナップショット。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitConfigSnapshot {
    pub working_dir: PathBuf,
    pub is_git_repo: bool,
    pub entries: Vec<GitConfigEntry>,
}

/// 指定ディレクトリから Git 設定一覧を取得します。
pub fn load_git_config(working_dir: &Path) -> Result<GitConfigSnapshot, String> {
    let normalized_dir = strip_unc_prefix(working_dir);
    let repo = GitRepo::new(&normalized_dir);
    let is_git_repo = repo.git_dir().is_some();

    let output = repo
        .command(false)
        .args(["config", "--list", "--show-origin", "--show-scope", "-z"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to execute git config --list: {e}"))?;

    if !output.status.success() {
        return Err(format_git_command_error(&output, "git config --list"));
    }

    let mut entries = parse_git_config_z(&output.stdout);
    for entry in &mut entries {
        if let Some(p) = &entry.origin_path
            && !p.is_absolute()
        {
            entry.origin_path = Some(normalized_dir.join(p));
        }
    }
    Ok(GitConfigSnapshot {
        working_dir: normalized_dir,
        is_git_repo,
        entries,
    })
}

/// `git config --list --show-origin --show-scope -z` の出力バイト列をパースします。
///
/// 1 エントリは NUL (`\0`) 区切りの 3 トークンで構成されます：
/// 1. `<scope>`
/// 2. `<origin>`
/// 3. `<key>\n<value>` または `<key>`（値なしの bool フラグキー）
///
/// CrustGit 自身が `-c` で付与している `command` スコープ（または `command line:`）は除外します。
pub fn parse_git_config_z(bytes: &[u8]) -> Vec<GitConfigEntry> {
    let mut entries = Vec::new();
    let mut tokens = bytes.split(|&b| b == 0);

    while let Some(scope_bytes) = tokens.next() {
        if scope_bytes.is_empty() {
            // 末尾の NUL による空トークン等
            break;
        }
        let Some(origin_bytes) = tokens.next() else {
            break;
        };
        let Some(kv_bytes) = tokens.next() else {
            break;
        };

        let scope_raw = decode_git_output(scope_bytes);
        let origin = decode_git_output(origin_bytes);

        // CrustGit が内部付与した -c オプション (command スコープ) はユーザー設定ではないため除外
        if scope_raw == "command" || origin == "command line:" {
            continue;
        }

        let kv = decode_git_output(kv_bytes);
        // `<key>\n<value>` 形式なら値をマスク・表示用サニタイズ、改行なしなら bool フラグキーとして扱う
        let (key, value, display_value) = match kv.split_once('\n') {
            Some((k, v)) => {
                let masked = mask_url_credentials(v);
                let display = sanitize_display_text(&masked).replace('\n', " ");
                (k.to_string(), Some(masked), display)
            }
            None => (kv, None, String::new()),
        };

        // `file:<path>` 形式の定義元から実ファイルパスを抽出
        let origin_path = origin
            .strip_prefix("file:")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        let scope = ConfigScope::from_raw(&scope_raw);
        entries.push(GitConfigEntry {
            scope,
            scope_raw,
            origin,
            origin_path,
            key,
            value,
            display_value,
        });
    }

    entries
}
