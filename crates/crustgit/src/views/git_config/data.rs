//! Git Config の取得・パース・Active スコープ解決・ソートロジック。

use std::collections::HashMap;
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

impl GitConfigSnapshot {
    /// Active スコープ解決済み・ソート済みのエントリ一覧を返します。
    pub fn active_entries(&self) -> Vec<&GitConfigEntry> {
        resolve_active_entries(&self.entries)
    }

    /// 指定スコープに属するソート済みのエントリ一覧を返します。
    pub fn scope_entries(&self, scope: ConfigScope) -> Vec<&GitConfigEntry> {
        let mut items: Vec<&GitConfigEntry> = self
            .entries
            .iter()
            .filter(|entry| entry.scope == scope)
            .collect();
        sort_entries(&mut items);
        items
    }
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

    let entries = parse_git_config_z(&output.stdout);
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
                let display = sanitize_display_text(&masked);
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

/// 同一キーごとに最優先スコープのエントリを採用して Active 一覧を構築します。
///
/// 同一キーが同じ最優先スコープ内に複数回定義されている場合（例: `safe.directory`, `remote.origin.fetch`）は
/// すべて保持します。
pub fn resolve_active_entries(entries: &[GitConfigEntry]) -> Vec<&GitConfigEntry> {
    // 1. キーごとに最優先（最小値）のスコープ優先度を記録
    let mut best_priority: HashMap<&str, u8> = HashMap::new();
    for entry in entries {
        let prio = entry.scope.priority();
        best_priority
            .entry(entry.key.as_str())
            .and_modify(|cur| {
                if prio < *cur {
                    *cur = prio;
                }
            })
            .or_insert(prio);
    }

    // 2. 最優先スコープと一致するエントリのみを抽出してソート
    let mut active: Vec<&GitConfigEntry> = entries
        .iter()
        .filter(|entry| best_priority.get(entry.key.as_str()) == Some(&entry.scope.priority()))
        .collect();
    sort_entries(&mut active);
    active
}

/// `user.name` を 1 番目、`user.email` を 2 番目に固定し、その他をキー名の昇順でソートします。
pub fn sort_entries(entries: &mut [&GitConfigEntry]) {
    entries.sort_by(|a, b| {
        let rank_a = key_sort_rank(&a.key);
        let rank_b = key_sort_rank(&b.key);
        rank_a
            .cmp(&rank_b)
            .then_with(|| a.key.to_ascii_lowercase().cmp(&b.key.to_ascii_lowercase()))
            .then_with(|| a.key.cmp(&b.key))
    });
}

/// 表示ソート用の固定ランクを返します（`user.name`: 0, `user.email`: 1, その他: 2）。
fn key_sort_rank(key: &str) -> u8 {
    if key.eq_ignore_ascii_case("user.name") {
        0
    } else if key.eq_ignore_ascii_case("user.email") {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestTempDir;
    use std::process::Command;

    /// `git config -z` 形式（NUL 区切り 3 トークン）のテスト用レコードを組み立てます。
    fn make_z_record(scope: &[u8], origin: &[u8], kv: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(scope);
        buf.push(0);
        buf.extend_from_slice(origin);
        buf.push(0);
        buf.extend_from_slice(kv);
        buf.push(0);
        buf
    }

    /// 基本パース、bool フラグキー、Shift_JIS デコード、タブ展開、`command` スコープ除外を検証します。
    #[test]
    fn test_parse_git_config_z_basic_and_edge_cases() {
        let mut raw = Vec::new();
        raw.extend(make_z_record(
            b"global",
            b"file:C:/Users/foo/.gitconfig",
            b"user.name\nTaro Yamada",
        ));
        raw.extend(make_z_record(b"local", b"file:.git/config", b"core.bare"));
        raw.extend(make_z_record(
            b"global",
            b"file:C:/Users/foo/.gitconfig",
            b"custom.label\n\x83\x65\x83\x58\x83\x67",
        ));
        raw.extend(make_z_record(
            b"local",
            b"file:.git/config",
            b"core.comment\nline1\n\tline2",
        ));
        raw.extend(make_z_record(
            b"command",
            b"command line:",
            b"core.quotepath\nfalse",
        ));

        let entries = parse_git_config_z(&raw);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].scope, ConfigScope::Global);
        assert_eq!(
            entries[0].origin_path,
            Some(PathBuf::from("C:/Users/foo/.gitconfig"))
        );
        assert_eq!(entries[0].key, "user.name");
        assert_eq!(entries[0].value.as_deref(), Some("Taro Yamada"));
        assert_eq!(entries[0].display_value, "Taro Yamada");
        assert_eq!(entries[1].scope, ConfigScope::Local);
        assert_eq!(entries[1].key, "core.bare");
        assert_eq!(entries[1].value, None);
        assert_eq!(entries[1].display_value, "");
        assert_eq!(entries[2].key, "custom.label");
        assert_eq!(entries[2].value.as_deref(), Some("テスト"));
        assert_eq!(entries[2].display_value, "テスト");
        assert_eq!(entries[3].key, "core.comment");
        assert_eq!(entries[3].value.as_deref(), Some("line1\n\tline2"));
        assert_eq!(entries[3].display_value, "line1\n    line2");
    }

    /// Active スコープ解決の優先順位と、同一スコープ内の複数値キー保持を検証します。
    #[test]
    fn test_resolve_active_entries_and_multi_value() {
        let mut raw = Vec::new();
        raw.extend(make_z_record(
            b"system",
            b"file:/etc/gitconfig",
            b"core.autocrlf\ntrue",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"core.autocrlf\ninput",
        ));
        raw.extend(make_z_record(
            b"local",
            b"file:.git/config",
            b"core.autocrlf\nfalse",
        ));
        raw.extend(make_z_record(
            b"system",
            b"file:/etc/gitconfig",
            b"core.editor\nvim",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"core.editor\ncode --wait",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"safe.directory\n/repo1",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"safe.directory\n/repo2",
        ));

        let entries = parse_git_config_z(&raw);
        let active = resolve_active_entries(&entries);

        assert_eq!(active.len(), 4);
        assert_eq!(active[0].key, "core.autocrlf");
        assert_eq!(active[0].scope, ConfigScope::Local);
        assert_eq!(active[0].value.as_deref(), Some("false"));
        assert_eq!(active[1].key, "core.editor");
        assert_eq!(active[1].scope, ConfigScope::Global);
        assert_eq!(active[1].value.as_deref(), Some("code --wait"));
        assert_eq!(active[2].key, "safe.directory");
        assert_eq!(active[2].value.as_deref(), Some("/repo1"));
        assert_eq!(active[3].key, "safe.directory");
        assert_eq!(active[3].value.as_deref(), Some("/repo2"));
    }

    /// `user.name` / `user.email` が先頭に固定され、その他がキー名昇順に並ぶことを検証します。
    #[test]
    fn test_sort_entries_user_name_email_first() {
        let mut raw = Vec::new();
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"zebra.key\n1",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"user.email\ntaro@example.com",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"alpha.key\n2",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"user.name\nTaro",
        ));
        raw.extend(make_z_record(
            b"global",
            b"file:~/.gitconfig",
            b"core.bare\ntrue",
        ));

        let entries = parse_git_config_z(&raw);
        let active = resolve_active_entries(&entries);
        let keys: Vec<&str> = active.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "user.name",
                "user.email",
                "alpha.key",
                "core.bare",
                "zebra.key"
            ]
        );
    }

    /// パース後の値および表示用文字列で URL 認証情報がマスクされることを検証します。
    #[test]
    fn test_mask_url_credentials_in_parsed_value() {
        let raw = make_z_record(
            b"local",
            b"file:.git/config",
            b"remote.origin.url\nhttps://user:pass@example.com/repo.git",
        );
        let entries = parse_git_config_z(&raw);
        assert_eq!(entries.len(), 1);
        let value = entries[0].value.as_deref().unwrap();
        assert!(!value.contains("pass"));
        assert!(value.contains("example.com/repo.git"));
        assert_eq!(entries[0].display_value, value);
    }

    /// 実一時リポジトリに対して `load_git_config` を実行し、ローカル設定取得と `command` 除外を検証します。
    #[test]
    fn test_load_git_config_real_repo() {
        let tmp = TestTempDir::new("crustgit_git_config_test");
        let status = Command::new("git")
            .args(["init"])
            .current_dir(tmp.path())
            .status()
            .expect("git init should run");
        assert!(status.success());

        let status = Command::new("git")
            .args(["config", "--local", "user.name", "Test User"])
            .current_dir(tmp.path())
            .status()
            .expect("git config user.name should run");
        assert!(status.success());

        let status = Command::new("git")
            .args(["config", "--local", "custom.sample", "hello world"])
            .current_dir(tmp.path())
            .status()
            .expect("git config custom.sample should run");
        assert!(status.success());

        let snapshot = load_git_config(tmp.path()).expect("load_git_config should succeed");
        assert!(snapshot.is_git_repo);
        assert!(snapshot.entries.iter().all(|e| e.scope_raw != "command"));

        let locals = snapshot.scope_entries(ConfigScope::Local);
        assert!(
            locals
                .iter()
                .any(|e| e.key == "user.name" && e.value.as_deref() == Some("Test User"))
        );
        assert!(
            locals
                .iter()
                .any(|e| e.key == "custom.sample" && e.value.as_deref() == Some("hello world"))
        );
    }
}
