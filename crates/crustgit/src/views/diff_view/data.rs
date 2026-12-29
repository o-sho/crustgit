//! Diff ビューアの非 UI ロジック（Git コマンド実行・外部ツール連携・差分計算・バッジ計算）。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;

use similar::{DiffOp, TextDiff};

use crate::encoding::{FileFormat, LineEnding, detect_and_decode};
use crate::git::command::strip_unc_prefix;
use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::output::decode_git_output;
use crate::git::repo::GitRepo;
use crate::i18n::{Lang, TextKey, tr};
use crate::settings::{AppSettings, DetectedTools, DiffMergeToolKind, detect_external_tools};

use super::{
    DiffLineKind, DiffLoadResult, DiffRequest, DiffRow, HeaderCellStyle, MAX_FILE_BYTES,
    MAX_LINE_CHARS, PaneFormatBadges, WORKING_TREE_REV,
};

/// 左右バイト列の取得・バイナリ/サイズ/行長ガード・差分計算を一括実行します。
pub(super) fn load_and_compute_diff(req: &DiffRequest) -> DiffLoadResult {
    // 1. 比較先（右側）のバイト列を取得
    let right_bytes = match fetch_revision_bytes(&req.working_dir, &req.right_rev, &req.path) {
        Ok(b) => b,
        Err(e) => return DiffLoadResult::Error(e),
    };
    // 2. 比較元（左側）のバイト列を取得（--remerge-diff 時はパッチ逆適用で仮想マージ元を復元）
    let left_bytes = if req.remerge_diff {
        match fetch_remerge_left_bytes(
            &req.working_dir,
            &req.right_rev,
            &req.path,
            req.old_path.as_deref(),
            &right_bytes,
        ) {
            Ok(b) => b,
            Err(e) => return DiffLoadResult::Error(e),
        }
    } else {
        let left_path = req.old_path.as_deref().unwrap_or(&req.path);
        match fetch_revision_bytes(&req.working_dir, &req.left_rev, left_path) {
            Ok(b) => b,
            Err(e) => return DiffLoadResult::Error(e),
        }
    };

    // 3. ファイルサイズ上限（5MB）ガード
    if left_bytes.len() > MAX_FILE_BYTES || right_bytes.len() > MAX_FILE_BYTES {
        return DiffLoadResult::SkippedLargeFile { badges: None };
    }

    // 新規追加・削除ファイル（EMPTY_TREE_HASH または 0 バイト）は空側として扱い、
    // 0 バイトに対する UTF-8/None 判定で反対側との誤ったエンコード差異警告を出さない
    let left_empty = req.left_rev == EMPTY_TREE_HASH || left_bytes.is_empty();
    let right_empty = req.right_rev == EMPTY_TREE_HASH || right_bytes.is_empty();

    // 左右独立でエンコード・改行コード・バイナリ判定を行う（Shift_JIS -> UTF-8 等に対応）
    let mut left_dec = detect_and_decode(&left_bytes);
    let mut right_dec = detect_and_decode(&right_bytes);

    // いずれか片方でもバイナリ判定された場合は差分計算を行わず終了
    if left_dec.format.is_binary || right_dec.format.is_binary {
        return DiffLoadResult::BinarySkipped;
    }

    // .gitattributes の working-tree-encoding 指定がある場合、Git 内部 Blob 側の判定エンコードを正規化
    if let Some(wte) = query_working_tree_encoding(&req.working_dir, &req.path) {
        if !left_empty && req.left_rev != WORKING_TREE_REV {
            left_dec.format.encoding = wte;
        }
        if !right_empty && req.right_rev != WORKING_TREE_REV {
            right_dec.format.encoding = wte;
        }
    }

    let badges =
        compute_pane_format_badges(&left_dec.format, left_empty, &right_dec.format, right_empty);

    // ミニファイ済みファイル等による UI 描画フリーズを防ぐため 10,000 文字超の行をガード
    if has_oversized_line(&left_dec.text) || has_oversized_line(&right_dec.text) {
        return DiffLoadResult::SkippedLargeFile {
            badges: Some(badges),
        };
    }

    let rows = build_diff_rows(&left_dec.text, &right_dec.text);
    DiffLoadResult::Ready {
        rows,
        badges,
        left_empty,
        right_empty,
    }
}

/// `git show --remerge-diff` のパッチを取得し、右側バイト列へ逆適用して仮想マージ元バイト列を復元します。
fn fetch_remerge_left_bytes(
    working_dir: &Path,
    merge_rev: &str,
    rel_path: &str,
    old_path: Option<&str>,
    right_bytes: &[u8],
) -> Result<Vec<u8>, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "show",
        "--remerge-diff",
        "--format=",
        "-p",
        "-U0",
        "--no-color",
        merge_rev,
        "--",
    ]);
    if let Some(old) = old_path {
        cmd.arg(old);
    }
    cmd.arg(rel_path);
    cmd.stdin(Stdio::null());
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git show --remerge-diff: {e}"))?;
    if !output.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &output,
            "git show --remerge-diff",
        ));
    }
    Ok(apply_reverse_unified_patch_for_path(
        right_bytes,
        &output.stdout,
        Some(rel_path),
    ))
}

/// unified diff パッチを右側（変更後）バイト列に逆適用して左側（変更前）バイト列を復元します。
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn apply_reverse_unified_patch(right_bytes: &[u8], patch_bytes: &[u8]) -> Vec<u8> {
    apply_reverse_unified_patch_for_path(right_bytes, patch_bytes, None)
}

/// 対象パス（指定時）に一致するセクションの unified diff ハンクのみを右側バイト列に逆適用します。
pub(super) fn apply_reverse_unified_patch_for_path(
    right_bytes: &[u8],
    patch_bytes: &[u8],
    target_path: Option<&str>,
) -> Vec<u8> {
    let right_lines: Vec<&[u8]> = right_bytes.split_inclusive(|&b| b == b'\n').collect();
    let patch_lines: Vec<&[u8]> = patch_bytes.split_inclusive(|&b| b == b'\n').collect();

    let mut out = Vec::with_capacity(right_bytes.len());
    let mut right_idx: usize = 0;
    let mut i: usize = 0;
    let mut in_target_file = true;

    while i < patch_lines.len() {
        let line = patch_lines[i];
        if let Some(target) = target_path {
            if line.starts_with(b"diff --git ") {
                in_target_file = diff_git_header_matches_path(line, target);
                i += 1;
                continue;
            }
            if !in_target_file {
                i += 1;
                continue;
            }
        }
        if let Some((old_count, new_start, new_count)) = parse_hunk_header(line) {
            let target_idx = if new_count == 0 {
                new_start.min(right_lines.len())
            } else {
                new_start.saturating_sub(1).min(right_lines.len())
            };
            while right_idx < target_idx {
                out.extend_from_slice(right_lines[right_idx]);
                right_idx += 1;
            }
            i += 1;

            let mut old_seen = 0usize;
            let mut new_seen = 0usize;
            while i < patch_lines.len() && (old_seen < old_count || new_seen < new_count) {
                let hline = patch_lines[i];
                if hline.starts_with(b"@@ ") {
                    break;
                } else if let Some(rest) = hline.strip_prefix(b"-") {
                    out.extend_from_slice(rest);
                    old_seen += 1;
                } else if hline.starts_with(b"+") {
                    if right_idx < right_lines.len() {
                        right_idx += 1;
                    }
                    new_seen += 1;
                } else if let Some(rest) = hline.strip_prefix(b" ") {
                    out.extend_from_slice(rest);
                    if right_idx < right_lines.len() {
                        right_idx += 1;
                    }
                    old_seen += 1;
                    new_seen += 1;
                } else if hline.starts_with(b"\\") {
                    // "\ No newline at end of file" はスキップ
                } else {
                    break;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }

    while right_idx < right_lines.len() {
        out.extend_from_slice(right_lines[right_idx]);
        right_idx += 1;
    }
    out
}

fn diff_git_header_matches_path(line: &[u8], target_path: &str) -> bool {
    let s = String::from_utf8_lossy(line);
    let trimmed = s.trim_end_matches(['\r', '\n']);
    let b_suffix = format!(" b/{target_path}");
    if trimmed.ends_with(&b_suffix) {
        return true;
    }
    let quoted_suffix = format!("\"b/{target_path}\"");
    trimmed.ends_with(&quoted_suffix)
}

/// `@@ -old_start(,old_count)? +new_start(,new_count)? @@` 形式のハンクヘッダをパースします。
fn parse_hunk_header(line: &[u8]) -> Option<(usize, usize, usize)> {
    let s = std::str::from_utf8(line).ok()?;
    let rest = s.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let ranges = &rest[..end];
    let mut parts = ranges.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;

    let old_count = match old_part.split_once(',') {
        Some((_, c)) => c.parse::<usize>().ok()?,
        None => 1,
    };
    let (new_start, new_count) = match new_part.split_once(',') {
        Some((st, c)) => (st.parse::<usize>().ok()?, c.parse::<usize>().ok()?),
        None => (new_part.parse::<usize>().ok()?, 1),
    };
    Some((old_count, new_start, new_count))
}

/// `.gitattributes` の `working-tree-encoding` 属性を取得し、`encoding_rs::Encoding` へ解決します。
fn query_working_tree_encoding(
    working_dir: &Path,
    rel_path: &str,
) -> Option<&'static encoding_rs::Encoding> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["check-attr", "working-tree-encoding", "--", rel_path])
        .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = decode_git_output(&out.stdout);
    let val = stdout
        .lines()
        .next()?
        .split(": working-tree-encoding:")
        .nth(1)?
        .trim();
    if val.is_empty() || matches!(val, "unspecified" | "unset" | "set") {
        return None;
    }
    encoding_rs::Encoding::for_label(val.as_bytes())
}

/// 指定リビジョン（または `WORKING_TREE` / `EMPTY_TREE_HASH`）から対象ファイルの生バイト列を取得します。
fn fetch_revision_bytes(working_dir: &Path, rev: &str, rel_path: &str) -> Result<Vec<u8>, String> {
    if rev == EMPTY_TREE_HASH {
        return Ok(Vec::new());
    }
    if rev == WORKING_TREE_REV {
        let safe_rel = crate::temp_files::validate_safe_rel_path(rel_path)?;
        let clean_dir = strip_unc_prefix(working_dir);
        let full = clean_dir.join(safe_rel);
        if !full.exists() {
            return Ok(Vec::new());
        }
        return std::fs::read(&full).map_err(|e| format!("Failed to read {}: {e}", full.display()));
    }

    let spec = format!("{rev}:{rel_path}");
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["cat-file", "-p", "--", &spec])
        .stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git cat-file: {e}"))?;
    if !out.status.success() {
        let stderr = decode_git_output(&out.stderr);
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("not a valid object name")
            || lower.contains("does not exist")
            || lower.contains("path")
        {
            return Ok(Vec::new());
        }
        return Err(crate::git::output::format_git_command_error(
            &out,
            "git cat-file",
        ));
    }
    Ok(out.stdout)
}

/// 1行の文字数が `MAX_LINE_CHARS` (10,000文字) を超える行が存在するかを判定します。
pub fn has_oversized_line(text: &str) -> bool {
    text.lines().any(|l| l.chars().count() > MAX_LINE_CHARS)
}

/// Diff 行テキストからタブ文字を半角スペース 4 つに展開し、制御文字を除去します。
///
/// Iced のテキスト描画では `\t` や制御文字が豆腐（□）として描画されるため、
/// `TextDiff::from_lines` による差分比較後に表示用テキストをサニタイズします。
pub(super) fn sanitize_diff_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        if ch == '\t' {
            out.push_str("    ");
        } else if !ch.is_control() {
            out.push(ch);
        }
    }
    out
}

/// `similar::TextDiff` を用いて Unified 1 ペイン用の `DiffRow` リストを構築します。
pub fn build_diff_rows(left_text: &str, right_text: &str) -> Vec<DiffRow> {
    let diff = TextDiff::from_lines(left_text, right_text);
    let left_lines: Vec<&str> = left_text.lines().collect();
    let right_lines: Vec<&str> = right_text.lines().collect();
    let mut rows = Vec::new();

    for op in diff.ops() {
        match *op {
            // 変更なし行: 左右両方の行番号を出力
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for i in 0..len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Equal,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
            // 削除行: 左側の行番号のみ出力
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                for i in 0..old_len {
                    let l_text = left_lines.get(old_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: None,
                        kind: DiffLineKind::Delete,
                        text: sanitize_diff_line(l_text),
                    });
                }
            }
            // 追加行: 右側の行番号のみ出力
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                for i in 0..new_len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: None,
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Insert,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
            // 置換ブロック: Unified 形式として削除行群を先に出力し、続けて追加行群を出力
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                for i in 0..old_len {
                    let l_text = left_lines.get(old_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: None,
                        kind: DiffLineKind::Delete,
                        text: sanitize_diff_line(l_text),
                    });
                }
                for i in 0..new_len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: None,
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Insert,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
        }
    }

    rows
}

/// 左右の `FileFormat` と空側フラグからペイン別のエンコード・改行コードバッジ情報を計算します。
pub fn compute_pane_format_badges(
    left: &FileFormat,
    left_empty: bool,
    right: &FileFormat,
    right_empty: bool,
) -> PaneFormatBadges {
    let (left_enc, left_eol) = if left_empty {
        ("-".to_string(), "-".to_string())
    } else {
        (
            format_encoding_name(left),
            format_line_ending_name(left.line_ending),
        )
    };
    let (right_enc, right_eol) = if right_empty {
        ("-".to_string(), "-".to_string())
    } else {
        (
            format_encoding_name(right),
            format_line_ending_name(right.line_ending),
        )
    };

    let both_non_empty = !left_empty && !right_empty;
    // 両側とも空でない場合のみエンコード・BOM 差異を Diff として強調する
    let enc_style =
        if both_non_empty && (left.encoding != right.encoding || left.has_bom != right.has_bom) {
            HeaderCellStyle::Diff
        } else {
            HeaderCellStyle::Normal
        };

    let eol_diff = both_non_empty && left.line_ending != right.line_ending;
    // 対象側が空でなく Mixed である場合は、左右に差分がなくても必ず Mixed（クリムゾン帯）を優先する
    let left_eol_style = if !left_empty && left.line_ending == LineEnding::Mixed {
        HeaderCellStyle::Mixed
    } else if eol_diff {
        HeaderCellStyle::Diff
    } else {
        HeaderCellStyle::Normal
    };
    let right_eol_style = if !right_empty && right.line_ending == LineEnding::Mixed {
        HeaderCellStyle::Mixed
    } else if eol_diff {
        HeaderCellStyle::Diff
    } else {
        HeaderCellStyle::Normal
    };

    PaneFormatBadges {
        left_enc,
        left_eol,
        right_enc,
        right_eol,
        left_enc_style: enc_style,
        right_enc_style: enc_style,
        left_eol_style,
        right_eol_style,
    }
}

/// `FileFormat` からヘッダーバッジ用のエンコード名文字列を生成します。
fn format_encoding_name(fmt: &FileFormat) -> String {
    if fmt.encoding == encoding_rs::UTF_8 {
        if fmt.has_bom {
            "UTF-8(BOM)".to_string()
        } else {
            "UTF-8".to_string()
        }
    } else if fmt.encoding == encoding_rs::SHIFT_JIS {
        "Shift_JIS".to_string()
    } else if fmt.encoding == encoding_rs::UTF_16LE {
        "UTF-16LE".to_string()
    } else if fmt.encoding == encoding_rs::UTF_16BE {
        "UTF-16BE".to_string()
    } else {
        fmt.encoding.name().to_string()
    }
}

/// `LineEnding` からヘッダーバッジ用の改行コード名文字列を生成します。
fn format_line_ending_name(eol: LineEnding) -> String {
    match eol {
        LineEnding::CrLf => "CRLF".to_string(),
        LineEnding::Lf => "LF".to_string(),
        LineEnding::Mixed => "Mixed".to_string(),
        LineEnding::None => "-".to_string(),
    }
}

/// 任意の `DiffRequest` を受け取り、外部 Diff ツール（VS Code / WinMerge）を直接起動します。
/// ツール未設定・未検出の場合は案内メッセージを `Some(String)` で返します。
pub fn launch_external_diff(req: &DiffRequest, lang: Lang) -> Option<String> {
    let settings = AppSettings::load();
    let detected = detect_external_tools();
    launch_external_diff_with(req, settings.tool_kind, &detected, lang)
}

/// 事前に取得済みの設定・検出済みツール情報を使用して外部 Diff ツールを起動します。
pub fn launch_external_diff_with(
    req: &DiffRequest,
    tool_kind: DiffMergeToolKind,
    detected: &DetectedTools,
    lang: Lang,
) -> Option<String> {
    // 1. 使用する外部ツールと実行ファイルパスを解決
    let (exe, tool_kind) = match tool_kind {
        DiffMergeToolKind::BuiltIn => {
            return Some(tr(lang, TextKey::ExternalToolNotConfigured).to_string());
        }
        DiffMergeToolKind::VsCode => {
            let Some(exe) = detected.vscode.clone() else {
                return Some(tr(lang, TextKey::VsCodeNotDetected).to_string());
            };
            (exe, DiffMergeToolKind::VsCode)
        }
        DiffMergeToolKind::WinMerge => {
            let Some(exe) = detected.winmerge.clone() else {
                return Some(tr(lang, TextKey::WinMergeNotDetected).to_string());
            };
            (exe, DiffMergeToolKind::WinMerge)
        }
    };

    // 2. UI スレッドをブロックしないよう別スレッドで一時ファイル生成とツール起動を行う
    let req = req.clone();
    thread::spawn(move || {
        let tmp_dir = crate::temp_files::diff_tmp_dir();
        if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
            crate::logger::log_line(
                "ERROR",
                &format!(
                    "Failed to create temp diff dir ({}): {e}",
                    tmp_dir.display()
                ),
            );
            return;
        }
        crate::temp_files::cleanup_old_files_in_dir(
            &tmp_dir,
            std::time::Duration::from_secs(24 * 60 * 60),
        );

        // 複数回の同時起動でも一時ファイル名が衝突しないよう PID + 連番を付与
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let pid = std::process::id();
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let left_rel = req.old_path.as_deref().unwrap_or(&req.path);
        let (left_path, left_is_readonly, right_path, right_is_readonly) =
            match resolve_external_diff_panes(&req, &tmp_dir, pid, seq) {
                Ok(panes) => panes,
                Err(e) => {
                    crate::logger::log_line("ERROR", &e);
                    return;
                }
            };

        let mut cmd = std::process::Command::new(&exe);
        match tool_kind {
            DiffMergeToolKind::VsCode => {
                cmd.arg("--wait")
                    .arg("--diff")
                    .arg(&left_path)
                    .arg(&right_path);
            }
            DiffMergeToolKind::WinMerge => {
                let dl = format_winmerge_pane_label(left_rel, &req.left_label);
                let dr = format_winmerge_pane_label(&req.path, &req.right_label);
                let args = build_winmerge_diff_args(left_is_readonly, right_is_readonly, &dl, &dr);
                cmd.args(args).arg(&left_path).arg(&right_path);
            }
            DiffMergeToolKind::BuiltIn => return,
        }
        if let Err(e) = cmd.spawn() {
            crate::logger::log_line(
                "ERROR",
                &format!(
                    "Failed to launch external diff tool ({}): {e}",
                    exe.display()
                ),
            );
        }
    });

    None
}

/// 外部 Diff の左右ペインのパスと読み取り専用フラグを解決します。
pub(super) fn resolve_external_diff_panes(
    req: &DiffRequest,
    tmp_dir: &Path,
    pid: u32,
    seq: usize,
) -> Result<(PathBuf, bool, PathBuf, bool), String> {
    let left_rel = req.old_path.as_deref().unwrap_or(&req.path);

    let (right_bytes_opt, right_path, right_is_readonly) = if req.right_rev == WORKING_TREE_REV {
        let wt_opt = crate::temp_files::validate_safe_rel_path(&req.path)
            .ok()
            .map(|safe| req.working_dir.join(safe))
            .filter(|wt| wt.is_file());
        if let Some(wt) = wt_opt {
            (None, wt, false)
        } else {
            let p = write_temp_diff_file_with_fallback(
                tmp_dir, &req.path, "right", pid, seq, "right", b"",
            )?;
            (Some(Vec::new()), p, true)
        }
    } else {
        let bytes =
            fetch_revision_bytes(&req.working_dir, &req.right_rev, &req.path).unwrap_or_default();
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, &req.path, "right", pid, seq, "right", &bytes,
        )?;
        (Some(bytes), p, true)
    };

    let (left_path, left_is_readonly) = if req.remerge_diff {
        let right_bytes = right_bytes_opt.unwrap_or_default();
        let bytes = fetch_remerge_left_bytes(
            &req.working_dir,
            &req.right_rev,
            &req.path,
            req.old_path.as_deref(),
            &right_bytes,
        )?;
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, left_rel, "left", pid, seq, "left", &bytes,
        )?;
        (p, true)
    } else if req.left_rev == WORKING_TREE_REV {
        let wt_opt = crate::temp_files::validate_safe_rel_path(left_rel)
            .ok()
            .map(|safe| req.working_dir.join(safe))
            .filter(|wt| wt.is_file());
        if let Some(wt) = wt_opt {
            (wt, false)
        } else {
            let p = write_temp_diff_file_with_fallback(
                tmp_dir, left_rel, "left", pid, seq, "left", b"",
            )?;
            (p, true)
        }
    } else {
        let bytes =
            fetch_revision_bytes(&req.working_dir, &req.left_rev, left_rel).unwrap_or_default();
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, left_rel, "left", pid, seq, "left", &bytes,
        )?;
        (p, true)
    };

    Ok((left_path, left_is_readonly, right_path, right_is_readonly))
}

/// WinMerge の `/dl`・`/dr` 用に `ファイル名 (リビジョンラベル)` 形式の表示文字列を組み立てます。
pub(super) fn format_winmerge_pane_label(raw_rel_path: &str, rev_label: &str) -> String {
    let file_name: String = raw_rel_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        rev_label.to_string()
    } else {
        format!("{trimmed} ({rev_label})")
    }
}

/// WinMerge 起動時のフラグ引数（`/e` `/u`、および必要に応じた `/wl` `/wr`、`/dl` `/dr`）を組み立てます。
pub(super) fn build_winmerge_diff_args(
    left_is_readonly: bool,
    right_is_readonly: bool,
    dl: &str,
    dr: &str,
) -> Vec<String> {
    let mut args = vec!["/e".to_string(), "/u".to_string()];
    if left_is_readonly {
        args.push("/wl".to_string());
    }
    if right_is_readonly {
        args.push("/wr".to_string());
    }
    args.push("/dl".to_string());
    args.push(dl.to_string());
    args.push("/dr".to_string());
    args.push(dr.to_string());
    args
}

/// 外部 Diff 用の一時ファイルを書き込み、読み取り専用属性を付与します。
///
/// Primary パス（ファイル名先頭 + `MAX_PATH` 制限内）で失敗した場合は最短フォールバック名で1回リトライします。
pub(super) fn write_temp_diff_file_with_fallback(
    tmp_dir: &Path,
    raw_rel_path: &str,
    side: &str,
    pid: u32,
    seq: usize,
    fallback_stem: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let primary = crate::temp_files::build_bounded_diff_temp_path(
        tmp_dir,
        raw_rel_path,
        side,
        pid,
        seq,
        fallback_stem,
    );
    let written = match std::fs::write(&primary, bytes) {
        Ok(()) => primary,
        Err(primary_err) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Primary temp diff file write failed ({}): {primary_err}; retrying with fallback name",
                    primary.display()
                ),
            );
            let fallback = crate::temp_files::fallback_diff_temp_path(tmp_dir, side, pid, seq);
            std::fs::write(&fallback, bytes)
                .map(|()| fallback.clone())
                .map_err(|fallback_err| {
                    format!(
                        "Failed to write temp diff file ({}) and fallback ({}): {primary_err} / {fallback_err}",
                        primary.display(),
                        fallback.display()
                    )
                })?
        }
    };

    match std::fs::metadata(&written) {
        Ok(meta) => {
            let mut perms = meta.permissions();
            perms.set_readonly(true);
            if let Err(e) = std::fs::set_permissions(&written, perms) {
                crate::logger::log_line(
                    "WARN",
                    &format!(
                        "Failed to set readonly on temp diff file ({}): {e}",
                        written.display()
                    ),
                );
            }
        }
        Err(e) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Failed to read metadata for temp diff file ({}): {e}",
                    written.display()
                ),
            );
        }
    }

    Ok(written)
}
