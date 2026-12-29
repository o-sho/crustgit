//! コンソール画面のストリーミング補助データおよび汎用ヘルパー。

use std::path::Path;
use std::sync::{Arc, Mutex};

use iced::futures::channel::mpsc::UnboundedReceiver;
use iced::futures::{StreamExt, stream};

use crate::git::output::strip_ansi;
use crate::git::stream::GitStreamEvent;
use crate::git::validate::{validate_clone_dir_name, validate_git_url};

/// `Subscription::run_with` へ `run_id` と `rx_arc` を渡すための `Hash` 対応ラッパ。
pub(super) struct StreamSubData(
    pub(super) u64,
    pub(super) Arc<Mutex<Option<UnboundedReceiver<GitStreamEvent>>>>,
);

impl std::hash::Hash for StreamSubData {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

pub(super) fn build_git_stream(
    data: &StreamSubData,
) -> iced::futures::stream::BoxStream<'static, GitStreamEvent> {
    let rx_opt = data.1.lock().ok().and_then(|mut g| g.take());
    match rx_opt {
        Some(rx) => rx.boxed(),
        None => stream::empty().boxed(),
    }
}

pub(super) fn cleanup_target_arg(working_dir: &Path, anchor_path: &Path) -> Option<String> {
    if anchor_path == working_dir {
        return None;
    }
    if let Ok(rel) = anchor_path.strip_prefix(working_dir) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if !s.is_empty() && s != "." {
            return Some(s);
        }
    }
    None
}

pub(super) fn detect_push_rejected<S: AsRef<str>>(logs: impl IntoIterator<Item = S>) -> bool {
    logs.into_iter().any(|l| {
        let plain = strip_ansi(l.as_ref());
        plain.contains("[rejected]")
            || plain.contains("fetch first")
            || plain.contains("non-fast-forward")
    })
}

pub(super) fn detect_pull_conflict<S: AsRef<str>>(logs: impl IntoIterator<Item = S>) -> bool {
    logs.into_iter().any(|l| {
        let plain = strip_ansi(l.as_ref());
        plain.contains("CONFLICT")
            || plain.contains("Applying autostash resulted in conflicts")
            || plain.contains("Merge conflict")
    })
}

/// 指定文字列が Git URL (http/https/ssh/git/git@) の安全なフォーマットかを判定します。
pub fn is_git_url(s: &str) -> bool {
    validate_git_url(s).is_ok()
}

/// Git URL からリポジトリ名を抽出します（例: `.../repo.git` -> `repo`）。
/// 抽出した名前が安全な単一ディレクトリ名でない場合は `None` を返します。
pub fn extract_repo_name(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let last = trimmed.rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    if validate_clone_dir_name(name).is_ok() {
        Some(name.to_string())
    } else {
        None
    }
}
