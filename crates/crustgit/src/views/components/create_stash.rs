//! 新規 Stash 作成（`git stash push`）モーダル UI コンポーネント。

use std::path::{Path, PathBuf};
use std::process::Stdio;

use iced::widget::{button, checkbox, column, container, row, space, text, text_input};
use iced::{Alignment, Background, Border, Element, Task};

use crate::git::output::{decode_git_output, format_git_command_error};
use crate::git::repo::GitRepo;
use crate::i18n::{Lang, TextKey, tr};
use crate::logger;

/// `Create Stash` モーダル用のメッセージ。
#[derive(Debug, Clone)]
pub enum CreateStashMsg {
    /// Stash メッセージ入力欄の変更。
    MessageChanged(String),
    /// 「未追跡ファイルを含める (`-u`)」チェックボックスの切り替え。
    ToggleIncludeUntracked(bool),
    /// 「インデックスを保持する (`--keep-index`)」チェックボックスの切り替え。
    ToggleKeepIndex(bool),
    /// Stash 作成の実行（Enter キーまたは Stash ボタン押下）。
    Submit,
    /// モーダルのキャンセル（Cancel ボタン押下）。
    Cancel,
    /// バックグラウンドの `git stash push` 実行完了通知（リクエスト ID と結果）。
    PushFinished(u64, Result<bool, String>),
}

/// `Create Stash` モーダルの更新結果。
pub enum CreateStashOutcome {
    /// モーダル継続表示。
    Open,
    /// キャンセルにより閉じた。
    Closed,
    /// Stash 作成成功により閉じた（親画面の Refresh が必要）。
    Created,
    /// 保存する変更がなかった（`"No local changes to save"`）。
    NoChanges,
    /// 作成失敗（エラーメッセージ付き）。
    Failed(String),
}

/// 新規 Stash 作成（`git stash push`）モーダル状態。
#[derive(Debug, Clone)]
pub struct CreateStashState {
    /// 対象 Git リポジトリの作業ディレクトリ。
    working_dir: PathBuf,
    /// ユーザーが入力した Stash メッセージ（任意）。
    message: String,
    /// `-u` (`--include-untracked`) オプションを有効にするか。
    include_untracked: bool,
    /// `--keep-index` オプションを有効にするか。
    keep_index: bool,
    /// `git stash push` 実行中フラグ（二重送信防止および UI 無効化用）。
    loading: bool,
    /// 非同期リクエストの世代管理 ID（古いレスポンスの破棄用）。
    request_id: u64,
}

impl CreateStashState {
    /// 新しい `CreateStashState` インスタンスを生成します。
    pub fn new(working_dir: PathBuf) -> Self {
        Self {
            working_dir,
            message: String::new(),
            include_untracked: false,
            keep_index: false,
            loading: false,
            request_id: 0,
        }
    }

    /// `git stash push` をバックグラウンドで実行中かどうかを返します。
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// メッセージを処理し、非同期タスクと結果（`CreateStashOutcome`）を返します。
    pub fn update(&mut self, msg: CreateStashMsg) -> (Task<CreateStashMsg>, CreateStashOutcome) {
        match msg {
            CreateStashMsg::MessageChanged(s) => {
                // 入力された Stash メッセージを保持
                self.message = s;
                (Task::none(), CreateStashOutcome::Open)
            }
            CreateStashMsg::ToggleIncludeUntracked(v) => {
                // `-u` オプションの状態を更新
                self.include_untracked = v;
                (Task::none(), CreateStashOutcome::Open)
            }
            CreateStashMsg::ToggleKeepIndex(v) => {
                // `--keep-index` オプションの状態を更新
                self.keep_index = v;
                (Task::none(), CreateStashOutcome::Open)
            }
            // キャンセル時は即座にモーダルを閉じる（ただし実行中は無視する）
            CreateStashMsg::Cancel => {
                if self.loading {
                    return (Task::none(), CreateStashOutcome::Open);
                }
                (Task::none(), CreateStashOutcome::Closed)
            }
            CreateStashMsg::Submit => {
                // 既に実行中なら二重実行を防ぐ
                if self.loading {
                    return (Task::none(), CreateStashOutcome::Open);
                }
                // リクエスト ID をインクリメントしてローディング状態へ移行
                self.request_id += 1;
                let req_id = self.request_id;
                self.loading = true;

                // チェックボックスとメッセージ入力に応じて `git stash push` の引数を組み立てる
                let mut args = vec!["stash".to_string(), "push".to_string()];
                if self.include_untracked {
                    args.push("-u".to_string());
                }
                if self.keep_index {
                    args.push("--keep-index".to_string());
                }
                let trimmed = self.message.trim();
                if !trimmed.is_empty() {
                    args.push("-m".to_string());
                    args.push(trimmed.to_string());
                }

                // バックグラウンドスレッドで `git stash push` を非同期実行
                let dir = self.working_dir.clone();
                let task =
                    Task::perform(async move { run_git_stash_push(&dir, &args) }, move |res| {
                        CreateStashMsg::PushFinished(req_id, res)
                    });
                (task, CreateStashOutcome::Open)
            }
            CreateStashMsg::PushFinished(req_id, res) => {
                // 古いリクエストの結果であれば無視する
                if req_id != self.request_id {
                    return (Task::none(), CreateStashOutcome::Open);
                }
                self.loading = false;
                // 実行結果に応じて親画面へ通知する Outcome を決定
                match res {
                    Ok(true) => (Task::none(), CreateStashOutcome::Created),
                    Ok(false) => (Task::none(), CreateStashOutcome::NoChanges),
                    Err(e) => (Task::none(), CreateStashOutcome::Failed(e)),
                }
            }
        }
    }

    /// モーダル UI を描画します。
    pub fn view(&self, lang: Lang) -> Element<'_, CreateStashMsg> {
        // 1. Stash メッセージ入力欄（ローディング中は編集・送信を無効化）
        let mut msg_input = text_input("Stash message (optional)...", &self.message);
        if !self.loading {
            msg_input = msg_input
                .on_input(CreateStashMsg::MessageChanged)
                .on_submit(CreateStashMsg::Submit);
        }

        // 2. オプションチェックボックス（未追跡ファイルを含める / インデックスを保持）
        let mut chk_untracked = checkbox(self.include_untracked)
            .label(tr(lang, TextKey::StashIncludeUntracked))
            .size(15)
            .text_size(13);
        let mut chk_keep = checkbox(self.keep_index)
            .label(tr(lang, TextKey::StashKeepIndex))
            .size(15)
            .text_size(13);
        if !self.loading {
            chk_untracked = chk_untracked.on_toggle(CreateStashMsg::ToggleIncludeUntracked);
            chk_keep = chk_keep.on_toggle(CreateStashMsg::ToggleKeepIndex);
        }

        // 3. フッターアクションボタン（Stash 実行 / Cancel）
        let mut cancel_btn =
            button(text(tr(lang, TextKey::CancelButton)).size(13)).padding([6, 14]);
        let mut stash_btn =
            button(text(if self.loading { "Stashing..." } else { "Stash" }).size(13))
                .padding([6, 14]);
        if !self.loading {
            cancel_btn = cancel_btn.on_press(CreateStashMsg::Cancel);
            stash_btn = stash_btn.on_press(CreateStashMsg::Submit);
        }

        // 4. モーダルカード全体のレイアウト構築（幅 440px）
        let card = container(
            column![
                text(tr(lang, TextKey::CreateStashTitle)).size(16),
                text(tr(lang, TextKey::StashMessageLabel)).size(13),
                msg_input.size(13).padding(6),
                chk_untracked.size(13),
                chk_keep.size(13),
                row![space::horizontal(), stash_btn, cancel_btn]
                    .spacing(8)
                    .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .width(440)
        .padding(16)
        .style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::SurfaceCardBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::SurfaceCardBorder.from_iced(theme),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..Default::default()
        });

        card.into()
    }
}

/// `git stash push` を実行し、実際に Stash が作成された場合は `Ok(true)`、
/// `"No local changes to save"` で終了した場合は `Ok(false)` を返します。
fn run_git_stash_push(working_dir: &Path, args: &[String]) -> Result<bool, String> {
    let cmd_str = format!("git {}", args.join(" "));
    logger::log_line("STASH_ACT", &format!("cwd={:?} cmd={cmd_str}", working_dir));
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(args).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run `{cmd_str}`: {e}"))?;
    if !out.status.success() {
        let msg = format_git_command_error(&out, &cmd_str);
        logger::log_line("ERROR", &msg);
        return Err(msg);
    }
    if is_no_local_changes_output(&out.stdout, &out.stderr) {
        logger::log_line("STASH_ACT", "No local changes to save");
        return Ok(false);
    }
    Ok(true)
}

/// `git stash push` の出力が「保存する変更なし（`No local changes to save`）」かどうかを判定します。
pub fn is_no_local_changes_output(stdout: &[u8], stderr: &[u8]) -> bool {
    let out_s = decode_git_output(stdout);
    let err_s = decode_git_output(stderr);
    out_s.contains("No local changes to save") || err_s.contains("No local changes to save")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `git stash push` の出力から「保存するローカル変更なし」を stdout / stderr 両方で判定できることを検証する。
    #[test]
    fn test_is_no_local_changes_output() {
        // stdout に含まれる場合
        assert!(is_no_local_changes_output(
            b"No local changes to save\n",
            b""
        ));
        // stderr に含まれる場合
        assert!(is_no_local_changes_output(
            b"",
            b"No local changes to save\n"
        ));
        // 正常にスタッシュが作成された場合
        assert!(!is_no_local_changes_output(
            b"Saved working directory and index state WIP on main: abcdef0 msg\n",
            b""
        ));
    }
}
