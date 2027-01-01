//! Microsoft Codicons (`codicon.ttf`) アイコン Unicode コードポイント定数。
//!
//! 全定数は `@vscode/codicons` の公式 `codicon.css` と一致し、
//! ユニットテストによって `codicon.ttf` の `cmap` テーブルとの整合性が検証されます。

// =========================================================================
// 1. リポジトリ・Git 基本操作（メニュー / ヘッダー / ボタン）
// =========================================================================

/// Clone: `repo-clone`
pub const CLONE: char = '\u{eb3e}';
/// Init Repo: `repo`
pub const REPO: char = '\u{ea62}';
/// Branch / Tag（作成・管理）: `git-branch`
pub const GIT_BRANCH: char = '\u{ec6f}';
/// Changes（変更一覧画面）: `git-branch-changes`
pub const GIT_BRANCH_STAGED_CHANGES: char = '\u{ec6c}';
/// Conflicts（競合・Unmerged）: `git-branch-conflicts`
pub const GIT_BRANCH_CONFLICTS: char = '\u{ec6e}';
/// Fetch（リモート取得）: `repo-fetch`
pub const CLOUD_DOWNLOAD: char = '\u{ec1d}';
/// Pull: `repo-pull`
pub const DOWNLOAD: char = '\u{eb40}';
/// Push: `repo-push`
pub const CLOUD_UPLOAD: char = '\u{eb41}';
/// Cleanup: `clear-all`
pub const CLEANUP: char = '\u{eabf}';
/// Submodules: `type-hierarchy-sub`
pub const SUBMODULES: char = '\u{ebba}';
/// Sparse Checkout: `checklist`
pub const SPARSE_CHECKOUT: char = '\u{eab3}';
/// Logs（履歴一覧）: `layers`
pub const LOG: char = '\u{ebd2}';
/// Blame: `search-sparkle`
pub const BLAME: char = '\u{ec50}';
/// Git Config: `terminal-git-bash`
pub const GIT_CONFIG: char = '\u{ec71}';
/// Settings: `settings-gear`
pub const SETTINGS: char = '\u{eb51}';
/// About / Info: `info`
pub const INFO: char = '\u{ea74}';

// =========================================================================
// 2. コミット・ブランチ・Stash・変更操作
// =========================================================================

/// Diff（差分表示）: `git-compare`
pub const DIFF: char = '\u{eafd}';
/// Ignored（無視ファイル）: `diff-ignored`
pub const DIFF_IGNORED: char = '\u{eadd}';
/// Merge: `git-merge`
pub const MERGE: char = '\u{eafe}';
/// Cherry-pick: `git-commit`
pub const GIT_COMMIT: char = '\u{eafc}';
/// Switch（ブランチ / Ref 切替）: `arrow-swap`
pub const SWAP_HORIZONTAL: char = '\u{ebcb}';
/// Tag（作成・削除）: `tag`
pub const TAG: char = '\u{ea66}';
/// Stash: `git-stash`
pub const STASH: char = '\u{ec26}';
/// Stash Apply: `git-stash-apply`
pub const STASH_APPLY: char = '\u{ec27}';
/// Stash Pop: `git-stash-pop`
pub const STASH_POP: char = '\u{ec28}';
/// Revert（変更取消・打ち消しコミット）: `discard`
pub const REVERT: char = '\u{eae2}';
/// Reset: `debug-restart`
pub const BACKUP_RESTORE: char = '\u{ead2}';
/// Stage（+）: `add`
pub const PLUS: char = '\u{ea60}';
/// Unstage / Indeterminate（-）: `remove`
pub const MINUS: char = '\u{eb3b}';
/// Delete / Drop: `trash`
pub const TRASH: char = '\u{ea81}';
/// Rename / Edit Message: `edit`
pub const PENCIL: char = '\u{ea73}';

// =========================================================================
// 3. 競合解決・確定
// =========================================================================

/// Resolve Current / 確定・現在ブランチ: `pass`
pub const CHECK: char = '\u{eba4}';
/// Resolve Ours（自分側）: `arrow-circle-left`
pub const ARROW_LEFT: char = '\u{ebfd}';
/// Resolve Theirs（相手側）: `arrow-circle-right`
pub const ARROW_RIGHT: char = '\u{ebfe}';

// =========================================================================
// 4. ロググラフ・バッジ・ステータス
// =========================================================================

/// Warning / Conflict / エラー: `warning`
pub const WARNING: char = '\u{ea6c}';
/// Remote 追跡・リモート参照: `cloud`
pub const GLOBE: char = '\u{ebaa}';
/// Local HEAD 先端: `location`
pub const PIN: char = '\u{eb1a}';
/// 本流通常コミット（Logs グラフ）: `circle-large-filled`
pub const COMMIT_MAINLINE: char = '\u{ebb4}';
/// 本流マージコミット（Logs グラフ）: `circle-large`
pub const COMMIT_MERGE_MAINLINE: char = '\u{ebb5}';
/// 本線外通常コミット（Logs グラフ）: `circle-filled`
pub const COMMIT_MERGED: char = '\u{ea71}';
/// 本線外マージコミット（Logs グラフ）: `circle`
pub const COMMIT_MERGE_MERGED: char = '\u{eabc}';

// =========================================================================
// 5. ファイル・フォルダ・ユーティリティ UI
// =========================================================================

/// Open / Open in Explorer / フォルダ（開）: `folder-opened`
pub const FOLDER_OPEN: char = '\u{eaf7}';
/// フォルダ（閉）: `folder`
pub const FOLDER: char = '\u{ea83}';
/// Open / フォルダ（互換エイリアス）: `folder`
pub const FILE_DIRECTORY: char = '\u{ea83}';
/// ファイル: `file-text`
pub const FILE: char = '\u{ec5e}';
/// Copy: `copy`
pub const CONTENT_COPY: char = '\u{ebcc}';
/// Export: `share`
pub const EXPORT: char = '\u{ec25}';
/// Refresh: `refresh`
pub const REFRESH: char = '\u{eb37}';
/// Message History: `history`
pub const HISTORY: char = '\u{ea82}';
/// Help / Tooltip: `question`
pub const HELP: char = '\u{eb32}';
/// 日付範囲選択（Logs 画面）: `calendar`
pub const CALENDAR_RANGE: char = '\u{eab0}';
/// カレンダー選択: `calendar`
pub const CALENDAR: char = '\u{eab0}';
/// 閉じる / クリア: `close`
pub const CLOSE: char = '\u{eab8}';

// =========================================================================
// 6. 矢印・ツリー展開
// =========================================================================

/// ツリー展開（下）: `chevron-down`
pub const CARET_DOWN: char = '\u{eab4}';
/// ツリー折りたたみ（右）: `chevron-right`
pub const CARET_RIGHT: char = '\u{eab6}';
/// 上矢印: `chevron-up`
pub const CHEVRON_UP: char = '\u{eab7}';
/// 下矢印: `chevron-down`
pub const CHEVRON_DOWN: char = '\u{eab4}';

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CODICON_FONT_BYTES;

    fn read_u16(data: &[u8], offset: usize) -> u16 {
        u16::from_be_bytes([data[offset], data[offset + 1]])
    }

    fn read_u32(data: &[u8], offset: usize) -> u32 {
        u32::from_be_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ])
    }

    /// OpenType `cmap` テーブルから全コードポイントのマッピングを確認します。
    fn has_glyph_in_ttf(ttf: &[u8], ch: char) -> bool {
        let code = ch as u32;
        let num_tables = read_u16(ttf, 4) as usize;
        let mut cmap_offset = None;
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &ttf[rec..rec + 4] == b"cmap" {
                cmap_offset = Some(read_u32(ttf, rec + 8) as usize);
                break;
            }
        }
        let cmap_off = cmap_offset.expect("cmap table not found in codicon.ttf");
        let num_subtables = read_u16(ttf, cmap_off + 2) as usize;

        for i in 0..num_subtables {
            let rec = cmap_off + 4 + i * 8;
            let subtable_off = cmap_off + read_u32(ttf, rec + 4) as usize;
            let format = read_u16(ttf, subtable_off);

            if format == 4 && code <= 0xFFFF {
                let seg_count = (read_u16(ttf, subtable_off + 6) / 2) as usize;
                let end_codes_off = subtable_off + 14;
                let start_codes_off = end_codes_off + seg_count * 2 + 2;
                let id_delta_off = start_codes_off + seg_count * 2;
                let id_range_off = id_delta_off + seg_count * 2;

                for seg in 0..seg_count {
                    let end_code = read_u16(ttf, end_codes_off + seg * 2) as u32;
                    let start_code = read_u16(ttf, start_codes_off + seg * 2) as u32;
                    if code >= start_code && code <= end_code {
                        let range_offset = read_u16(ttf, id_range_off + seg * 2) as usize;
                        if range_offset == 0 {
                            let delta = read_u16(ttf, id_delta_off + seg * 2) as i16 as i32;
                            let glyph_id = ((code as i32 + delta) & 0xFFFF) as u16;
                            if glyph_id != 0 {
                                return true;
                            }
                        } else {
                            let glyph_addr = id_range_off
                                + seg * 2
                                + range_offset
                                + ((code - start_code) as usize) * 2;
                            let glyph_id = read_u16(ttf, glyph_addr);
                            if glyph_id != 0 {
                                return true;
                            }
                        }
                    }
                }
            } else if format == 12 {
                let num_groups = read_u32(ttf, subtable_off + 12) as usize;
                for g in 0..num_groups {
                    let rec_off = subtable_off + 16 + g * 12;
                    let start = read_u32(ttf, rec_off);
                    let end = read_u32(ttf, rec_off + 4);
                    let start_gid = read_u32(ttf, rec_off + 8);
                    if code >= start && code <= end && (start_gid + (code - start)) != 0 {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[test]
    fn all_codicon_codepoints_exist_in_ttf() {
        let all: &[(&str, char)] = &[
            ("CLONE", CLONE),
            ("REPO", REPO),
            ("GIT_BRANCH", GIT_BRANCH),
            ("GIT_BRANCH_STAGED_CHANGES", GIT_BRANCH_STAGED_CHANGES),
            ("GIT_BRANCH_CONFLICTS", GIT_BRANCH_CONFLICTS),
            ("CLOUD_DOWNLOAD", CLOUD_DOWNLOAD),
            ("DOWNLOAD", DOWNLOAD),
            ("CLOUD_UPLOAD", CLOUD_UPLOAD),
            ("CLEANUP", CLEANUP),
            ("SUBMODULES", SUBMODULES),
            ("SPARSE_CHECKOUT", SPARSE_CHECKOUT),
            ("LOG", LOG),
            ("BLAME", BLAME),
            ("GIT_CONFIG", GIT_CONFIG),
            ("SETTINGS", SETTINGS),
            ("INFO", INFO),
            ("DIFF", DIFF),
            ("DIFF_IGNORED", DIFF_IGNORED),
            ("MERGE", MERGE),
            ("GIT_COMMIT", GIT_COMMIT),
            ("SWAP_HORIZONTAL", SWAP_HORIZONTAL),
            ("TAG", TAG),
            ("STASH", STASH),
            ("STASH_APPLY", STASH_APPLY),
            ("STASH_POP", STASH_POP),
            ("REVERT", REVERT),
            ("BACKUP_RESTORE", BACKUP_RESTORE),
            ("PLUS", PLUS),
            ("MINUS", MINUS),
            ("TRASH", TRASH),
            ("PENCIL", PENCIL),
            ("CHECK", CHECK),
            ("ARROW_LEFT", ARROW_LEFT),
            ("ARROW_RIGHT", ARROW_RIGHT),
            ("WARNING", WARNING),
            ("GLOBE", GLOBE),
            ("PIN", PIN),
            ("COMMIT_MAINLINE", COMMIT_MAINLINE),
            ("COMMIT_MERGE_MAINLINE", COMMIT_MERGE_MAINLINE),
            ("COMMIT_MERGED", COMMIT_MERGED),
            ("COMMIT_MERGE_MERGED", COMMIT_MERGE_MERGED),
            ("FOLDER_OPEN", FOLDER_OPEN),
            ("FOLDER", FOLDER),
            ("FILE_DIRECTORY", FILE_DIRECTORY),
            ("FILE", FILE),
            ("CONTENT_COPY", CONTENT_COPY),
            ("EXPORT", EXPORT),
            ("REFRESH", REFRESH),
            ("HISTORY", HISTORY),
            ("HELP", HELP),
            ("CALENDAR_RANGE", CALENDAR_RANGE),
            ("CALENDAR", CALENDAR),
            ("CLOSE", CLOSE),
            ("CARET_DOWN", CARET_DOWN),
            ("CARET_RIGHT", CARET_RIGHT),
            ("CHEVRON_UP", CHEVRON_UP),
            ("CHEVRON_DOWN", CHEVRON_DOWN),
        ];

        for &(name, ch) in all {
            assert!(
                has_glyph_in_ttf(CODICON_FONT_BYTES, ch),
                "Codicon glyph missing in codicon.ttf for {name} (U+{:04X})",
                ch as u32
            );
        }
    }
}
