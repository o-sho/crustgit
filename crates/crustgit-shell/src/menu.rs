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
    GitConfig,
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
            CrustAction::GitConfig => "git-config",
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
                "Git Config",
                CrustAction::GitConfig,
            );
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
                    "Git Config",
                    CrustAction::GitConfig,
                );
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

/// Windows 向けに `OsStr` を `encode_wide()` ベースでロスレスにクォート・結合し、
/// ヌル終端 UTF-16 バッファを生成する。
/// フォーマット: `<Action> "<WorkingDirectory>" "<AnchorPath>"\0`
#[cfg(windows)]
pub fn format_cli_args_wide(
    action: CrustAction,
    working_dir: &Path,
    anchor_path: &Path,
) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;

    let wd: Vec<u16> = working_dir.as_os_str().encode_wide().collect();
    let anchor: Vec<u16> = anchor_path.as_os_str().encode_wide().collect();

    let mut out = Vec::with_capacity(action.as_cli_arg().len() + wd.len() + anchor.len() + 12);
    out.extend(action.as_cli_arg().encode_utf16());
    out.push(b' ' as u16);
    push_quoted_windows_arg_wide(&mut out, &wd);
    out.push(b' ' as u16);
    push_quoted_windows_arg_wide(&mut out, &anchor);
    out.push(0);
    out
}

/// `C:\` のようなドライブ直下パスかを判定します。
fn is_drive_root_str(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// `server\share\` のように 2 要素と末尾 `\` のみからなる UNC ルート部かを判定します。
fn is_unc_share_root_str(s: &str) -> bool {
    let mut parts = s.split('\\');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(server), Some(share), Some(""), None) => !server.is_empty() && !share.is_empty(),
        _ => false,
    }
}

/// Windows のルートパス（ドライブ直下 `C:\`、UNC ルート `\\server\share\`、
/// 拡張パスルート `\\?\C:\` および `\\?\UNC\server\share\`）かを判定します。
fn is_windows_root_path(arg: &str) -> bool {
    if is_drive_root_str(arg) {
        return true;
    }
    if let Some(rest) = arg.strip_prefix(r"\\?\") {
        if rest
            .as_bytes()
            .get(..4)
            .is_some_and(|p| p.eq_ignore_ascii_case(br"UNC\"))
        {
            return is_unc_share_root_str(&rest[4..]);
        }
        return is_drive_root_str(rest);
    }
    if let Some(rest) = arg.strip_prefix(r"\\") {
        return is_unc_share_root_str(rest);
    }
    false
}

/// UTF-16 スライス版のドライブ直下判定（`C:\`）。
#[cfg(windows)]
fn is_drive_root_wide(s: &[u16]) -> bool {
    s.len() == 3
        && s[0] < 128
        && (s[0] as u8).is_ascii_alphabetic()
        && s[1] == b':' as u16
        && s[2] == b'\\' as u16
}

/// UTF-16 スライス版の UNC ルート部判定（`server\share\`）。
#[cfg(windows)]
fn is_unc_share_root_wide(s: &[u16]) -> bool {
    let bs = b'\\' as u16;
    let mut parts = s.split(|&c| c == bs);
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(server), Some(share), Some([]), None) => !server.is_empty() && !share.is_empty(),
        _ => false,
    }
}

/// UTF-16 スライス版の Windows ルートパス判定。
#[cfg(windows)]
fn is_windows_root_path_wide(arg: &[u16]) -> bool {
    const EXT_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];
    const UNC_PREFIX: [u16; 2] = [b'\\' as u16, b'\\' as u16];

    if is_drive_root_wide(arg) {
        return true;
    }
    if let Some(rest) = arg.strip_prefix(&EXT_PREFIX) {
        if rest.len() >= 4
            && rest[0] < 128
            && rest[1] < 128
            && rest[2] < 128
            && (rest[0] as u8).eq_ignore_ascii_case(&b'U')
            && (rest[1] as u8).eq_ignore_ascii_case(&b'N')
            && (rest[2] as u8).eq_ignore_ascii_case(&b'C')
            && rest[3] == b'\\' as u16
        {
            return is_unc_share_root_wide(&rest[4..]);
        }
        return is_drive_root_wide(rest);
    }
    if let Some(rest) = arg.strip_prefix(&UNC_PREFIX) {
        return is_unc_share_root_wide(rest);
    }
    false
}

/// Windows の CommandLineToArgvW ルールに準拠し、UTF-16 スライスをクォートして `out` に追記します。
#[cfg(windows)]
fn push_quoted_windows_arg_wide(out: &mut Vec<u16>, arg: &[u16]) {
    let bs = b'\\' as u16;
    let quote = b'"' as u16;

    let arg = if is_windows_root_path_wide(arg) {
        arg
    } else {
        let end = arg.iter().rposition(|&c| c != bs).map_or(0, |idx| idx + 1);
        &arg[..end]
    };

    out.push(quote);
    let mut backslashes = 0usize;
    for &ch in arg {
        if ch == bs {
            backslashes += 1;
        } else if ch == quote {
            for _ in 0..(backslashes * 2 + 1) {
                out.push(bs);
            }
            out.push(quote);
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push(bs);
            }
            out.push(ch);
            backslashes = 0;
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push(bs);
    }
    out.push(quote);
}

/// Windows の CommandLineToArgvW ルールに準拠した引数クォート。
/// ルートパス（`D:\`、`\\server\share\`、`\\?\C:\`、`\\?\UNC\server\share\`）以外は末尾の `\` をトリムし、
/// ルートパスは `"D:\\"` 等のようにエスケープする。
pub fn quote_windows_arg(arg: &str) -> String {
    let arg = if is_windows_root_path(arg) {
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
        assert_eq!(menu.command_count(), 5);
        assert_eq!(menu.find_action(0), Some(CrustAction::Clone));
        assert_eq!(menu.find_action(1), Some(CrustAction::Init));
        assert_eq!(menu.find_action(2), Some(CrustAction::GitConfig));
        assert_eq!(menu.find_action(3), Some(CrustAction::Settings));
        assert_eq!(menu.find_action(4), Some(CrustAction::About));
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
        assert_eq!(menu.command_count(), 14);
        assert_eq!(menu.find_action(0), Some(CrustAction::Changes));
        assert_eq!(menu.find_action(10), Some(CrustAction::Rename));
        assert_eq!(menu.find_action(11), Some(CrustAction::GitConfig));
        assert_eq!(menu.find_action(12), Some(CrustAction::Settings));
        assert_eq!(menu.find_action(13), Some(CrustAction::About));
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
            quote_windows_arg(r"\\server\share\"),
            r#""\\server\share\\""#
        );
        assert_eq!(quote_windows_arg(r"\\?\C:\"), r#""\\?\C:\\""#);
        assert_eq!(
            quote_windows_arg(r"\\?\UNC\server\share\"),
            r#""\\?\UNC\server\share\\""#
        );
        assert_eq!(
            quote_windows_arg(r"\\server\share\repo\"),
            r#""\\server\share\repo""#
        );
        assert_eq!(
            quote_windows_arg(r"C:\My Projects\repo\"),
            r#""C:\My Projects\repo""#
        );
        assert_eq!(
            quote_windows_arg(r#"C:\dir\a"b\c\"d"#),
            r#""C:\dir\a\"b\c\\\"d""#
        );
        // マルチバイト UTF-8 文字を含む拡張パスでスライス境界パニックしないこと
        assert_eq!(quote_windows_arg(r"\\?\ああ"), r#""\\?\ああ""#);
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

    #[cfg(windows)]
    #[test]
    fn test_format_cli_args_wide() {
        let to_string = |buf: Vec<u16>| {
            assert_eq!(buf.last(), Some(&0));
            String::from_utf16(&buf[..buf.len() - 1]).unwrap()
        };

        assert_eq!(
            to_string(format_cli_args_wide(
                CrustAction::Changes,
                Path::new(r"C:\"),
                Path::new(r"\\server\share\"),
            )),
            r#"changes "C:\\" "\\server\share\\""#
        );
        assert_eq!(
            to_string(format_cli_args_wide(
                CrustAction::Logs,
                Path::new(r"\\?\C:\"),
                Path::new(r"\\?\UNC\server\share\"),
            )),
            r#"logs "\\?\C:\\" "\\?\UNC\server\share\\""#
        );
        assert_eq!(
            to_string(format_cli_args_wide(
                CrustAction::Blame,
                Path::new(r"C:\My Projects\repo\"),
                Path::new(r#"C:\dir\a"b\c\"d"#),
            )),
            r#"blame "C:\My Projects\repo" "C:\dir\a\"b\c\\\"d""#
        );
    }
}
