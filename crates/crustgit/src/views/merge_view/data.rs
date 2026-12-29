//! 内蔵簡易 Merge ビューアのファイル I/O・Git 連携・パース・エンコード処理。

use std::fs;
use std::process::Stdio;

use encoding_rs::{SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};

use crate::encoding::{FileFormat, LineEnding, detect_and_decode};
use crate::git::command::strip_unc_prefix;
use crate::git::output::format_git_command_error;
use crate::git::repo::GitRepo;
use crate::logger;

use super::{ConflictResolution, MAX_FILE_BYTES, MergeChunk, MergeViewApp};

impl MergeViewApp {
    /// ディスク上の対象ファイルを再読込し、エンコード判定とコンフリクトパースを行います。
    pub(super) fn reload_file(&mut self) {
        let safe_rel = match crate::temp_files::validate_safe_rel_path(&self.rel_path) {
            Ok(p) => p,
            Err(e) => {
                self.load_error = Some(format!("Rejected unsafe path: {e}"));
                return;
            }
        };
        let clean_dir = strip_unc_prefix(&self.working_dir);
        let full_path = clean_dir.join(safe_rel);
        match fs::read(&full_path) {
            Ok(bytes) => {
                if bytes.len() > MAX_FILE_BYTES {
                    self.is_large_file = true;
                    self.has_malformed_conflict = false;
                    self.chunks.clear();
                    self.conflict_display_cache.clear();
                    self.manual_editors.clear();
                    self.format = None;
                    self.encoding_badge.clear();
                    self.load_error = None;
                    self.scroll_offset_y = 0.0;
                    self.rebuild_layout_cache();
                    return;
                }
                self.is_large_file = false;
                let (chunks, malformed, format) = parse_conflict_bytes(&bytes);
                self.encoding_badge = format_file_badge(&format);
                self.chunks = chunks;
                self.manual_editors.clear();
                self.has_malformed_conflict = malformed;
                self.format = Some(format);
                self.load_error = None;
                self.active_conflict_cursor = 0;
                self.scroll_offset_y = 0.0;
                self.rebuild_conflict_display_cache();
                self.rebuild_layout_cache();
            }
            Err(e) => {
                self.load_error = Some(format!("Failed to read {}: {e}", full_path.display()));
            }
        }
    }

    /// `git checkout --conflict=zdiff3 -- <rel_path>` を実行して Base 付きで再読込します。
    pub(super) fn reload_with_zdiff3(&mut self) {
        if let Err(e) = crate::temp_files::validate_safe_rel_path(&self.rel_path) {
            self.action_error = Some(format!("Rejected unsafe path: {e}"));
            return;
        }
        let mut cmd = GitRepo::new(&self.working_dir).command(false);
        cmd.args(["checkout", "--conflict=zdiff3", "--", &self.rel_path])
            .stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() => {
                self.reload_file();
            }
            Ok(out) => {
                self.action_error = Some(format_git_command_error(
                    &out,
                    "git checkout --conflict=zdiff3",
                ));
            }
            Err(e) => {
                self.action_error = Some(format!("Failed to run git checkout: {e}"));
            }
        }
    }

    /// 解決済みテキストを元のエンコード・BOM・改行コードで書き戻し、`git add` を実行します。
    pub(super) fn save_and_stage(&mut self) -> bool {
        let Some(fmt) = &self.format else {
            return false;
        };
        let merged_text = assemble_merged_text(&self.chunks, fmt);
        let bytes = match encode_with_format(&merged_text, fmt) {
            Ok(b) => b,
            Err(e) => {
                self.action_error = Some(e);
                return false;
            }
        };

        let safe_rel = match crate::temp_files::validate_safe_rel_path(&self.rel_path) {
            Ok(p) => p,
            Err(e) => {
                self.action_error = Some(format!("Rejected unsafe path: {e}"));
                return false;
            }
        };
        let clean_dir = strip_unc_prefix(&self.working_dir);
        let full_path = clean_dir.join(safe_rel);
        if let Err(e) = fs::write(&full_path, &bytes) {
            self.action_error = Some(format!("Failed to write {}: {e}", full_path.display()));
            return false;
        }

        let mut cmd = GitRepo::new(&self.working_dir).command(false);
        cmd.args(["add", "--", &self.rel_path]).stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() => {
                logger::log_line("MERGE_VIEW", &format!("Saved & staged {}", self.rel_path));
                true
            }
            Ok(out) => {
                self.action_error = Some(format_git_command_error(&out, "git add"));
                false
            }
            Err(e) => {
                self.action_error = Some(format!("Failed to run git add: {e}"));
                false
            }
        }
    }
}

/// 行途中に連結された `>>>>>>>` マーカー（後ろがスペースまたは行末）を検出します。
fn find_inline_theirs_marker(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let marker = b">>>>>>>";
    let mut pos = 1usize;
    while pos + marker.len() <= line.len() {
        if let Some(rel) = line[pos..].windows(marker.len()).position(|w| w == marker) {
            let idx = pos + rel;
            let after = &line[idx + marker.len()..];
            if after.is_empty() || after.starts_with(b" ") {
                return Some((&line[..idx], after));
            }
            pos = idx + 1;
        } else {
            break;
        }
    }
    None
}

/// セクションのバイト行スライス群を `\n` で結合して個別にデコードします。
fn decode_section_lines(lines: &[&[u8]]) -> (Vec<String>, Option<FileFormat>, bool) {
    if lines.is_empty() {
        return (Vec::new(), None, false);
    }
    let total_len: usize =
        lines.iter().map(|l| l.len()).sum::<usize>() + lines.len().saturating_sub(1);
    let mut joined = Vec::with_capacity(total_len);
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            joined.push(b'\n');
        }
        joined.extend_from_slice(line);
    }
    let dec = detect_and_decode(&joined);
    let decoded_lines = dec.text.split('\n').map(|s| s.to_string()).collect();
    let is_lossy = dec.format.is_lossy;
    (decoded_lines, Some(dec.format), is_lossy)
}

/// 行途中に連結された `>>>>>>>` マーカー（後ろがスペースまたは行末）を文字列から検出します。
fn find_inline_theirs_marker_str(line: &str) -> Option<(&str, &str)> {
    let marker = ">>>>>>>";
    let mut pos = line.chars().next().map_or(0, char::len_utf8);
    while pos + marker.len() <= line.len() {
        if let Some(rel) = line[pos..].find(marker) {
            let idx = pos + rel;
            let after = &line[idx + marker.len()..];
            if after.is_empty() || after.starts_with(' ') {
                return Some((&line[..idx], after));
            }
            pos = idx + 1;
        } else {
            break;
        }
    }
    None
}

/// デコード済みテキスト（UTF-16 経路）からコンフリクトマーカーを分割し、
/// 元の `FileFormat` を保持したまま `(Vec<MergeChunk>, has_malformed, FileFormat)` を返します。
fn parse_conflict_text(text: &str, format: FileFormat) -> (Vec<MergeChunk>, bool, FileFormat) {
    let mut chunks = Vec::new();
    let mut normal_lines: Vec<String> = Vec::new();
    let mut normal_start = 1usize;
    let mut conflict_idx = 0usize;
    let mut has_malformed = false;

    let mut raw_lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        raw_lines.pop();
    }
    let lines: Vec<&str> = raw_lines
        .into_iter()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line.strip_prefix("<<<<<<<") {
            if !normal_lines.is_empty() {
                chunks.push(MergeChunk::Normal {
                    start_line: normal_start,
                    lines: std::mem::take(&mut normal_lines),
                });
            }
            let ours_label = rest.trim().to_string();
            let mut ours: Vec<String> = Vec::new();
            let mut base: Option<Vec<String>> = None;
            let mut theirs: Vec<String> = Vec::new();
            let mut theirs_label = String::new();
            let mut section = 0u8; // 0: ours, 1: base, 2: theirs
            let mut found_end = false;
            i += 1;

            while i < lines.len() {
                let cur = lines[i];
                if cur.starts_with("|||||||") && section == 0 {
                    base = Some(Vec::new());
                    section = 1;
                } else if cur.starts_with("=======") && section != 2 {
                    section = 2;
                } else if let Some(t_rest) = cur.strip_prefix(">>>>>>>") {
                    theirs_label = t_rest.trim().to_string();
                    found_end = true;
                    i += 1;
                    break;
                } else if section == 2 {
                    if let Some((before, t_rest)) = find_inline_theirs_marker_str(cur) {
                        theirs.push(before.to_string());
                        theirs_label = t_rest.trim().to_string();
                        found_end = true;
                        i += 1;
                        break;
                    }
                    theirs.push(cur.to_string());
                } else {
                    match section {
                        0 => ours.push(cur.to_string()),
                        1 => {
                            if let Some(b) = base.as_mut() {
                                b.push(cur.to_string());
                            }
                        }
                        _ => theirs.push(cur.to_string()),
                    }
                }
                i += 1;
            }

            if !found_end {
                has_malformed = true;
            }

            conflict_idx += 1;
            chunks.push(MergeChunk::Conflict {
                index: conflict_idx,
                ours_label,
                theirs_label,
                ours,
                base,
                theirs,
                resolution: None,
            });
            normal_start = i + 1;
        } else {
            if normal_lines.is_empty() {
                normal_start = i + 1;
            }
            normal_lines.push(line.to_string());
            i += 1;
        }
    }

    if !normal_lines.is_empty() {
        chunks.push(MergeChunk::Normal {
            start_line: normal_start,
            lines: normal_lines,
        });
    }

    (chunks, has_malformed, format)
}

/// 生バイト列からコンフリクトマーカーを分割し、セクション別にデコードして `(Vec<MergeChunk>, has_malformed, FileFormat)` を返します。
pub fn parse_conflict_bytes(bytes: &[u8]) -> (Vec<MergeChunk>, bool, FileFormat) {
    let is_utf16_bom = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if is_utf16_bom || bytes.contains(&0) {
        let decoded = detect_and_decode(bytes);
        if (decoded.format.encoding == UTF_16LE || decoded.format.encoding == UTF_16BE)
            && !decoded.format.is_binary
        {
            return parse_conflict_text(&decoded.text, decoded.format);
        }
    }

    let mut chunks = Vec::new();
    let mut normal_lines: Vec<&[u8]> = Vec::new();
    let mut normal_start = 1usize;
    let mut conflict_idx = 0usize;
    let mut has_malformed = false;
    let mut any_lossy = false;
    let mut normal_format: Option<FileFormat> = None;
    let mut ours_format: Option<FileFormat> = None;

    let mut raw_lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').collect();
    if bytes.ends_with(b"\n") {
        raw_lines.pop();
    }
    let lines: Vec<&[u8]> = raw_lines
        .into_iter()
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .collect();

    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line.strip_prefix(b"<<<<<<<") {
            if !normal_lines.is_empty() {
                let (decoded, fmt, lossy) = decode_section_lines(&normal_lines);
                any_lossy |= lossy;
                if normal_format.is_none() {
                    normal_format = fmt;
                }
                normal_lines.clear();
                chunks.push(MergeChunk::Normal {
                    start_line: normal_start,
                    lines: decoded,
                });
            }
            let ours_label = detect_and_decode(rest).text.trim().to_string();
            let mut ours_bytes: Vec<&[u8]> = Vec::new();
            let mut base_bytes: Option<Vec<&[u8]>> = None;
            let mut theirs_bytes: Vec<&[u8]> = Vec::new();
            let mut theirs_label = String::new();
            let mut section = 0u8; // 0: ours, 1: base, 2: theirs
            let mut found_end = false;
            i += 1;

            while i < lines.len() {
                let cur = lines[i];
                if cur.starts_with(b"|||||||") && section == 0 {
                    base_bytes = Some(Vec::new());
                    section = 1;
                } else if cur.starts_with(b"=======") && section != 2 {
                    section = 2;
                } else if let Some(t_rest) = cur.strip_prefix(b">>>>>>>") {
                    theirs_label = detect_and_decode(t_rest).text.trim().to_string();
                    found_end = true;
                    i += 1;
                    break;
                } else if section == 2 {
                    if let Some((before, t_rest)) = find_inline_theirs_marker(cur) {
                        theirs_bytes.push(before);
                        theirs_label = detect_and_decode(t_rest).text.trim().to_string();
                        found_end = true;
                        i += 1;
                        break;
                    }
                    theirs_bytes.push(cur);
                } else {
                    match section {
                        0 => ours_bytes.push(cur),
                        1 => {
                            if let Some(b) = base_bytes.as_mut() {
                                b.push(cur);
                            }
                        }
                        _ => theirs_bytes.push(cur),
                    }
                }
                i += 1;
            }

            if !found_end {
                has_malformed = true;
            }

            let (ours, o_fmt, o_lossy) = decode_section_lines(&ours_bytes);
            any_lossy |= o_lossy;
            if ours_format.is_none() {
                ours_format = o_fmt;
            }

            let base = base_bytes.map(|b_lines| {
                let (decoded, _, b_lossy) = decode_section_lines(&b_lines);
                any_lossy |= b_lossy;
                decoded
            });

            let (theirs, _, t_lossy) = decode_section_lines(&theirs_bytes);
            any_lossy |= t_lossy;

            conflict_idx += 1;
            chunks.push(MergeChunk::Conflict {
                index: conflict_idx,
                ours_label,
                theirs_label,
                ours,
                base,
                theirs,
                resolution: None,
            });
            normal_start = i + 1;
        } else {
            if normal_lines.is_empty() {
                normal_start = i + 1;
            }
            normal_lines.push(line);
            i += 1;
        }
    }

    if !normal_lines.is_empty() {
        let (decoded, fmt, lossy) = decode_section_lines(&normal_lines);
        any_lossy |= lossy;
        if normal_format.is_none() {
            normal_format = fmt;
        }
        chunks.push(MergeChunk::Normal {
            start_line: normal_start,
            lines: decoded,
        });
    }

    let mut format = normal_format
        .or(ours_format)
        .unwrap_or_else(|| detect_and_decode(bytes).format);
    format.is_lossy = any_lossy;

    (chunks, has_malformed, format)
}

/// 標準および `diff3`/`zdiff3` 形式のコンフリクトマーカーをパースして `(Vec<MergeChunk>, has_malformed)` を返します。
#[cfg(test)]
pub fn parse_conflict_chunks(text: &str) -> (Vec<MergeChunk>, bool) {
    let (chunks, has_malformed, _) = parse_conflict_bytes(text.as_bytes());
    (chunks, has_malformed)
}

/// 解決済みチャンク列を結合し、元の改行コード・末尾改行有無を復元した文字列を生成します。
pub fn assemble_merged_text(chunks: &[MergeChunk], format: &FileFormat) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    for chunk in chunks {
        match chunk {
            MergeChunk::Normal { lines, .. } => {
                out_lines.extend(lines.iter().cloned());
            }
            MergeChunk::Conflict {
                ours,
                theirs,
                resolution,
                ..
            } => match resolution {
                Some(ConflictResolution::Ours) => out_lines.extend(ours.iter().cloned()),
                Some(ConflictResolution::Theirs) => out_lines.extend(theirs.iter().cloned()),
                Some(ConflictResolution::Both) => {
                    out_lines.extend(ours.iter().cloned());
                    out_lines.extend(theirs.iter().cloned());
                }
                Some(ConflictResolution::Manual(text)) => {
                    for l in text.lines() {
                        out_lines.push(l.trim_end_matches('\r').to_string());
                    }
                }
                None => {}
            },
        }
    }

    let eol = match format.line_ending {
        LineEnding::CrLf => "\r\n",
        LineEnding::Lf | LineEnding::None => "\n",
        // Mixed 時は多数派の改行コード（同数時は LF）へフォールバックして安全に書き戻す
        LineEnding::Mixed => match format.dominant_line_ending {
            LineEnding::CrLf => "\r\n",
            _ => "\n",
        },
    };
    let mut joined = out_lines.join(eol);
    if format.has_trailing_newline && !joined.is_empty() {
        joined.push_str(eol);
    }
    joined
}

/// 文字列を元のエンコード・BOM 情報に従ってバイト列へ変換します。
pub fn encode_with_format(text: &str, format: &FileFormat) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    if format.has_bom {
        if format.encoding == UTF_8 {
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        } else if format.encoding == UTF_16LE {
            out.extend_from_slice(&[0xFF, 0xFE]);
        } else if format.encoding == UTF_16BE {
            out.extend_from_slice(&[0xFE, 0xFF]);
        }
    }

    if format.encoding == UTF_8 {
        out.extend_from_slice(text.as_bytes());
        return Ok(out);
    }
    if format.encoding == UTF_16LE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        return Ok(out);
    }
    if format.encoding == UTF_16BE {
        for u in text.encode_utf16() {
            out.extend_from_slice(&u.to_be_bytes());
        }
        return Ok(out);
    }
    if format.encoding == SHIFT_JIS {
        let (cow, _, had_unmappable) = SHIFT_JIS.encode(text);
        if had_unmappable {
            return Err(
                "Text contains characters that cannot be encoded in Shift_JIS (CP932).".to_string(),
            );
        }
        out.extend_from_slice(&cow);
        return Ok(out);
    }

    let (cow, _, had_unmappable) = format.encoding.encode(text);
    if had_unmappable {
        return Err(format!(
            "Text contains characters that cannot be encoded in {}.",
            format.encoding.name()
        ));
    }
    out.extend_from_slice(&cow);
    Ok(out)
}

/// ファイルの文字コード・BOM・改行コードからヘッダー表示用のバッジ文字列（例: `"UTF-8 / CRLF"`）を生成します。
fn format_file_badge(fmt: &FileFormat) -> String {
    let enc = if fmt.encoding == UTF_8 {
        if fmt.has_bom { "UTF-8(BOM)" } else { "UTF-8" }
    } else if fmt.encoding == SHIFT_JIS {
        "Shift_JIS"
    } else if fmt.encoding == UTF_16LE {
        "UTF-16LE"
    } else if fmt.encoding == UTF_16BE {
        "UTF-16BE"
    } else {
        fmt.encoding.name()
    };
    let eol = match fmt.line_ending {
        LineEnding::CrLf => "CRLF",
        LineEnding::Lf => "LF",
        LineEnding::Mixed => "Mixed",
        LineEnding::None => "-",
    };
    format!("[{enc}/{eol}]")
}
