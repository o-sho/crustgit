//! 内蔵簡易 Merge ビューアのユニットテスト。

use std::collections::HashMap;
use std::path::PathBuf;

use encoding_rs::{SHIFT_JIS, UTF_8};
use iced::widget::Id;

use crate::encoding::{FileFormat, LineEnding};
use crate::i18n::Lang;

use super::view::{compute_visible_line_range, sanitize_display_line};
use super::*;

/// 標準的なコンフリクトマーカー（`<<<<<<<` / `=======` / `>>>>>>>`）が Normal / Conflict チャンクに正しくパースされることを検証する。
#[test]
fn test_parse_standard_conflict_markers() {
    let input = "before\n<<<<<<< HEAD\nours_line\n=======\ntheirs_line\n>>>>>>> feature\nafter\n";
    let (chunks, malformed) = parse_conflict_chunks(input);
    assert!(!malformed);
    assert_eq!(chunks.len(), 3);
    assert_eq!(
        chunks[0],
        MergeChunk::Normal {
            start_line: 1,
            lines: vec!["before".to_string()],
        }
    );
    assert_eq!(
        chunks[1],
        MergeChunk::Conflict {
            index: 1,
            ours_label: "HEAD".to_string(),
            theirs_label: "feature".to_string(),
            ours: vec!["ours_line".to_string()],
            base: None,
            theirs: vec!["theirs_line".to_string()],
            resolution: None,
        }
    );
    assert_eq!(
        chunks[2],
        MergeChunk::Normal {
            start_line: 7,
            lines: vec!["after".to_string()],
        }
    );
}

/// zdiff3 形式（`|||||||` base セクション付き）のコンフリクトマーカーが正しくパースされることを検証する。
#[test]
fn test_parse_zdiff3_conflict_markers() {
    let input =
        "<<<<<<< HEAD\nours_1\n||||||| base_commit\nbase_1\n=======\ntheirs_1\n>>>>>>> branch\n";
    let (chunks, malformed) = parse_conflict_chunks(input);
    assert!(!malformed);
    assert_eq!(chunks.len(), 1);
    match &chunks[0] {
        MergeChunk::Conflict {
            ours, base, theirs, ..
        } => {
            assert_eq!(ours, &vec!["ours_1".to_string()]);
            assert_eq!(base.as_ref(), Some(&vec!["base_1".to_string()]));
            assert_eq!(theirs, &vec!["theirs_1".to_string()]);
        }
        _ => panic!("expected Conflict chunk"),
    }
}

/// マージ結果の結合・再エンコード時に BOM・CRLF・Shift_JIS が保持されることを検証する。
#[test]
fn test_assemble_and_encode_preserves_bom_crlf_and_sjis() {
    let fmt_utf8_bom_crlf = FileFormat {
        encoding: UTF_8,
        has_bom: true,
        line_ending: LineEnding::CrLf,
        dominant_line_ending: LineEnding::CrLf,
        has_trailing_newline: true,
        is_binary: false,
        is_lossy: false,
    };
    let chunks = vec![
        MergeChunk::Normal {
            start_line: 1,
            lines: vec!["top".to_string()],
        },
        MergeChunk::Conflict {
            index: 1,
            ours_label: "HEAD".to_string(),
            theirs_label: "feat".to_string(),
            ours: vec!["a".to_string()],
            base: None,
            theirs: vec!["b".to_string()],
            resolution: Some(ConflictResolution::Both),
        },
    ];
    let text = assemble_merged_text(&chunks, &fmt_utf8_bom_crlf);
    assert_eq!(text, "top\r\na\r\nb\r\n");
    let bytes = encode_with_format(&text, &fmt_utf8_bom_crlf).unwrap();
    assert_eq!(bytes, b"\xEF\xBB\xBFtop\r\na\r\nb\r\n");

    let fmt_sjis = FileFormat {
        encoding: SHIFT_JIS,
        has_bom: false,
        line_ending: LineEnding::Lf,
        dominant_line_ending: LineEnding::Lf,
        has_trailing_newline: false,
        is_binary: false,
        is_lossy: false,
    };
    let sjis_bytes = encode_with_format("テスト", &fmt_sjis).unwrap();
    assert_eq!(sjis_bytes, vec![0x83, 0x65, 0x83, 0x58, 0x83, 0x67]);
}

/// 閉じマーカー（`>>>>>>>`）が欠落した不正なコンフリクトで `malformed=true` が返ることを検証する。
#[test]
fn test_parse_malformed_conflict_missing_closing_marker() {
    let input = "<<<<<<< HEAD\nours_line\n=======\ntheirs_line\n";
    let (chunks, malformed) = parse_conflict_chunks(input);
    assert!(malformed);
    assert_eq!(chunks.len(), 1);
}

/// Shift_JIS と UTF-8 が混在したコンフリクトバイト列でも損失なくデコード・パースできることを検証する。
#[test]
fn test_parse_mixed_sjis_and_utf8_conflict_bytes() {
    let (sjis_normal, _, _) = SHIFT_JIS.encode("共通");
    let (sjis_ours, _, _) = SHIFT_JIS.encode("テスト");
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&sjis_normal);
    bytes.extend_from_slice(b"\n<<<<<<< HEAD\n");
    bytes.extend_from_slice(&sjis_ours);
    bytes.extend_from_slice(b"\n=======\n");
    bytes.extend_from_slice("日本語テスト".as_bytes());
    bytes.extend_from_slice(b"\n>>>>>>> feature\n");

    let (chunks, malformed, format) = parse_conflict_bytes(&bytes);
    assert!(!malformed);
    assert_eq!(format.encoding, SHIFT_JIS);
    assert!(!format.is_lossy);
    assert_eq!(chunks.len(), 2);
    match &chunks[0] {
        MergeChunk::Normal { lines, .. } => assert_eq!(lines, &vec!["共通".to_string()]),
        _ => panic!("expected Normal chunk"),
    }
    match &chunks[1] {
        MergeChunk::Conflict { ours, theirs, .. } => {
            assert_eq!(ours, &vec!["テスト".to_string()]);
            assert_eq!(theirs, &vec!["日本語テスト".to_string()]);
        }
        _ => panic!("expected Conflict chunk"),
    }
}

/// theirs 行末に閉じマーカーが連結されたケース（改行なし）でも正しく分離パースされることを検証する。
#[test]
fn test_parse_inline_theirs_closing_marker() {
    let input = "<<<<<<< HEAD\nours_line\n=======\ntheirs_line>>>>>>> 982b2c1 (msg)\nafter\n";
    let (chunks, malformed) = parse_conflict_chunks(input);
    assert!(!malformed);
    assert_eq!(chunks.len(), 2);
    match &chunks[0] {
        MergeChunk::Conflict {
            ours,
            theirs,
            theirs_label,
            ..
        } => {
            assert_eq!(ours, &vec!["ours_line".to_string()]);
            assert_eq!(theirs, &vec!["theirs_line".to_string()]);
            assert_eq!(theirs_label, "982b2c1 (msg)");
        }
        _ => panic!("expected Conflict chunk"),
    }
    match &chunks[1] {
        MergeChunk::Normal { lines, .. } => assert_eq!(lines, &vec!["after".to_string()]),
        _ => panic!("expected Normal chunk"),
    }
}

/// コンフリクトカードのレイアウトキャッシュ再構築で、件数・未解決一覧・Y座標が重複なく単調増加になることを検証する。
#[test]
fn test_compute_conflict_card_height_and_layout_cache() {
    let mut input = String::new();
    for i in 0..100 {
        input.push_str(&format!("normal_{i}\n"));
    }
    input.push_str("<<<<<<< HEAD\nours1\nours2\n=======\ntheirs1\n>>>>>>> feat\n");
    input.push_str("mid\n");
    input.push_str("<<<<<<< HEAD\no\n||||||| base\nb\n=======\nt\n>>>>>>> feat\n");

    let (chunks, malformed) = parse_conflict_chunks(&input);
    assert!(!malformed);

    let mut app = MergeViewApp {
        working_dir: PathBuf::new(),
        rel_path: "test.txt".to_string(),
        lang: Lang::En,
        format: None,
        encoding_badge: String::new(),
        chunks,
        conflict_display_cache: HashMap::new(),
        manual_editors: HashMap::new(),
        load_error: None,
        action_error: None,
        has_malformed_conflict: false,
        is_large_file: false,
        confirm_zdiff3: false,
        active_conflict_cursor: 0,
        scroll_id: Id::new("test_scroll"),
        scroll_offset_y: 0.0,
        viewport_height: 600.0,
        window_width: 900.0,
        visual_items: Vec::new(),
        conflict_y_map: HashMap::new(),
        total_content_height: 0.0,
        total_conflicts: 0,
        unresolved_indices: Vec::new(),
        has_missing_base: false,
    };
    app.rebuild_layout_cache();

    assert_eq!(app.total_conflicts, 2);
    assert_eq!(app.unresolved_indices, vec![1, 2]);
    assert!(app.has_missing_base);
    // 100 normal lines + 1 conflict + 1 normal line + 1 conflict = 103 visual items
    assert_eq!(app.visual_items.len(), 103);
    let y1 = app.conflict_y_map[&1];
    let y2 = app.conflict_y_map[&2];
    assert!(y2 > y1);

    // Ensure visual_items are strictly non-overlapping and monotonically increasing
    for w in app.visual_items.windows(2) {
        assert!(w[0].bottom() <= w[1].y() + 0.001);
    }
}

/// 表示用サニタイズではタブ展開・制御文字除去を行う一方、マージ結果の結合時には元のタブ文字を保持することを検証する。
#[test]
fn test_sanitize_display_line_and_preserve_tabs_on_assemble() {
    // タブ・制御文字を含まない場合は Borrowed を返す
    let plain = sanitize_display_line("plain text");
    assert!(matches!(plain, std::borrow::Cow::Borrowed("plain text")));

    // 表示用サニタイズはタブを4スペースへ展開し制御文字を除去する
    assert_eq!(
        sanitize_display_line("\tlet x = 1;\r\x07"),
        "    let x = 1;"
    );
    assert_eq!(
        sanitize_display_line("\t日本語\t確認"),
        "    日本語    確認"
    );

    // パース → 解決 → 結合では元のタブ文字がそのまま保持される
    let input =
        "\tbefore\n<<<<<<< HEAD\n\tours_tab\n=======\n\ttheirs_tab\n>>>>>>> feature\n\tafter\n";
    let (mut chunks, malformed, format) = parse_conflict_bytes(input.as_bytes());
    assert!(!malformed);

    if let MergeChunk::Conflict { resolution, .. } = &mut chunks[1] {
        *resolution = Some(ConflictResolution::Ours);
    } else {
        panic!("expected Conflict chunk");
    }

    let assembled = assemble_merged_text(&chunks, &format);
    assert_eq!(assembled, "\tbefore\n\tours_tab\n\tafter");
}

/// `SanitizedLineOverrides` がクリーン行を借用し、タブ・制御文字を含む行のみ変換キャッシュすることを検証する。
#[test]
fn test_sanitized_line_overrides_borrows_clean_and_caches_dirty() {
    let clean_lines = vec!["alpha".to_string(), "beta".to_string()];
    let clean_cache = SanitizedLineOverrides::from_lines(&clean_lines);
    assert!(clean_cache.overrides.is_empty());
    assert_eq!(clean_cache.get(0, &clean_lines[0]), "alpha");
    assert_eq!(clean_cache.get(1, &clean_lines[1]), "beta");

    let mixed_lines = vec![
        "plain".to_string(),
        "\tindented\x07".to_string(),
        "last".to_string(),
    ];
    let mixed_cache = SanitizedLineOverrides::from_lines(&mixed_lines);
    assert_eq!(mixed_cache.overrides.len(), 3);
    assert_eq!(mixed_cache.get(0, &mixed_lines[0]), "plain");
    assert_eq!(mixed_cache.get(1, &mixed_lines[1]), "    indented");
    assert_eq!(mixed_cache.get(2, &mixed_lines[2]), "last");
    // 元データ自体は変更されない
    assert_eq!(mixed_lines[1], "\tindented\x07");
}

/// ビューポート Y 範囲に対する可視行レンジ計算（空・範囲外・先頭/中間/末尾クランプ）を検証する。
#[test]
fn test_compute_visible_line_range() {
    // 空セクション
    assert_eq!(compute_visible_line_range(0, 100.0, 0.0, 600.0), (0, 0));

    // 100 行 (body_y=100.0, body_bottom=1900.0)
    // 完全に上方で範囲外
    assert_eq!(compute_visible_line_range(100, 100.0, 0.0, 100.0), (0, 0));
    // 完全に下方で範囲外
    assert_eq!(
        compute_visible_line_range(100, 100.0, 1900.0, 2400.0),
        (0, 0)
    );
    // 先頭 5 行だけ重複 (100.0..190.0)
    assert_eq!(compute_visible_line_range(100, 100.0, 0.0, 190.0), (0, 5));
    // 中間 (100 + 10*18 = 280.0 〜 100 + 20*18 = 460.0)
    assert_eq!(
        compute_visible_line_range(100, 100.0, 280.0, 460.0),
        (10, 20)
    );
    // 末尾を超過してクランプ
    assert_eq!(
        compute_visible_line_range(100, 100.0, 1810.0, 2500.0),
        (95, 100)
    );
}

/// `rebuild_conflict_display_cache` がタイトル文字列とサニタイズ済み行キャッシュを正しく生成することを検証する。
#[test]
fn test_rebuild_conflict_display_cache() {
    let input = "<<<<<<< HEAD\n\tours_tab\n||||||| base_sha\nbase_line\n=======\ntheirs_line\n>>>>>>> feat\n";
    let (chunks, malformed) = parse_conflict_chunks(input);
    assert!(!malformed);

    let mut app = MergeViewApp {
        working_dir: PathBuf::new(),
        rel_path: "test.txt".to_string(),
        lang: Lang::En,
        format: None,
        encoding_badge: String::new(),
        chunks,
        conflict_display_cache: HashMap::new(),
        manual_editors: HashMap::new(),
        load_error: None,
        action_error: None,
        has_malformed_conflict: false,
        is_large_file: false,
        confirm_zdiff3: false,
        active_conflict_cursor: 0,
        scroll_id: Id::new("test_cache_scroll"),
        scroll_offset_y: 0.0,
        viewport_height: 600.0,
        window_width: 900.0,
        visual_items: Vec::new(),
        conflict_y_map: HashMap::new(),
        total_content_height: 0.0,
        total_conflicts: 0,
        unresolved_indices: Vec::new(),
        has_missing_base: false,
    };
    app.rebuild_conflict_display_cache();

    let cached = app
        .conflict_display_cache
        .get(&1)
        .expect("cache for conflict #1");
    assert_eq!(cached.title, "Conflict #1");
    assert_eq!(cached.ours_title, "Ours (HEAD)");
    assert_eq!(cached.theirs_title, "Theirs (feat)");
    assert_eq!(cached.ours.get(0, "\tours_tab"), "    ours_tab");
    assert!(cached.base.as_ref().unwrap().overrides.is_empty());
    assert!(cached.theirs.overrides.is_empty());
}
