//! `views::blame::data` の単体テスト。
//!
//! `git blame --porcelain` のパース、各種文字エンコーディング（UTF-8 BOM / Shift-JIS /
//! UTF-16LE / UTF-16BE）のデコード、事前ガード（サイズ・バイナリ・超長行）、
//! ヒートマップ算出、および検索・行ジャンプの挙動を検証する。

use std::collections::HashMap;
use std::fs;

use encoding_rs::{SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE};

use crate::encoding::{MAX_VIEWER_FILE_BYTES, MAX_VIEWER_LINE_CHARS};

use super::data::{
    BlameCommitMeta, BlameLoadResult, UNCOMMITTED_HASH, compute_heat_buckets, find_matching_lines,
    load_blame_sync, parse_blame_porcelain, parse_line_jump, sanitize_blame_line,
};

/// テスト用のダミーコミットハッシュ（1 番目のコミット）。
const HASH_A: &str = "1111111111111111111111111111111111111111";
/// テスト用のダミーコミットハッシュ（2 番目のコミット）。
const HASH_B: &str = "2222222222222222222222222222222222222222";
/// テスト用のダミー親コミットハッシュ（`previous` ヘッダ検証用）。
const HASH_PREV: &str = "3333333333333333333333333333333333333333";

/// 複数コミットの porcelain 出力をパースし、連続行の `is_group_head` と `previous`（空白含むパス）を検証する。
#[test]
fn test_parse_porcelain_multiple_commits_and_group_head() {
    let raw = format!(
        "{HASH_A} 1 1 2\n\
author Alice\n\
author-time 1700000000\n\
summary initial commit\n\
filename src/main.rs\n\
\tlet a = 1;\n\
{HASH_A} 2 2\n\
\tlet b = 2;\n\
{HASH_B} 1 3 1\n\
author Bob\n\
author-time 1700001000\n\
summary second commit\n\
previous {HASH_PREV} src/old name.rs\n\
filename src/main.rs\n\
\tlet c = a + b;\n"
    );

    let (lines, commits) = parse_blame_porcelain(raw.as_bytes(), UTF_8).unwrap();
    assert_eq!(lines.len(), 3);
    assert_eq!(commits.len(), 2);

    assert!(lines[0].is_group_head);
    assert_eq!(lines[0].final_line, 1);
    assert_eq!(lines[0].orig_line, 1);
    assert_eq!(lines[0].text, "let a = 1;");

    assert!(!lines[1].is_group_head);
    assert_eq!(lines[1].final_line, 2);
    assert_eq!(lines[1].orig_line, 2);
    assert_eq!(lines[1].text, "let b = 2;");

    assert!(lines[2].is_group_head);
    assert_eq!(lines[2].final_line, 3);
    assert_eq!(lines[2].commit_hash, HASH_B);

    let meta_a = &commits[HASH_A];
    assert_eq!(meta_a.short_hash, "1111111");
    assert_eq!(meta_a.author, "Alice");
    assert_eq!(meta_a.author_time, 1700000000);
    assert_eq!(meta_a.summary, "initial commit");
    assert_eq!(meta_a.previous, None);
    assert!(!meta_a.is_uncommitted);

    let meta_b = &commits[HASH_B];
    assert_eq!(meta_b.author, "Bob");
    assert_eq!(
        meta_b.previous,
        Some((HASH_PREV.to_string(), "src/old name.rs".to_string()))
    );
}

/// 40 桁ゼロハッシュの未コミット行が `is_uncommitted = true` として解釈されることを検証する。
#[test]
fn test_parse_porcelain_uncommitted_line() {
    let raw = format!(
        "{UNCOMMITTED_HASH} 1 1 1\n\
author Not Committed Yet\n\
author-time 1700002000\n\
summary Version of file\n\
\tdirty line\n"
    );

    let (lines, commits) = parse_blame_porcelain(raw.as_bytes(), UTF_8).unwrap();
    assert_eq!(lines.len(), 1);
    assert!(commits[UNCOMMITTED_HASH].is_uncommitted);
}

/// Shift-JIS / UTF-16LE のデコードと、タブ展開・制御文字除去のサニタイズを検証する。
#[test]
fn test_decode_shift_jis_and_utf16le_with_sanitization() {
    // "テスト" in Shift-JIS: 83 65 83 58 83 67
    let mut raw_sjis = Vec::new();
    raw_sjis.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary sjis\n\t")
            .as_bytes(),
    );
    raw_sjis.extend_from_slice(&[0x83, 0x65, 0x83, 0x58, 0x83, 0x67, b'\t', 0x07, b'\n']);

    let (lines_sjis, _) = parse_blame_porcelain(&raw_sjis, SHIFT_JIS).unwrap();
    assert_eq!(lines_sjis[0].text, "テスト    ");

    // "Hi\t!" in UTF-16LE
    let mut raw_utf16 = Vec::new();
    raw_utf16.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Bob\nauthor-time 1700000000\nsummary utf16\n\t").as_bytes(),
    );
    raw_utf16.extend_from_slice(&[b'H', 0x00, b'i', 0x00, b'\t', 0x00, b'!', 0x00, b'\n']);

    let (lines_utf16, _) = parse_blame_porcelain(&raw_utf16, UTF_16LE).unwrap();
    assert_eq!(lines_utf16[0].text, "Hi    !");

    assert_eq!(sanitize_blame_line("a\tb\x00\x1bc"), "a    bc");
}

/// `load_blame_sync` の事前ガード（サイズ超過・バイナリ・1 行文字数超過）がスキップ結果を返すことを検証する。
#[test]
fn test_load_blame_sync_guards() {
    let dir = std::env::temp_dir().join(format!("crustgit_blame_guards_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // 5MB 超過
    let large_path = dir.join("large.txt");
    fs::write(&large_path, vec![b'a'; MAX_VIEWER_FILE_BYTES + 1]).unwrap();
    assert!(matches!(
        load_blame_sync(&dir, "large.txt", None),
        BlameLoadResult::SkippedLargeFile
    ));

    // バイナリ
    let bin_path = dir.join("bin.dat");
    fs::write(
        &bin_path,
        [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00],
    )
    .unwrap();
    assert!(matches!(
        load_blame_sync(&dir, "bin.dat", None),
        BlameLoadResult::SkippedBinary
    ));

    // 1 行 10,000 文字超過
    let long_path = dir.join("long.txt");
    fs::write(&long_path, "x".repeat(MAX_VIEWER_LINE_CHARS + 1)).unwrap();
    assert!(matches!(
        load_blame_sync(&dir, "long.txt", None),
        BlameLoadResult::SkippedOversizedLine
    ));

    let _ = fs::remove_dir_all(&dir);
}

/// ヒートマップバケットが未コミットを除外し、0..=4 の範囲（単一コミット時は 2）で算出されることを検証する。
#[test]
fn test_compute_heat_buckets() {
    let mut commits = HashMap::new();
    commits.insert(
        HASH_A.to_string(),
        BlameCommitMeta {
            hash: HASH_A.to_string(),
            short_hash: "1111111".to_string(),
            author: "Alice".to_string(),
            author_time: 100,
            author_tz: 0,
            summary: String::new(),
            filename: String::new(),
            previous: None,
            is_uncommitted: false,
        },
    );
    commits.insert(
        HASH_B.to_string(),
        BlameCommitMeta {
            hash: HASH_B.to_string(),
            short_hash: "2222222".to_string(),
            author: "Bob".to_string(),
            author_time: 500,
            author_tz: 0,
            summary: String::new(),
            filename: String::new(),
            previous: None,
            is_uncommitted: false,
        },
    );
    commits.insert(
        UNCOMMITTED_HASH.to_string(),
        BlameCommitMeta {
            hash: UNCOMMITTED_HASH.to_string(),
            short_hash: "0000000".to_string(),
            author: "Not Committed Yet".to_string(),
            author_time: 999,
            author_tz: 0,
            summary: String::new(),
            filename: String::new(),
            previous: None,
            is_uncommitted: true,
        },
    );

    let buckets = compute_heat_buckets(&commits);
    assert_eq!(buckets.get(HASH_A), Some(&0));
    assert_eq!(buckets.get(HASH_B), Some(&4));
    assert!(!buckets.contains_key(UNCOMMITTED_HASH));

    // 単一コミット（同一時刻）時は単一バケットにフォールバック
    let mut single = HashMap::new();
    single.insert(HASH_A.to_string(), commits[HASH_A].clone());
    let single_buckets = compute_heat_buckets(&single);
    assert_eq!(single_buckets.get(HASH_A), Some(&2));
}

/// 本文・短縮ハッシュ・作成者名の大文字小文字無視検索と、`:line` ジャンプ文字列の解析を検証する。
#[test]
fn test_find_matching_lines_and_line_jump() {
    let raw = format!(
        "{HASH_A} 1 1 1\nauthor Alice Smith\nauthor-time 100\nsummary init\n\tHello World\n\
{HASH_B} 1 2 1\nauthor Bob Jones\nauthor-time 200\nsummary update\n\trust code\n"
    );
    let (lines, commits) = parse_blame_porcelain(raw.as_bytes(), UTF_8).unwrap();

    // 本文検索（大文字小文字無視）
    assert_eq!(find_matching_lines(&lines, &commits, "hello"), vec![0]);
    // 短縮ハッシュ検索
    assert_eq!(find_matching_lines(&lines, &commits, "2222222"), vec![1]);
    // 作成者名検索
    assert_eq!(find_matching_lines(&lines, &commits, "ALICE"), vec![0]);
    // 空クエリ
    assert!(find_matching_lines(&lines, &commits, "   ").is_empty());

    // :line ジャンプ
    assert_eq!(parse_line_jump(":1"), Some(0));
    assert_eq!(parse_line_jump(" :123 "), Some(122));
    assert_eq!(parse_line_jump(":0"), None);
    assert_eq!(parse_line_jump("123"), None);
    assert_eq!(parse_line_jump(":abc"), None);
}

/// `filename` ヘッダと正・負・UTC の `author-tz` オフセット（秒）が正しくパースされることを検証する。
#[test]
fn test_parse_porcelain_filename_and_author_tz() {
    let raw = format!(
        "{HASH_A} 1 1 1\n\
author Alice\n\
author-time 1700000000\n\
author-tz +0900\n\
summary tokyo\n\
filename src/tokyo.rs\n\
\tline 1\n\
{HASH_B} 1 2 1\n\
author Bob\n\
author-time 1700001000\n\
author-tz -0530\n\
summary neg\n\
filename src/neg.rs\n\
\tline 2\n\
{HASH_PREV} 1 3 1\n\
author Carol\n\
author-time 1700002000\n\
author-tz +0000\n\
summary utc\n\
filename src/utc.rs\n\
\tline 3\n"
    );

    let (lines, commits) = parse_blame_porcelain(raw.as_bytes(), UTF_8).unwrap();
    assert_eq!(lines.len(), 3);

    assert_eq!(commits[HASH_A].filename, "src/tokyo.rs");
    assert_eq!(commits[HASH_A].author_tz, 9 * 3600);

    assert_eq!(commits[HASH_B].filename, "src/neg.rs");
    assert_eq!(commits[HASH_B].author_tz, -(5 * 3600 + 30 * 60));

    assert_eq!(commits[HASH_PREV].filename, "src/utc.rs");
    assert_eq!(commits[HASH_PREV].author_tz, 0);
}

/// UTF-16LE の複数行入力（LF / CRLF）で `0x0A` 分割後に残る `0x00` を正しく読み飛ばせることを検証する。
#[test]
fn test_parse_porcelain_utf16le_multiline_lf_and_crlf() {
    // 2 lines with LF (0x0A 0x00)
    let mut raw_lf = Vec::new();
    raw_lf.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary utf16 lf\n\t")
            .as_bytes(),
    );
    raw_lf.extend_from_slice(&[b'A', 0x00, b'1', 0x00, 0x0A, 0x00]);
    raw_lf.extend_from_slice(format!("{HASH_A} 2 2\n\t").as_bytes());
    raw_lf.extend_from_slice(&[b'B', 0x00, b'2', 0x00, 0x0A, 0x00]);

    let (lines_lf, _) = parse_blame_porcelain(&raw_lf, UTF_16LE).unwrap();
    assert_eq!(lines_lf.len(), 2);
    assert_eq!(lines_lf[0].text, "A1");
    assert_eq!(lines_lf[1].text, "B2");

    // 2 lines with CRLF (0x0D 0x00 0x0A 0x00)
    let mut raw_crlf = Vec::new();
    raw_crlf.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary utf16 crlf\n\t")
            .as_bytes(),
    );
    raw_crlf.extend_from_slice(&[b'H', 0x00, b'i', 0x00, 0x0D, 0x00, 0x0A, 0x00]);
    raw_crlf.extend_from_slice(
        format!("{HASH_B} 1 2 1\nauthor Bob\nauthor-time 1700001000\nsummary second\n\t")
            .as_bytes(),
    );
    raw_crlf.extend_from_slice(&[b'O', 0x00, b'K', 0x00, 0x0D, 0x00, 0x0A, 0x00]);

    let (lines_crlf, _) = parse_blame_porcelain(&raw_crlf, UTF_16LE).unwrap();
    assert_eq!(lines_crlf.len(), 2);
    assert_eq!(lines_crlf[0].text, "Hi");
    assert_eq!(lines_crlf[1].text, "OK");
    assert_eq!(lines_crlf[1].commit_hash, HASH_B);
}

/// UTF-16BE の複数行入力（LF / CRLF）で `0x0A` 分割後に末尾に残る `0x00` を正しく除去できることを検証する。
#[test]
fn test_parse_porcelain_utf16be_multiline_lf_and_crlf() {
    // 2 lines with LF (0x00 0x0A) -> split on 0x0A leaves trailing 0x00 on odd-length slice
    let mut raw_lf = Vec::new();
    raw_lf.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary utf16be lf\n\t")
            .as_bytes(),
    );
    raw_lf.extend_from_slice(&[0x00, b'A', 0x00, b'1', 0x00, 0x0A]);
    raw_lf.extend_from_slice(format!("{HASH_A} 2 2\n\t").as_bytes());
    raw_lf.extend_from_slice(&[0x00, b'B', 0x00, b'2', 0x00, 0x0A]);

    let (lines_lf, _) = parse_blame_porcelain(&raw_lf, UTF_16BE).unwrap();
    assert_eq!(lines_lf.len(), 2);
    assert_eq!(lines_lf[0].text, "A1");
    assert_eq!(lines_lf[1].text, "B2");

    // 2 lines with CRLF (0x00 0x0D 0x00 0x0A)
    let mut raw_crlf = Vec::new();
    raw_crlf.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary utf16be crlf\n\t")
            .as_bytes(),
    );
    raw_crlf.extend_from_slice(&[0x00, b'H', 0x00, b'i', 0x00, 0x0D, 0x00, 0x0A]);
    raw_crlf.extend_from_slice(
        format!("{HASH_B} 1 2 1\nauthor Bob\nauthor-time 1700001000\nsummary second\n\t")
            .as_bytes(),
    );
    raw_crlf.extend_from_slice(&[0x00, b'O', 0x00, b'K', 0x00, 0x0D, 0x00, 0x0A]);

    let (lines_crlf, _) = parse_blame_porcelain(&raw_crlf, UTF_16BE).unwrap();
    assert_eq!(lines_crlf.len(), 2);
    assert_eq!(lines_crlf[0].text, "Hi");
    assert_eq!(lines_crlf[1].text, "OK");
    assert_eq!(lines_crlf[1].commit_hash, HASH_B);
}

/// UTF-8 BOM がファイル先頭行でのみ除去され、2 行目以降の `\u{FEFF}` は本文として保持されることを検証する。
#[test]
fn test_parse_porcelain_utf8_bom_stripped_on_first_line() {
    let mut raw = Vec::new();
    raw.extend_from_slice(
        format!("{HASH_A} 1 1 1\nauthor Alice\nauthor-time 1700000000\nsummary bom\n\t").as_bytes(),
    );
    raw.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    raw.extend_from_slice(b"first line\n");
    raw.extend_from_slice(format!("{HASH_A} 2 2\n\t").as_bytes());
    raw.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    raw.extend_from_slice(b"second line\n");

    let (lines, _) = parse_blame_porcelain(&raw, UTF_8).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].text, "first line");
    assert_eq!(lines[1].text, "\u{FEFF}second line");
}

/// 64 文字 SHA-256 ハッシュ（通常コミット・64 桁ゼロ未コミット・`previous` 付き）のパースを検証する。
#[test]
fn test_parse_porcelain_sha256() {
    let hash_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let hash_prev = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let hash_zero = "0000000000000000000000000000000000000000000000000000000000000000";

    let raw = format!(
        "{hash_a} 1 1 1\n\
author Alice\n\
author-time 1700000000\n\
summary sha256 commit\n\
previous {hash_prev} src/old.rs\n\
filename src/main.rs\n\
\tlet x = 42;\n\
{hash_zero} 1 2 1\n\
author Not Committed Yet\n\
author-time 1700000100\n\
summary Version of file\n\
\tdirty sha256 line\n"
    );

    let (lines, commits) = parse_blame_porcelain(raw.as_bytes(), UTF_8).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(commits.len(), 2);

    let meta_a = &commits[hash_a];
    assert_eq!(meta_a.short_hash, "aaaaaaa");
    assert!(!meta_a.is_uncommitted);
    assert_eq!(
        meta_a.previous,
        Some((hash_prev.to_string(), "src/old.rs".to_string()))
    );

    let meta_zero = &commits[hash_zero];
    assert_eq!(meta_zero.short_hash, "0000000");
    assert!(meta_zero.is_uncommitted);
}
