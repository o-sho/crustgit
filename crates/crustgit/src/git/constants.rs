//! Git 固有の定数定義モジュール。

/// Git の空ツリーオブジェクトを表す固定 SHA-1 ハッシュ（新規ファイルや Unborn HEAD 時の比較元）。
pub const EMPTY_TREE_HASH: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Git の空ツリーオブジェクトを表す固定 SHA-256 ハッシュ。
pub const EMPTY_TREE_HASH_SHA256: &str =
    "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321";

/// ハッシュ長に応じて適切な空ツリーハッシュ（SHA-1 / SHA-256）を返します。
pub fn empty_tree_hash_for(hash: &str) -> &'static str {
    if hash.len() == 64 {
        EMPTY_TREE_HASH_SHA256
    } else {
        EMPTY_TREE_HASH
    }
}
