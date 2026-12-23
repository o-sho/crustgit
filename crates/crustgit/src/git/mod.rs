//! Git コマンド実行・出力解析・検証・クエリ・状態判定モジュール群（UI / i18n 非依存）。
//!
//! 責務ごとに以下のサブモジュールへ分割されています。呼び出し側はサブモジュール明示
//! （例: `crate::git::command::new_git_command`）で参照してください。
//! - [`constants`][]: `EMPTY_TREE_HASH` 等の Git 定数
//! - [`command`][]: Git 実行ファイル解決、`Command` 生成、環境変数・Askpass 制御
//! - [`output`][]: 出力バイト列デコード、ANSI 除去、表示テキストサニタイズ、エラー整形
//! - [`stream`][]: 非同期ストリーミング実行
//! - [`sequence`][]: 同期コマンド列実行
//! - [`validate`][]: URL・ディレクトリ名・Ref 名・リモート名・リビジョン検証
//! - [`refs`][]: 参照名衝突検査
//! - [`status`][]: `SpecialStatus`・`index.lock`・未マージファイル判定
//! - [`query`][]: `.git` ディレクトリ解決・状態確認・`git gui blame` 起動
//! - [`repo`][]: `working_dir` を束ねる [`repo::GitRepo`] ラッパー

pub mod command;
pub mod constants;
pub mod output;
pub mod query;
pub mod refs;
pub mod repo;
pub mod sequence;
pub mod status;
pub mod stream;
pub mod validate;
