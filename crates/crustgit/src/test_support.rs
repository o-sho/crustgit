//! ユニットテスト共通サポートモジュール。

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// テスト用の一時ディレクトリガード。
///
/// `pid` と `AtomicU64` の連番を組み合わせて一意なパスを `%TEMP%` 配下に作成し、
/// `Drop` 時に `readonly` 属性を解除しつつ再帰的に削除します。
pub struct TestTempDir {
    path: PathBuf,
}

impl TestTempDir {
    /// 指定プレフィックスを用いて一意な一時ディレクトリを作成して返します。
    pub fn new(prefix: &str) -> Self {
        let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("{prefix}_{}_{seq}", std::process::id()));
        remove_dir_all_force(&path);
        fs::create_dir_all(&path).expect("failed to create test temp dir");
        Self { path }
    }

    /// 一時ディレクトリのパスを返します。
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Deref for TestTempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.path
    }
}

impl AsRef<Path> for TestTempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        remove_dir_all_force(&self.path);
    }
}

/// 指定ディレクトリ配下の `readonly` 属性を解除してから `remove_dir_all` を実行します。
fn remove_dir_all_force(path: &Path) {
    if !path.exists() {
        return;
    }
    if fs::remove_dir_all(path).is_ok() {
        return;
    }
    clear_readonly_recursive(path);
    let _ = fs::remove_dir_all(path);
}

fn clear_readonly_recursive(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            let _ = fs::set_permissions(path, perms);
        }
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            if entry_path.is_dir() {
                clear_readonly_recursive(&entry_path);
            } else if let Ok(meta) = fs::metadata(&entry_path) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(&entry_path, perms);
                }
            }
        }
    }
}
