//! 内蔵 Blame 画面の非 UI ロジック（`git blame --porcelain` 実行・パース・ヒートマップ・検索）。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;

use encoding_rs::Encoding;

use crate::encoding::{FileFormat, detect_and_decode};
use crate::git::command::strip_unc_prefix;
use crate::git::output::format_git_command_error;
use crate::git::repo::GitRepo;
use crate::git::validate::validate_revision_arg;
use crate::temp_files::validate_safe_rel_path;
use crate::views::diff_view::{MAX_FILE_BYTES, MAX_LINE_CHARS, has_oversized_line};

/// 未コミット行に割り当てられる 40 桁ゼロハッシュ。
pub const UNCOMMITTED_HASH: &str = "0000000000000000000000000000000000000000";

/// Blame 出力内のコミットメタ情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameCommitMeta {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub author_time: i64,
    /// `author-tz` ヘッダの秒単位オフセット（パース失敗時は `0`）。
    pub author_tz: i32,
    pub summary: String,
    /// `filename <path>` ヘッダの値。
    pub filename: String,
    /// リネーム追従用の親コミットと旧パス `(previous_hash, previous_path)`。
    pub previous: Option<(String, String)>,
    pub is_uncommitted: bool,
}

/// Blame 出力の 1 行分のデータ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlameLine {
    /// 最終ファイル上の行番号（1 始まり）。
    pub final_line: usize,
    /// 元コミット上の行番号（1 始まり）。
    pub orig_line: usize,
    pub commit_hash: String,
    /// デコード・サニタイズ済みの本文テキスト。
    pub text: String,
    /// 連続する同一コミット行グループの先頭行かどうか。
    pub is_group_head: bool,
}

/// Blame 読み込み結果。
#[derive(Debug, Clone)]
pub enum BlameLoadResult {
    Ready {
        lines: Vec<BlameLine>,
        commits: HashMap<String, BlameCommitMeta>,
        format: FileFormat,
        heat_buckets: HashMap<String, u8>,
        max_chars: usize,
    },
    SkippedLargeFile,
    SkippedBinary,
    SkippedOversizedLine,
    Error(String),
}

/// 軽量検索の状態。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlameFindState {
    pub query: String,
    pub match_lines: Vec<usize>,
    pub active_cursor: usize,
    pub has_jumped: bool,
}

/// 指定ファイル（作業ツリーまたは指定リビジョン）の Blame を同期的に読み込みます。
pub fn load_blame_sync(working_dir: &Path, rel_path: &str, rev: Option<&str>) -> BlameLoadResult {
    let safe_rel = match validate_safe_rel_path(rel_path) {
        Ok(p) => p,
        Err(e) => return BlameLoadResult::Error(e),
    };
    if let Some(r) = rev
        && let Err(e) = validate_revision_arg(r)
    {
        return BlameLoadResult::Error(e.to_string());
    }

    let target_bytes = match rev {
        None => {
            let clean_dir = strip_unc_prefix(working_dir);
            let full = clean_dir.join(&safe_rel);
            match std::fs::read(&full) {
                Ok(b) => b,
                Err(e) => {
                    return BlameLoadResult::Error(format!(
                        "Failed to read {}: {e}",
                        full.display()
                    ));
                }
            }
        }
        Some(r) => {
            let spec = format!("{r}:{rel_path}");
            let mut cmd = GitRepo::new(working_dir).command(false);
            cmd.args(["cat-file", "-p", "--", &spec])
                .stdin(Stdio::null());
            let out = match cmd.output() {
                Ok(o) => o,
                Err(e) => {
                    return BlameLoadResult::Error(format!("Failed to run git cat-file: {e}"));
                }
            };
            if !out.status.success() {
                return BlameLoadResult::Error(format_git_command_error(&out, "git cat-file"));
            }
            out.stdout
        }
    };

    if target_bytes.len() > MAX_FILE_BYTES {
        return BlameLoadResult::SkippedLargeFile;
    }

    let decoded = detect_and_decode(&target_bytes);
    if decoded.format.is_binary {
        return BlameLoadResult::SkippedBinary;
    }
    if has_oversized_line(&decoded.text) {
        return BlameLoadResult::SkippedOversizedLine;
    }

    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.arg("blame").arg("--porcelain");
    if let Some(r) = rev {
        cmd.arg(r);
    }
    cmd.arg("--").arg(rel_path).stdin(Stdio::null());

    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return BlameLoadResult::Error(format!("Failed to run git blame: {e}")),
    };
    if !out.status.success() {
        return BlameLoadResult::Error(format_git_command_error(&out, "git blame"));
    }

    let (lines, commits) = match parse_blame_porcelain(&out.stdout, decoded.format.encoding) {
        Ok(parsed) => parsed,
        Err(e) => return BlameLoadResult::Error(e),
    };

    let max_line_chars = lines
        .iter()
        .map(|l| l.text.chars().count())
        .max()
        .unwrap_or(0);
    if max_line_chars > MAX_LINE_CHARS {
        return BlameLoadResult::SkippedOversizedLine;
    }

    let max_chars = lines
        .iter()
        .map(|l| {
            l.text
                .chars()
                .map(|c| if c.is_ascii() { 1 } else { 2 })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);

    let heat_buckets = compute_heat_buckets(&commits);
    BlameLoadResult::Ready {
        lines,
        commits,
        format: decoded.format,
        heat_buckets,
        max_chars,
    }
}

/// `git blame --porcelain` の生バイト列を解析し、行一覧とコミットメタ情報マップを構築します。
pub fn parse_blame_porcelain(
    raw: &[u8],
    encoding: &'static Encoding,
) -> Result<(Vec<BlameLine>, HashMap<String, BlameCommitMeta>), String> {
    let mut lines = Vec::new();
    let mut commits: HashMap<String, BlameCommitMeta> = HashMap::new();

    let mut current_hash: Option<String> = None;
    let mut current_orig_line: usize = 0;
    let mut current_final_line: usize = 0;
    let mut prev_commit_hash: Option<String> = None;

    let mut pos = 0;
    while pos < raw.len() {
        let line_end = raw[pos..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(raw.len(), |offset| pos + offset);
        let raw_line = &raw[pos..line_end];
        pos = if line_end < raw.len() {
            line_end + 1
        } else {
            raw.len()
        };

        if raw_line.is_empty() && current_hash.is_none() {
            continue;
        }

        if let Some(content_bytes) = raw_line.strip_prefix(b"\t") {
            if encoding == encoding_rs::UTF_16LE && raw.get(pos) == Some(&0x00) {
                pos += 1;
            }
            let hash = current_hash
                .take()
                .ok_or_else(|| "Unexpected content line before commit header".to_string())?;
            let content_bytes = if encoding == encoding_rs::UTF_16LE {
                content_bytes
                    .strip_suffix(&[0x0D, 0x00])
                    .unwrap_or(content_bytes)
            } else if encoding == encoding_rs::UTF_16BE {
                let content_bytes = if content_bytes.len() % 2 == 1 {
                    content_bytes.strip_suffix(&[0x00]).unwrap_or(content_bytes)
                } else {
                    content_bytes
                };
                content_bytes
                    .strip_suffix(&[0x00, 0x0D])
                    .unwrap_or(content_bytes)
            } else {
                content_bytes.strip_suffix(b"\r").unwrap_or(content_bytes)
            };
            let (cow, _) = encoding.decode_without_bom_handling(content_bytes);
            let decoded_str = if lines.is_empty() {
                cow.strip_prefix('\u{FEFF}').unwrap_or(&cow)
            } else {
                &cow
            };
            let text = sanitize_blame_line(decoded_str);
            let is_group_head = prev_commit_hash.as_deref() != Some(hash.as_str());
            prev_commit_hash = Some(hash.clone());

            lines.push(BlameLine {
                final_line: current_final_line,
                orig_line: current_orig_line,
                commit_hash: hash,
                text,
                is_group_head,
            });
            continue;
        }

        let header_bytes = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        let header = String::from_utf8_lossy(header_bytes);

        if current_hash.is_none() {
            let mut parts = header.split_ascii_whitespace();
            let hash = match parts.next() {
                Some(h) if h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()) => h,
                _ => {
                    return Err(format!("Invalid blame porcelain header line: {header}"));
                }
            };
            let orig_line = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| format!("Invalid blame orig line number: {header}"))?;
            let final_line = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .ok_or_else(|| format!("Invalid blame final line number: {header}"))?;

            let is_uncommitted = hash == UNCOMMITTED_HASH;
            commits
                .entry(hash.to_string())
                .or_insert_with(|| BlameCommitMeta {
                    hash: hash.to_string(),
                    short_hash: hash[..7].to_string(),
                    author: String::new(),
                    author_time: 0,
                    author_tz: 0,
                    summary: String::new(),
                    filename: String::new(),
                    previous: None,
                    is_uncommitted,
                });

            current_hash = Some(hash.to_string());
            current_orig_line = orig_line;
            current_final_line = final_line;
        } else if let Some(hash) = current_hash.as_deref()
            && let Some(meta) = commits.get_mut(hash)
        {
            if let Some(author) = header.strip_prefix("author ") {
                meta.author = author.to_string();
            } else if let Some(time_str) = header.strip_prefix("author-time ") {
                if let Ok(ts) = time_str.trim().parse::<i64>() {
                    meta.author_time = ts;
                }
            } else if let Some(tz_str) = header.strip_prefix("author-tz ") {
                meta.author_tz = parse_tz_offset_secs(tz_str);
            } else if let Some(summary) = header.strip_prefix("summary ") {
                meta.summary = summary.to_string();
            } else if let Some(filename) = header.strip_prefix("filename ") {
                meta.filename = filename.to_string();
            } else if let Some(prev_rest) = header.strip_prefix("previous ")
                && let Some((prev_hash, prev_path)) = prev_rest.split_once(' ')
            {
                meta.previous = Some((prev_hash.to_string(), prev_path.to_string()));
            }
        }
    }

    Ok((lines, commits))
}

fn parse_tz_offset_secs(raw: &str) -> i32 {
    let s = raw.trim();
    let (sign, digits) = if let Some(rest) = s.strip_prefix('+') {
        (1, rest)
    } else if let Some(rest) = s.strip_prefix('-') {
        (-1, rest)
    } else {
        return 0;
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return 0;
    }
    let hours = digits[..2].parse::<i32>().unwrap_or(0);
    let mins = digits[2..].parse::<i32>().unwrap_or(0);
    sign * (hours * 3600 + mins * 60)
}

/// Blame 行テキストからタブ文字を半角スペース 4 つに展開し、制御文字を除去します。
pub fn sanitize_blame_line(line: &str) -> String {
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

/// 全コミット（未コミット除外）の `author_time` から 0..=4 の 5 段階ヒートマップバケットを算出します。
pub fn compute_heat_buckets(commits: &HashMap<String, BlameCommitMeta>) -> HashMap<String, u8> {
    let mut min_t = i64::MAX;
    let mut max_t = i64::MIN;
    let mut has_committed = false;

    for meta in commits.values() {
        if meta.is_uncommitted {
            continue;
        }
        has_committed = true;
        min_t = min_t.min(meta.author_time);
        max_t = max_t.max(meta.author_time);
    }

    let mut buckets = HashMap::new();
    if !has_committed {
        return buckets;
    }

    let span = (max_t - min_t) as f64;
    for (hash, meta) in commits {
        if meta.is_uncommitted {
            continue;
        }
        let bucket = if max_t == min_t {
            2
        } else {
            let ratio = ((meta.author_time - min_t) as f64 / span).clamp(0.0, 1.0);
            (ratio * 4.0).round() as u8
        };
        buckets.insert(hash.clone(), bucket.min(4));
    }

    buckets
}

/// `:123` のような 1 始まり正の整数ジャンプクエリを 0 始まりインデックスへ変換します。
pub fn parse_line_jump(query: &str) -> Option<usize> {
    let num_str = query.trim().strip_prefix(':')?;
    let line_1based = num_str.parse::<usize>().ok()?;
    if line_1based == 0 {
        return None;
    }
    Some(line_1based - 1)
}

/// 本文・短縮ハッシュ・作成者名を対象に大文字小文字無視の部分一致で一致行インデックスを返します。
pub fn find_matching_lines(
    lines: &[BlameLine],
    commits: &HashMap<String, BlameCommitMeta>,
    query: &str,
) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let needle = trimmed.to_lowercase();
    let matching_hashes: HashSet<&str> = commits
        .iter()
        .filter(|(_, meta)| {
            meta.short_hash.to_lowercase().contains(&needle)
                || meta.author.to_lowercase().contains(&needle)
        })
        .map(|(hash, _)| hash.as_str())
        .collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(idx, line)| {
            if matching_hashes.contains(line.commit_hash.as_str())
                || line.text.to_lowercase().contains(&needle)
            {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}
