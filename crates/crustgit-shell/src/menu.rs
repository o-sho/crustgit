//! コンテキストメニュー構成とコマンドライン引数フォーマットモジュール。
//!
//! Git リポジトリ状態に応じてエクスプローラーに表示するメニュー項目を動的に組み立て、
//! 各操作（Action）から `crustgit.exe` 起動用の引数を生成します。

use std::path::{Path, PathBuf};

use crate::repo::{RepoState, inspect_path};

/// CrustGit が提供するコンテキストメニューアクション。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrustAction {
    Clone,
    Init,
    BranchTag,
    Fetch,
    Pull,
    Push,
    Cleanup,
    Changes,
    Submodules,
    SparseCheckout,
    Logs,
    Settings,
    About,
    Blame,
    Rename,
}

impl CrustAction {
    /// アクションに対応する CLI サブコマンド文字列を返します。
    pub fn as_cli_arg(self) -> &'static str {
        match self {
            CrustAction::Clone => "clone",
            CrustAction::Init => "init",
            CrustAction::BranchTag => "branch-tag",
            CrustAction::Fetch => "fetch",
            CrustAction::Pull => "pull",
            CrustAction::Push => "push",
            CrustAction::Cleanup => "cleanup",
            CrustAction::Changes => "changes",
            CrustAction::Submodules => "submodules",
            CrustAction::SparseCheckout => "sparse-checkout",
            CrustAction::Logs => "logs",
            CrustAction::Settings => "settings",
            CrustAction::About => "about",
            CrustAction::Blame => "blame",
            CrustAction::Rename => "rename",
        }
    }
}

/// メニューのエントリ要素（警告ラベル、セパレータ、またはコマンド）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Warning {
        id_offset: u32,
        label: String,
    },
    Separator,
    Command {
        id_offset: u32,
        label: String,
        action: CrustAction,
    },
}

/// 構築されたメニュー構造と作業ディレクトリ/アンカーパス。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltMenu {
    /// `crustgit.exe` 起動時の作業ディレクトリ（リポジトリルートまたは対象フォルダ）。
    pub working_dir: PathBuf,
    /// 右クリックされた対象アイテム（または背景フォルダ）のパス。
    pub anchor_path: PathBuf,
    /// 表示順に並んだメニューエントリ一覧。
    pub entries: Vec<MenuEntry>,
}

impl BuiltMenu {
    /// 割り当てられた最大コマンドIDオフセット + 1（コマンド総数）を返す。
    pub fn command_count(&self) -> u32 {
        self.entries
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Command { id_offset, .. } | MenuEntry::Warning { id_offset, .. } => {
                    Some(*id_offset + 1)
                }
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    /// ID オフセットに対応するアクションを取得します。
    pub fn find_action(&self, id_offset: u32) -> Option<CrustAction> {
        self.entries.iter().find_map(|e| match e {
            MenuEntry::Command {
                id_offset: id,
                action,
                ..
            } if *id == id_offset => Some(*action),
            MenuEntry::Warning { id_offset: id, .. } if *id == id_offset => {
                Some(CrustAction::Changes)
            }
            _ => None,
        })
    }
}

/// メニューエントリリストにコマンドを追加します。
fn push_cmd(
    entries: &mut Vec<MenuEntry>,
    next_id: &mut u32,
    label: impl Into<String>,
    action: CrustAction,
) {
    let id_offset = *next_id;
    *next_id += 1;
    entries.push(MenuEntry::Command {
        id_offset,
        label: label.into(),
        action,
    });
}

/// アンカーパスと種別（ファイル/フォルダ、背景右クリック、単一選択）からコンテキストメニューを構築する。
/// 非Gitファイルの場合はメニューを表示しないため `None` を返す。
pub fn build_menu(
    anchor_path: &Path,
    is_dir: bool,
    is_background: bool,
    is_single_select: bool,
) -> Option<BuiltMenu> {
    let state = inspect_path(anchor_path, is_dir);
    let mut entries = Vec::new();
    let mut next_id = 0u32;

    match state {
        RepoState::NotGit => {
            if !is_dir {
                // 3.1: 非gitファイルの場合はメニュー項目自体を表示しない
                return None;
            }
            // 3.2: 非gitフォルダの場合
            push_cmd(
                &mut entries,
                &mut next_id,
                "Clone here...",
                CrustAction::Clone,
            );
            push_cmd(
                &mut entries,
                &mut next_id,
                "Init repository...",
                CrustAction::Init,
            );
            entries.push(MenuEntry::Separator);
            push_cmd(
                &mut entries,
                &mut next_id,
                "Settings",
                CrustAction::Settings,
            );
            push_cmd(&mut entries, &mut next_id, "About", CrustAction::About);

            Some(BuiltMenu {
                working_dir: anchor_path.to_path_buf(),
                anchor_path: anchor_path.to_path_buf(),
                entries,
            })
        }
        RepoState::Git {
            repo_root,
            head_label,
            warning,
            ..
        } => {
            // マージ中・リベース中などの状態警告がある場合は最上部にクリック可能な警告項目（Changes 起動）を挿入
            if let Some(w) = warning {
                let id_offset = next_id;
                next_id += 1;
                entries.push(MenuEntry::Warning {
                    id_offset,
                    label: w.label().to_string(),
                });
                entries.push(MenuEntry::Separator);
            }

            if is_dir {
                // 3.3: gitフォルダ（リポジトリルート/サブフォルダ/背景）の場合
                push_cmd(
                    &mut entries,
                    &mut next_id,
                    format!("Branch/Tag ... [{}]", head_label),
                    CrustAction::BranchTag,
                );
                push_cmd(&mut entries, &mut next_id, "Fetch", CrustAction::Fetch);
                push_cmd(&mut entries, &mut next_id, "Pull", CrustAction::Pull);
                push_cmd(&mut entries, &mut next_id, "Push", CrustAction::Push);
                push_cmd(&mut entries, &mut next_id, "Cleanup", CrustAction::Cleanup);
                entries.push(MenuEntry::Separator);
                push_cmd(&mut entries, &mut next_id, "Changes", CrustAction::Changes);
                push_cmd(
                    &mut entries,
                    &mut next_id,
                    "Submodules",
                    CrustAction::Submodules,
                );
                push_cmd(
                    &mut entries,
                    &mut next_id,
                    "Sparse Checkout",
                    CrustAction::SparseCheckout,
                );
                push_cmd(&mut entries, &mut next_id, "Logs", CrustAction::Logs);
                // サブフォルダ単一選択時のみ Rename... を表示（背景右クリックやリポジトリルートは除外）
                if is_single_select && !is_background && anchor_path != repo_root {
                    entries.push(MenuEntry::Separator);
                    push_cmd(&mut entries, &mut next_id, "Rename...", CrustAction::Rename);
                }
                entries.push(MenuEntry::Separator);
                push_cmd(
                    &mut entries,
                    &mut next_id,
                    "Settings",
                    CrustAction::Settings,
                );
                push_cmd(&mut entries, &mut next_id, "About", CrustAction::About);
            } else {
                // 3.4: gitフォルダ内（ファイル単一選択）の場合
                push_cmd(&mut entries, &mut next_id, "Log", CrustAction::Logs);
                entries.push(MenuEntry::Separator);
                push_cmd(&mut entries, &mut next_id, "Blame", CrustAction::Blame);
                if is_single_select && !is_background {
                    push_cmd(&mut entries, &mut next_id, "Rename...", CrustAction::Rename);
                }
            }

            Some(BuiltMenu {
                working_dir: repo_root,
                anchor_path: anchor_path.to_path_buf(),
                entries,
            })
        }
    }
}

/// `crustgit.exe` へ渡す統一CLI引数文字列を生成する。
/// フォーマット: `<Action> "<WorkingDirectory>" "<AnchorPath>"`
pub fn format_cli_args(action: CrustAction, working_dir: &Path, anchor_path: &Path) -> String {
    format!(
        "{} {} {}",
        action.as_cli_arg(),
        quote_windows_arg(&working_dir.to_string_lossy()),
        quote_windows_arg(&anchor_path.to_string_lossy()),
    )
}

/// Windows の CommandLineToArgvW ルールに準拠した引数クォート。
/// ドライブ直下（`D:\` 等）以外は末尾の `\` をトリムし、ドライブ直下は `"D:\\"` のようにエスケープする。
pub fn quote_windows_arg(arg: &str) -> String {
    let bytes = arg.as_bytes();
    let is_drive_root = bytes.len() == 3 && bytes[1] == b':' && bytes[2] == b'\\';
    let arg = if is_drive_root {
        arg
    } else {
        arg.trim_end_matches('\\')
    };

    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "crustgit_menu_test_{}_{}_{}",
                prefix,
                std::process::id(),
                id
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn test_non_git_file_returns_none() {
        let tmp = TempDir::new("non_git_file");
        let file = tmp.path.join("a.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(build_menu(&file, false, false, true), None);
    }

    #[test]
    fn test_non_git_dir_menu() {
        let tmp = TempDir::new("non_git_dir");
        let menu = build_menu(&tmp.path, true, false, true).expect("should build menu");
        assert_eq!(menu.working_dir, tmp.path);
        assert_eq!(menu.command_count(), 4);
        assert_eq!(menu.find_action(0), Some(CrustAction::Clone));
        assert_eq!(menu.find_action(1), Some(CrustAction::Init));
        assert_eq!(menu.find_action(2), Some(CrustAction::Settings));
        assert_eq!(menu.find_action(3), Some(CrustAction::About));
    }

    #[test]
    fn test_git_dir_menu_with_warning() {
        let tmp = TempDir::new("git_dir_warn");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(git_dir.join("MERGE_HEAD"), "1234").unwrap();

        let sub = tmp.path.join("src");
        fs::create_dir_all(&sub).unwrap();

        let menu = build_menu(&sub, true, false, true).expect("should build menu");
        assert_eq!(menu.working_dir, tmp.path);
        assert_eq!(menu.anchor_path, sub);
        assert!(matches!(
            &menu.entries[0],
            MenuEntry::Warning { label, .. } if label.contains("MERGING")
        ));
        assert_eq!(menu.entries[1], MenuEntry::Separator);
        assert!(matches!(
            &menu.entries[2],
            MenuEntry::Command { label, action: CrustAction::BranchTag, .. } if label == "Branch/Tag ... [main]"
        ));
        assert_eq!(menu.command_count(), 13);
        assert_eq!(menu.find_action(0), Some(CrustAction::Changes));
        assert_eq!(menu.find_action(10), Some(CrustAction::Rename));
    }

    #[test]
    fn test_git_file_menu() {
        let tmp = TempDir::new("git_file");
        let git_dir = tmp.path.join(".git");
        fs::create_dir_all(&git_dir).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();

        let file = tmp.path.join("lib.rs");
        fs::write(&file, "").unwrap();

        let menu = build_menu(&file, false, false, true).expect("should build menu");
        assert_eq!(menu.working_dir, tmp.path);
        assert_eq!(menu.anchor_path, file);
        assert_eq!(menu.command_count(), 3);
        assert_eq!(menu.find_action(0), Some(CrustAction::Logs));
        assert_eq!(menu.find_action(1), Some(CrustAction::Blame));
        assert_eq!(menu.find_action(2), Some(CrustAction::Rename));
    }

    #[test]
    fn test_quote_windows_arg() {
        assert_eq!(
            quote_windows_arg(r"C:\Projects\repo"),
            r#""C:\Projects\repo""#
        );
        assert_eq!(quote_windows_arg(r"C:\"), r#""C:\\""#);
        assert_eq!(
            quote_windows_arg(r"C:\My Projects\repo\"),
            r#""C:\My Projects\repo""#
        );
    }

    #[test]
    fn test_format_cli_args() {
        let args = format_cli_args(
            CrustAction::Changes,
            Path::new(r"C:\Projects\my-repo"),
            Path::new(r"C:\Projects\my-repo\src"),
        );
        assert_eq!(
            args,
            r#"changes "C:\Projects\my-repo" "C:\Projects\my-repo\src""#
        );
    }
}
