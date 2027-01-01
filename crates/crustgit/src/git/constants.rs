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

/// 指定した文字列が SHA-1 または SHA-256 の空ツリーハッシュかを判定します。
pub fn is_empty_tree_hash(rev: &str) -> bool {
    rev == EMPTY_TREE_HASH || rev == EMPTY_TREE_HASH_SHA256
}

/// 指定した文字列が完全長コミットハッシュ（SHA-1: 40桁 / SHA-256: 64桁の16進文字列）かを判定します。
pub fn is_full_commit_hash(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_tree_hash_for_sha1_and_sha256() {
        let sha1 = "a".repeat(40);
        let sha256 = "b".repeat(64);
        assert_eq!(empty_tree_hash_for(&sha1), EMPTY_TREE_HASH);
        assert_eq!(empty_tree_hash_for(&sha256), EMPTY_TREE_HASH_SHA256);
        assert_eq!(empty_tree_hash_for("deadbeef"), EMPTY_TREE_HASH);
    }

    #[test]
    fn test_is_empty_tree_hash() {
        assert!(is_empty_tree_hash(EMPTY_TREE_HASH));
        assert!(is_empty_tree_hash(EMPTY_TREE_HASH_SHA256));
        assert!(!is_empty_tree_hash(""));
        assert!(!is_empty_tree_hash("HEAD"));
        assert!(!is_empty_tree_hash(&"0".repeat(40)));
        assert!(!is_empty_tree_hash(&"0".repeat(64)));
    }

    #[test]
    fn test_is_full_commit_hash() {
        assert!(is_full_commit_hash(EMPTY_TREE_HASH));
        assert!(is_full_commit_hash(EMPTY_TREE_HASH_SHA256));
        assert!(is_full_commit_hash(&"a".repeat(40)));
        assert!(is_full_commit_hash(&"A".repeat(64)));
        assert!(!is_full_commit_hash(&"g".repeat(40)));
        assert!(!is_full_commit_hash(&"g".repeat(64)));
        assert!(!is_full_commit_hash(&"a".repeat(39)));
        assert!(!is_full_commit_hash(&"a".repeat(63)));
        assert!(!is_full_commit_hash("HEAD"));
    }
}
