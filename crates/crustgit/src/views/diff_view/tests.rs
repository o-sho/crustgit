//! Diff ビューアのユニットテスト。

use std::process::Stdio;

use crate::encoding::{FileFormat, LineEnding};
use crate::git::repo::GitRepo;

use super::data::{
    apply_reverse_unified_patch, apply_reverse_unified_patch_for_path, build_diff_rows,
    build_winmerge_diff_args, compute_pane_format_badges, format_winmerge_pane_label,
    has_oversized_line, load_and_compute_diff, resolve_external_diff_panes, sanitize_diff_line,
    write_temp_diff_file_with_fallback,
};
use super::view::{LineNumberCache, format_line_no};
use super::{
    DiffLineKind, DiffLoadResult, DiffRequest, DiffRow, HeaderCellStyle, MAX_LINE_CHARS,
    WORKING_TREE_REV,
};

/// リバース unified patch 適用により、変更後バイト列から変更前バイト列が復元されることを検証する。
#[test]
fn test_apply_reverse_unified_patch_restores_left_bytes() {
    let right = b"line1\nnew2\nline3\nadded4\n";
    let patch =
        b"--- a/file.txt\n+++ b/file.txt\n@@ -2 +2 @@\n-old2\n+new2\n@@ -3,0 +4 @@\n+added4\n";
    let left = apply_reverse_unified_patch(right, patch);
    assert_eq!(left, b"line1\nold2\nline3\n");
}

/// 複数ファイルを含むパッチから対象パスのみをリバース適用し、他ファイルのハンクを無視することを検証する。
#[test]
fn test_apply_reverse_unified_patch_for_path_skips_other_files() {
    let right = b"alpha\nbeta-new\ngamma\n";
    let patch = b"diff --git a/other.txt b/other.txt\n--- a/other.txt\n+++ b/other.txt\n@@ -1 +1 @@\n-foo\n+bar\ndiff --git a/target.txt b/target.txt\n--- a/target.txt\n+++ b/target.txt\n@@ -2 +2 @@\n-beta-old\n+beta-new\n";
    let left = apply_reverse_unified_patch_for_path(right, patch, Some("target.txt"));
    assert_eq!(left, b"alpha\nbeta-old\ngamma\n");
}

/// 差分行生成（`build_diff_rows`）で Equal / Delete / Insert と左右行番号が正しく割り当てられることを検証する。
#[test]
fn test_build_diff_rows_equal_replace_insert() {
    let left = "line1\nold2\nline3\n";
    let right = "line1\nnew2\nline3\nadded4\n";
    let rows = build_diff_rows(left, right);

    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].kind, DiffLineKind::Equal);
    assert_eq!(rows[0].text, "line1");
    assert_eq!(rows[1].kind, DiffLineKind::Delete);
    assert_eq!(rows[1].text, "old2");
    assert_eq!(rows[1].left_line_no, Some(2));
    assert_eq!(rows[1].right_line_no, None);
    assert_eq!(rows[2].kind, DiffLineKind::Insert);
    assert_eq!(rows[2].text, "new2");
    assert_eq!(rows[2].left_line_no, None);
    assert_eq!(rows[2].right_line_no, Some(2));
    assert_eq!(rows[3].kind, DiffLineKind::Equal);
    assert_eq!(rows[4].kind, DiffLineKind::Insert);
    assert_eq!(rows[4].text, "added4");
}

/// 1行の文字数が `MAX_LINE_CHARS` を超えた場合のみ超過ガードが true を返すことを検証する。
#[test]
fn test_has_oversized_line_guard() {
    let ok_line = "a".repeat(MAX_LINE_CHARS);
    assert!(!has_oversized_line(&ok_line));

    let over_line = "a".repeat(MAX_LINE_CHARS + 1);
    assert!(has_oversized_line(&over_line));
}

/// 左右ペインの文字コード・改行コードバッジと強調スタイル（Normal / Diff / Mixed）の判定を検証する。
#[test]
fn test_compute_pane_format_badges() {
    let sjis_crlf = FileFormat {
        encoding: encoding_rs::SHIFT_JIS,
        has_bom: false,
        line_ending: LineEnding::CrLf,
        dominant_line_ending: LineEnding::CrLf,
        has_trailing_newline: true,
        is_binary: false,
        is_lossy: false,
    };
    let utf8_lf = FileFormat {
        encoding: encoding_rs::UTF_8,
        has_bom: false,
        line_ending: LineEnding::Lf,
        dominant_line_ending: LineEnding::Lf,
        has_trailing_newline: true,
        is_binary: false,
        is_lossy: false,
    };
    let utf8_crlf = FileFormat {
        encoding: encoding_rs::UTF_8,
        has_bom: false,
        line_ending: LineEnding::CrLf,
        dominant_line_ending: LineEnding::CrLf,
        has_trailing_newline: true,
        is_binary: false,
        is_lossy: false,
    };
    let utf8_mixed = FileFormat {
        encoding: encoding_rs::UTF_8,
        has_bom: false,
        line_ending: LineEnding::Mixed,
        dominant_line_ending: LineEnding::Lf,
        has_trailing_newline: true,
        is_binary: false,
        is_lossy: false,
    };

    // 1. 新規追加ファイル（Left: Empty, Right: Shift_JIS / CRLF）→ 全セル Normal
    let added = compute_pane_format_badges(&utf8_lf, true, &sjis_crlf, false);
    assert_eq!(added.left_enc, "-");
    assert_eq!(added.left_eol, "-");
    assert_eq!(added.right_enc, "Shift_JIS");
    assert_eq!(added.right_eol, "CRLF");
    assert_eq!(added.left_enc_style, HeaderCellStyle::Normal);
    assert_eq!(added.right_enc_style, HeaderCellStyle::Normal);
    assert_eq!(added.left_eol_style, HeaderCellStyle::Normal);
    assert_eq!(added.right_eol_style, HeaderCellStyle::Normal);

    // 2. 新規追加ファイルが Mixed（Left: Empty, Right: UTF-8 / Mixed）→ right_eol_style のみ Mixed
    let added_mixed = compute_pane_format_badges(&utf8_lf, true, &utf8_mixed, false);
    assert_eq!(added_mixed.right_eol, "Mixed");
    assert_eq!(added_mixed.left_enc_style, HeaderCellStyle::Normal);
    assert_eq!(added_mixed.right_enc_style, HeaderCellStyle::Normal);
    assert_eq!(added_mixed.left_eol_style, HeaderCellStyle::Normal);
    assert_eq!(added_mixed.right_eol_style, HeaderCellStyle::Mixed);

    // 3. 両側実体ありでエンコードのみ異なる → 左右エンコードセルが Diff、改行セルは Normal
    let enc_only = compute_pane_format_badges(&sjis_crlf, false, &utf8_crlf, false);
    assert_eq!(enc_only.left_enc_style, HeaderCellStyle::Diff);
    assert_eq!(enc_only.right_enc_style, HeaderCellStyle::Diff);
    assert_eq!(enc_only.left_eol_style, HeaderCellStyle::Normal);
    assert_eq!(enc_only.right_eol_style, HeaderCellStyle::Normal);

    // 4. 両側実体ありで改行コードが異なる（LF vs CRLF）→ 左右改行セルが Diff
    let eol_only = compute_pane_format_badges(&utf8_lf, false, &utf8_crlf, false);
    assert_eq!(eol_only.left_enc_style, HeaderCellStyle::Normal);
    assert_eq!(eol_only.right_enc_style, HeaderCellStyle::Normal);
    assert_eq!(eol_only.left_eol_style, HeaderCellStyle::Diff);
    assert_eq!(eol_only.right_eol_style, HeaderCellStyle::Diff);

    // 5. 両側実体ありで LF vs Mixed → left_eol_style == Diff, right_eol_style == Mixed
    let mixed = compute_pane_format_badges(&utf8_lf, false, &utf8_mixed, false);
    assert_eq!(mixed.right_eol, "Mixed");
    assert_eq!(mixed.left_eol_style, HeaderCellStyle::Diff);
    assert_eq!(mixed.right_eol_style, HeaderCellStyle::Mixed);

    // 6. 両側実体ありで Mixed vs Mixed → 左右改行セルとも Mixed
    let both_mixed = compute_pane_format_badges(&utf8_mixed, false, &utf8_mixed, false);
    assert_eq!(both_mixed.left_eol_style, HeaderCellStyle::Mixed);
    assert_eq!(both_mixed.right_eol_style, HeaderCellStyle::Mixed);
}

/// 行番号フォーマット（5桁右寄せ、空側の `-` 表示、通常差分での空白表示）を検証する。
#[test]
fn test_format_line_no() {
    // 行番号ありの場合は常に5桁右寄せ
    assert_eq!(format_line_no(Some(1), false), "    1");
    assert_eq!(format_line_no(Some(42), true), "   42");

    // 新規追加・削除時（空側）のみ `-` を表示
    assert_eq!(format_line_no(None, true), "    -");

    // 通常の Diff では何も表示しない（5桁分の空白）
    assert_eq!(format_line_no(None, false), "     ");
}

/// `LineNumberCache` が範囲内の行番号を借用で返し、上限以上や空テーブルではフォールバックすることを検証する。
#[test]
fn test_line_number_cache_borrows_and_falls_back() {
    let rows = vec![
        DiffRow {
            left_line_no: Some(1),
            right_line_no: Some(1),
            kind: DiffLineKind::Equal,
            text: "a".to_string(),
        },
        DiffRow {
            left_line_no: Some(42),
            right_line_no: None,
            kind: DiffLineKind::Delete,
            text: "b".to_string(),
        },
        DiffRow {
            left_line_no: Some(100_005),
            right_line_no: Some(100_006),
            kind: DiffLineKind::Equal,
            text: "c".to_string(),
        },
    ];

    let cache = LineNumberCache::from_rows(&rows);
    assert_eq!(cache.max_cached, LineNumberCache::MAX_CACHED_LINE_NO);
    assert_eq!(cache.buf.len(), LineNumberCache::MAX_CACHED_LINE_NO * 5);

    // キャッシュ範囲内は借用（アロケーションなし）
    let ln1 = cache.get(Some(1), false);
    assert!(matches!(ln1, std::borrow::Cow::Borrowed("    1")));
    let ln42 = cache.get(Some(42), true);
    assert!(matches!(ln42, std::borrow::Cow::Borrowed("   42")));
    let ln_max = cache.get(Some(99_999), false);
    assert!(matches!(ln_max, std::borrow::Cow::Borrowed("99999")));

    // None は従来通り
    assert!(matches!(
        cache.get(None, true),
        std::borrow::Cow::Borrowed("    -")
    ));
    assert!(matches!(
        cache.get(None, false),
        std::borrow::Cow::Borrowed("     ")
    ));

    // 100,000 以上は format_line_no にフォールバック
    let ln_over = cache.get(Some(100_005), false);
    assert!(matches!(ln_over, std::borrow::Cow::Owned(_)));
    assert_eq!(ln_over, "100005");

    // 空の rows の場合はバッファも空
    let empty_cache = LineNumberCache::from_rows(&[]);
    assert_eq!(empty_cache.max_cached, 0);
    assert!(empty_cache.buf.is_empty());
    assert_eq!(empty_cache.get(Some(1), false), "    1");
}

/// 差分行の制御文字除去とタブ→4スペース展開、およびタブ/スペース差異の差分検出を検証する。
#[test]
fn test_sanitize_diff_line_and_build_diff_rows_tab_expansion() {
    assert_eq!(sanitize_diff_line("\tfoo\tbar\r\x07"), "    foo    bar");
    assert_eq!(
        sanitize_diff_line("\t日本語\tテスト"),
        "    日本語    テスト"
    );

    // タブとスペース4つの差異は差分として検出しつつ、表示テキストのタブは4スペースへ展開される
    let left = "\tindent\n\tsame\n";
    let right = "    indent\n\tsame\n\tadded\n";
    let rows = build_diff_rows(left, right);

    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].kind, DiffLineKind::Delete);
    assert_eq!(rows[0].text, "    indent");
    assert_eq!(rows[1].kind, DiffLineKind::Insert);
    assert_eq!(rows[1].text, "    indent");
    assert_eq!(rows[2].kind, DiffLineKind::Equal);
    assert_eq!(rows[2].text, "    same");
    assert_eq!(rows[3].kind, DiffLineKind::Insert);
    assert_eq!(rows[3].text, "    added");
}

/// リネームを伴うマージコミットの remerge diff で、変更前後（削除・挿入）の行が正しく抽出されることを検証する。
#[test]
fn test_load_and_compute_diff_remerge_with_rename() {
    let base = crate::test_support::TestTempDir::new("crustgit_test_diff_remerge_rename");

    let git = |args: &[&str]| {
        let out = GitRepo::new(&base)
            .command(false)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("git command should run");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };

    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    std::fs::write(base.join("old.txt"), "line1\nline2\nline3\nline4\nline5\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "base"]);

    git(&["checkout", "-b", "side"]);
    std::fs::write(base.join("other.txt"), "x\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "side"]);

    git(&["checkout", "main"]);
    std::fs::write(
        base.join("old.txt"),
        "line1\nline2-main\nline3\nline4\nline5\n",
    )
    .unwrap();
    git(&["commit", "-am", "main"]);

    git(&["merge", "--no-commit", "--no-ff", "side"]);
    git(&["mv", "old.txt", "new.txt"]);
    std::fs::write(
        base.join("new.txt"),
        "line1\nline2-main-edited\nline3\nline4\nline5\n",
    )
    .unwrap();
    git(&["add", "new.txt"]);
    git(&["commit", "--no-edit"]);

    let merge_hash = git(&["rev-parse", "HEAD"]).trim().to_string();
    let req = DiffRequest {
        working_dir: base.to_path_buf(),
        path: "new.txt".to_string(),
        old_path: Some("old.txt".to_string()),
        left_rev: format!("{merge_hash}^1"),
        right_rev: merge_hash.clone(),
        left_label: "parent".to_string(),
        right_label: "merge".to_string(),
        remerge_diff: true,
    };

    match load_and_compute_diff(&req) {
        DiffLoadResult::Ready { rows, .. } => {
            assert!(
                rows.iter()
                    .any(|r| r.kind == DiffLineKind::Delete && r.text == "line2-main"),
                "expected deleted line2-main in {:?}",
                rows
            );
            assert!(
                rows.iter()
                    .any(|r| r.kind == DiffLineKind::Insert && r.text == "line2-main-edited"),
                "expected inserted line2-main-edited in {:?}",
                rows
            );
        }
        other => panic!("expected Ready, got {:?}", other),
    }
}

/// 外部 Diff ツール（WinMerge）向けペインラベルのフォーマットを検証する。
#[test]
fn test_format_winmerge_pane_label() {
    assert_eq!(
        format_winmerge_pane_label("src/views/diff_view.rs", "HEAD"),
        "diff_view.rs (HEAD)"
    );
    assert_eq!(
        format_winmerge_pane_label("README.md", "Index (:0)"),
        "README.md (Index (:0))"
    );
    assert_eq!(format_winmerge_pane_label("", "HEAD"), "HEAD");
}

/// 左右の読み取り専用フラグに応じた WinMerge 起動引数の組み立てを検証する。
#[test]
fn test_build_winmerge_diff_args() {
    assert_eq!(
        build_winmerge_diff_args(true, true, "a (HEAD)", "a (Index (:0))"),
        vec![
            "/e",
            "/u",
            "/wl",
            "/wr",
            "/dl",
            "a (HEAD)",
            "/dr",
            "a (Index (:0))"
        ]
    );
    assert_eq!(
        build_winmerge_diff_args(true, false, "a (Index (:0))", "a (Working Tree)"),
        vec![
            "/e",
            "/u",
            "/wl",
            "/dl",
            "a (Index (:0))",
            "/dr",
            "a (Working Tree)"
        ]
    );
    assert_eq!(
        build_winmerge_diff_args(false, false, "a (L)", "a (R)"),
        vec!["/e", "/u", "/dl", "a (L)", "/dr", "a (R)"]
    );
}

/// 外部 Diff 用一時ファイルが想定の命名・内容・読み取り専用属性で書き出されることを検証する。
#[test]
fn test_write_temp_diff_file_with_fallback_writes_primary() {
    let base = crate::test_support::TestTempDir::new("crustgit_diff_write_test");

    let written = write_temp_diff_file_with_fallback(
        &base,
        "src/views/diff_view.rs",
        "left",
        42,
        7,
        "left",
        b"hello diff",
    )
    .unwrap();

    assert_eq!(written, base.join("diff_view_left_42_7.rs"));
    assert_eq!(std::fs::read(&written).unwrap(), b"hello diff");
    assert!(
        std::fs::metadata(&written)
            .unwrap()
            .permissions()
            .readonly(),
        "temp diff file must be readonly"
    );
}

/// ワーキングツリー比較時に実ファイルの書き込み権限が維持され、`readonly=false` で返されることを検証する。
#[test]
fn test_resolve_external_diff_panes_working_tree_preserves_writable_file() {
    let base = crate::test_support::TestTempDir::new("crustgit_diff_resolve_wt");
    let repo_dir = base.join("repo");
    let tmp_dir = base.join("tmp");
    std::fs::create_dir_all(&repo_dir).unwrap();
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let real_file = repo_dir.join("note.txt");
    std::fs::write(&real_file, b"working tree content").unwrap();
    assert!(
        !std::fs::metadata(&real_file)
            .unwrap()
            .permissions()
            .readonly()
    );

    let req = DiffRequest {
        working_dir: repo_dir.clone(),
        path: "note.txt".to_string(),
        old_path: None,
        left_rev: WORKING_TREE_REV.to_string(),
        right_rev: WORKING_TREE_REV.to_string(),
        left_label: "Working Tree".to_string(),
        right_label: "Working Tree".to_string(),
        remerge_diff: false,
    };

    let (left_path, left_ro, right_path, right_ro) =
        resolve_external_diff_panes(&req, &tmp_dir, std::process::id(), 0).unwrap();

    assert_eq!(left_path, real_file);
    assert!(!left_ro);
    assert_eq!(right_path, real_file);
    assert!(!right_ro);
    assert!(
        !std::fs::metadata(&real_file)
            .unwrap()
            .permissions()
            .readonly(),
        "working tree file must remain writable"
    );
}

/// ワーキングツリー読み込み時にパストラバーサルや絶対パスが拒否されてエラーになることを検証する。
#[test]
fn test_load_and_compute_diff_rejects_unsafe_working_tree_paths() {
    let base = crate::test_support::TestTempDir::new("crustgit_diff_unsafe_wt_path");
    let repo_dir = base.join("repo");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let secret_file = base.join("secret.txt");
    std::fs::write(&secret_file, "top-secret").unwrap();
    let abs_path = secret_file.to_string_lossy().to_string();

    for bad_path in ["../secret.txt", abs_path.as_str()] {
        let req = DiffRequest {
            working_dir: repo_dir.clone(),
            path: bad_path.to_string(),
            old_path: None,
            left_rev: WORKING_TREE_REV.to_string(),
            right_rev: WORKING_TREE_REV.to_string(),
            left_label: "Working Tree".to_string(),
            right_label: "Working Tree".to_string(),
            remerge_diff: false,
        };

        match load_and_compute_diff(&req) {
            DiffLoadResult::Error(msg) => {
                assert!(!msg.is_empty(), "error message must not be empty");
            }
            other => panic!("expected Error for {bad_path:?}, got {other:?}"),
        }
    }
}
