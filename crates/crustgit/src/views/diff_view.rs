//! 内蔵簡易 Diff ビューア（Unified 1 ペイン型）UI モジュール。
//!
//! 任意のリビジョンペア（`HEAD` vs `:0`、`:0` vs `WORKING_TREE`、`stash@{n}^` vs `stash@{n}` 等）の
//! バイト列を非同期で取得し、左右独立のエンコード/バイナリ判定、5MB / 10,000文字ガードを経て
//! `similar` クレートによる行ベース差分を単一の双方向仮想スクロールで描画します。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;

use iced::futures::channel::oneshot;
use iced::widget::{
    button, column, container, operation, row, scrollable, space, text, Id, Space,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Subscription, Task};
use similar::{DiffOp, TextDiff};

use crate::encoding::{detect_and_decode, FileFormat, LineEnding};
use crate::fonts::{icons, load_app_fonts_with_default, ICON_FONT};
use crate::git::command::strip_unc_prefix;
use crate::git::constants::EMPTY_TREE_HASH;
use crate::git::output::decode_git_output;
use crate::git::repo::GitRepo;
use crate::i18n::{tr, Lang, TextKey};
use crate::settings::{detect_external_tools, AppSettings, DetectedTools, DiffMergeToolKind};
use crate::views::components::table_utils::cached_text;

/// 作業ツリー上のファイルを直接読み込むための特別リビジョン識別子。
pub const WORKING_TREE_REV: &str = "WORKING_TREE";

/// Diff 画面のデフォルトウィンドウ幅。
const DEFAULT_WINDOW_WIDTH: f32 = 900.0;
/// Diff 画面のデフォルトウィンドウ高さ。
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;
/// Diff 画面の最小ウィンドウ幅。
const MIN_WINDOW_WIDTH: f32 = 640.0;
/// Diff 画面の最小ウィンドウ高さ。
const MIN_WINDOW_HEIGHT: f32 = 480.0;

/// 差分表示を許可する最大ファイルサイズ（5MB）。
pub const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;

/// 差分表示を許可する1行あたりの最大文字数（10,000文字）。
pub const MAX_LINE_CHARS: usize = 10_000;

/// 内蔵簡易 Diff ビューアへの起動リクエスト。
#[derive(Debug, Clone)]
pub struct DiffRequest {
    /// リポジトリのルート作業ディレクトリ。
    pub working_dir: PathBuf,
    /// 表示対象のリポジトリ相対パス。
    pub path: String,
    /// リネーム・コピー時の変更前パス。
    pub old_path: Option<String>,
    /// 比較元リビジョン（例: `"HEAD"`, `":0"`, `"stash@{0}^"`, `EMPTY_TREE_HASH`）。
    pub left_rev: String,
    /// 比較先リビジョン（例: `":0"`, `"WORKING_TREE"`, `"stash@{0}"`）。
    pub right_rev: String,
    /// ヘッダー表示用の左側ラベル。
    pub left_label: String,
    /// ヘッダー表示用の右側ラベル。
    pub right_label: String,
    /// マージコミットの `--remerge-diff` モードを有効にするフラグ。
    pub remerge_diff: bool,
}

/// 差分行の変更種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    /// 変更なし。
    Equal,
    /// 削除行（左側のみ）。
    Delete,
    /// 追加行（右側のみ）。
    Insert,
}

/// Unified 1 ペインの 1 行分の表示データ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    /// 比較元（旧）の 1-based 行番号（追加行の場合は `None`）。
    pub left_line_no: Option<usize>,
    /// 比較先（新）の 1-based 行番号（削除行の場合は `None`）。
    pub right_line_no: Option<usize>,
    /// 行種別（`Equal` / `Delete` / `Insert`）。
    pub kind: DiffLineKind,
    /// 行テキスト。
    pub text: String,
}

/// カラムヘッダー内のメタデータセル（エンコード / 改行コード）の強調表示スタイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderCellStyle {
    /// 差分・警告なし（背景塗りなし＋通常文字色）。
    Normal,
    /// 左右リビジョン間に差異あり（アンバー帯＋白文字）。
    Diff,
    /// 改行コード混在（`LineEnding::Mixed`）検知（クリムゾン帯＋白文字）。
    Mixed,
}

/// 左右ペイン別のエンコード・改行コードバッジ表示情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaneFormatBadges {
    pub left_enc: String,
    pub left_eol: String,
    pub right_enc: String,
    pub right_eol: String,
    pub left_enc_style: HeaderCellStyle,
    pub right_enc_style: HeaderCellStyle,
    pub left_eol_style: HeaderCellStyle,
    pub right_eol_style: HeaderCellStyle,
}

/// 非同期差分読み込み結果。
#[derive(Debug, Clone)]
pub enum DiffLoadResult {
    /// 差分計算完了。
    Ready {
        rows: Vec<DiffRow>,
        badges: PaneFormatBadges,
        left_empty: bool,
        right_empty: bool,
    },
    /// 5MB または 10,000 文字制限超過によるスキップ。
    SkippedLargeFile {
        badges: Option<PaneFormatBadges>,
    },
    /// バイナリファイル検知によるスキップ。
    BinarySkipped,
    /// 読み込みエラー。
    Error(String),
}

/// Diff 行表示専用のテーマカラーキャッシュ（`render_diff_table()` ごとに 1 回解決）。
#[derive(Debug, Clone, Copy)]
struct DiffViewColors {
    equal_fg: Color,
    del_bg: Color,
    del_fg: Color,
    add_bg: Color,
    add_fg: Color,
    line_number: Color,
}

impl DiffViewColors {
    fn from_theme(resolved_theme: crate::theme::ResolvedTheme) -> Self {
        Self {
            equal_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffEqualText),
            del_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelBg),
            del_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffDelText),
            add_bg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddBg),
            add_fg: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffAddText),
            line_number: crate::theme::color(resolved_theme, crate::theme::ColorKey::DiffLineNumber),
        }
    }
}

/// 5 桁右寄せ行番号の固定幅単一バッファキャッシュ（1..=99,999 をアロケーションゼロで借用）。
///
/// `100,000` 行以上の行番号は `format_line_no()` にフォールバックします。
struct LineNumberCache {
    max_cached: usize,
    buf: String,
}

impl LineNumberCache {
    const MAX_CACHED_LINE_NO: usize = 99_999;
    const WIDTH: usize = 5;

    fn from_rows(rows: &[DiffRow]) -> Self {
        let max_line_no = rows
            .iter()
            .filter_map(|r| match (r.left_line_no, r.right_line_no) {
                (Some(l), Some(ri)) => Some(l.max(ri)),
                (Some(l), None) => Some(l),
                (None, Some(ri)) => Some(ri),
                (None, None) => None,
            })
            .max()
            .unwrap_or(0);
        Self::from_max(max_line_no)
    }

    fn from_max(max_line_no: usize) -> Self {
        use std::fmt::Write as _;

        let max_cached = max_line_no.min(Self::MAX_CACHED_LINE_NO);
        let mut buf = String::with_capacity(max_cached * Self::WIDTH);
        for n in 1..=max_cached {
            let _ = write!(&mut buf, "{n:>5}");
        }
        Self { max_cached, buf }
    }

    #[inline]
    fn get<'a>(&'a self, line_no: Option<usize>, show_dash_when_none: bool) -> std::borrow::Cow<'a, str> {
        match line_no {
            Some(n) if n >= 1 && n <= self.max_cached => {
                let start = (n - 1) * Self::WIDTH;
                std::borrow::Cow::Borrowed(&self.buf[start..start + Self::WIDTH])
            }
            _ => format_line_no(line_no, show_dash_when_none),
        }
    }
}

/// ビューアの現在の表示状態。
enum ViewState {
    /// バックグラウンドで取得・差分計算中。
    Loading,
    /// 差分計算完了・表示可能。
    Ready {
        rows: Vec<DiffRow>,
        line_no_cache: LineNumberCache,
        badges: PaneFormatBadges,
        max_chars: usize,
        left_empty: bool,
        right_empty: bool,
    },
    /// ファイルサイズまたは1行文字数上限超過のためスキップ。
    SkippedLargeFile {
        badges: Option<PaneFormatBadges>,
    },
    /// バイナリファイル検知のためスキップ。
    BinarySkipped,
    /// エラー発生。
    Error(String),
}

/// 内蔵簡易 Diff ビューアを別プロセス（独立 OS ウィンドウ）として起動します。
pub fn spawn_builtin_diff(req: &DiffRequest) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let clean_dir = strip_unc_prefix(&req.working_dir);
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--internal-diff")
        .arg(&clean_dir)
        .arg(&req.path)
        .arg("--left-rev")
        .arg(&req.left_rev)
        .arg("--right-rev")
        .arg(&req.right_rev)
        .arg("--left-label")
        .arg(&req.left_label)
        .arg("--right-label")
        .arg(&req.right_label);
    if let Some(old) = &req.old_path {
        cmd.arg("--old-path").arg(old);
    }
    if req.remerge_diff {
        cmd.arg("--remerge-diff");
    }
    if let Err(e) = cmd.spawn() {
        crate::logger::log_line(
            "ERROR",
            &format!("Failed to spawn builtin diff viewer: {e}"),
        );
    }
}

/// `DiffViewApp` のメッセージ。
#[derive(Debug, Clone)]
pub enum Message {
    /// バックグラウンドでの差分計算が完了した。
    DiffLoaded(DiffLoadResult),
    /// Diff テーブルのスクロール位置が更新された。
    Scrolled(scrollable::Viewport),
    /// 前の変更箇所（ハンク）へジャンプする。
    PrevHunk,
    /// 次の変更箇所（ハンク）へジャンプする。
    NextHunk,
    /// ウィンドウを閉じる（Close ボタン / Escape キー）。
    CloseRequested,
}

/// 内蔵簡易 Diff ビューアアプリケーション（独立ウィンドウ）。
pub struct DiffViewApp {
    /// 起動時の比較リクエスト情報。
    req: DiffRequest,
    /// アプリケーション表示言語。
    lang: Lang,
    /// 現在の表示状態。
    state: ViewState,
    /// 仮想スクロール用の現在の縦スクロールオフセット。
    scroll_offset_y: f32,
    /// 仮想スクロール用の現在のビューポート高さ。
    viewport_height: f32,
    /// スクロール制御用 ID。
    scroll_id: Id,
    /// 変更箇所（ハンク）の先頭行インデックス一覧。
    hunk_indices: Vec<usize>,
    /// 現在選択中のハンクカーソル。
    active_hunk_cursor: usize,
}

impl DiffViewApp {
    /// リクエストを受け取り、バックグラウンドで差分データ取得・計算を開始します。
    pub fn new(req: DiffRequest) -> (Self, Task<Message>) {
        // 差分取得・計算はブロッキング I/O（git コマンドやファイル読み込み）を伴うため、
        // 別スレッドで実行し、結果を oneshot チャンネル経由で iced の Task へ渡す。
        let req_clone = req.clone();
        let (tx, rx) = oneshot::channel();
        thread::spawn(move || {
            let result = load_and_compute_diff(&req_clone);
            let _ = tx.send(result);
        });

        let task = Task::perform(
            async move {
                rx.await.unwrap_or_else(|_| {
                    DiffLoadResult::Error("Diff worker thread terminated unexpectedly".to_string())
                })
            },
            Message::DiffLoaded,
        );

        (
            Self {
                req,
                lang: crate::settings::AppSettings::load().language,
                state: ViewState::Loading,
                scroll_offset_y: 0.0,
                viewport_height: 600.0,
                scroll_id: Id::new("diff_view_scroll"),
                hunk_indices: Vec::new(),
                active_hunk_cursor: 0,
            },
            task,
        )
    }

    /// 各種イベント（`Message`）を処理し、アプリケーション状態と非同期タスクを更新します。
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            // バックグラウンドの差分計算完了イベント
            Message::DiffLoaded(result) => {
                match result {
                    DiffLoadResult::Ready {
                        rows,
                        badges,
                        left_empty,
                        right_empty,
                    } => {
                        // 横スクロール幅の算出用に最長行の文字数を計算
                        let max_chars = rows
                            .iter()
                            .map(|r| r.text.chars().count())
                            .max()
                            .unwrap_or(0);
                        // Prev / Next ジャンプ用のハンク先頭行インデックスを抽出
                        self.hunk_indices = compute_hunk_indices(&rows);
                        self.active_hunk_cursor = 0;
                        let line_no_cache = LineNumberCache::from_rows(&rows);
                        self.state = ViewState::Ready {
                            rows,
                            line_no_cache,
                            badges,
                            max_chars,
                            left_empty,
                            right_empty,
                        };
                    }
                    DiffLoadResult::SkippedLargeFile { badges } => {
                        self.state = ViewState::SkippedLargeFile { badges };
                    }
                    DiffLoadResult::BinarySkipped => {
                        crate::logger::log_line(
                            "DIFF_VIEW",
                            &format!("Binary file skipped: {}", self.req.path),
                        );
                        self.state = ViewState::BinarySkipped;
                    }
                    DiffLoadResult::Error(msg) => {
                        self.state = ViewState::Error(msg);
                    }
                }
                Task::none()
            }
            // 仮想スクロール位置・ビューポート高さの更新イベント
            Message::Scrolled(vp) => {
                let new_y = vp.absolute_offset().y;
                let h = vp.bounds().height;
                // 微小な浮動小数点誤差による不要な再描画を防ぐため 0.5px 以上の変化のみ反映
                if (self.scroll_offset_y - new_y).abs() > 0.5 {
                    self.scroll_offset_y = new_y;
                }
                if h > 0.0 && (self.viewport_height - h).abs() > 0.5 {
                    self.viewport_height = h;
                }
                Task::none()
            }
            // 前の変更箇所（ハンク）へ循環ジャンプ
            Message::PrevHunk => {
                if self.hunk_indices.is_empty() {
                    return Task::none();
                }
                self.active_hunk_cursor = if self.active_hunk_cursor == 0 {
                    self.hunk_indices.len() - 1
                } else {
                    self.active_hunk_cursor - 1
                };
                let target_row = self.hunk_indices[self.active_hunk_cursor];
                self.scroll_to_hunk(target_row)
            }
            // 次の変更箇所（ハンク）へ循環ジャンプ
            Message::NextHunk => {
                if self.hunk_indices.is_empty() {
                    return Task::none();
                }
                self.active_hunk_cursor = (self.active_hunk_cursor + 1) % self.hunk_indices.len();
                let target_row = self.hunk_indices[self.active_hunk_cursor];
                self.scroll_to_hunk(target_row)
            }
            // Close ボタンまたは Escape キーによるウィンドウ終了要求
            Message::CloseRequested => iced::window::latest().and_then(iced::window::close),
        }
    }

    /// キーボードイベントを購読し、Escape キー押下でウィンドウを閉じるメッセージを発行します。
    pub fn subscription(&self) -> Subscription<Message> {
        iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::KeyPressed {
                key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                ..
            } => Some(Message::CloseRequested),
            _ => None,
        })
    }

    /// Diff ビューア全体の UI（ヘッダー・ボディ・フッター）を構築します。
    pub fn view(&self) -> Element<'_, Message> {
        // リネーム時は "新パス [← 旧パス]" 形式で表示
        let path_label = if let Some(old) = &self.req.old_path {
            format!("{} [← {}]", self.req.path, old)
        } else {
            self.req.path.clone()
        };

        // エンコード・改行コードバッジ（読み込み完了時または行数超過スキップ時のみ存在）
        let badges = match &self.state {
            ViewState::Ready { badges, .. } => Some(badges),
            ViewState::SkippedLargeFile { badges } => badges.as_ref(),
            _ => None,
        };

        // ハンク（変更箇所）件数バッジと Prev / Next ナビゲーションボタンの構築
        let hunk_count = self.hunk_indices.len();
        let has_hunks = hunk_count > 0;
        let hunk_badge_text = if has_hunks {
            format!("Changes: {} / {}", self.active_hunk_cursor + 1, hunk_count)
        } else {
            "Changes: 0".to_string()
        };
        let resolved_theme = crate::theme::current_resolved_theme();
        let hunk_badge = crate::views::badge_container(
            text(hunk_badge_text).size(12),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeNeutralBg),
        );

        let mut prev_btn = button(
            row![
                text(icons::CHEVRON_UP.to_string()).font(ICON_FONT).size(12),
                text("Prev").size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 8]);
        let mut next_btn = button(
            row![
                text("Next").size(12),
                text(icons::CHEVRON_DOWN.to_string())
                    .font(ICON_FONT)
                    .size(12),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([4, 8]);
        // 変更箇所が存在する場合のみボタンを有効化（on_press 未設定時は無効状態になる）
        if has_hunks {
            prev_btn = prev_btn.on_press(Message::PrevHunk);
            next_btn = next_btn.on_press(Message::NextHunk);
        }

        // --- 1. ヘッダー部: トップバー（アイコン + タイトル + パス + ハンク操作）+ 左右カラムヘッダー ---
        let top_bar = row![
            text(icons::DIFF.to_string())
                .font(ICON_FONT)
                .size(16)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderIcon)),
            text("Diff").size(16),
            text("|").size(14).color(crate::theme::color(resolved_theme, crate::theme::ColorKey::HeaderSeparator)),
            text(path_label)
                .size(14)
                .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextSecondary)),
            space::horizontal(),
            hunk_badge,
            prev_btn,
            next_btn,
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let header = column![
            top_bar,
            render_pane_column_headers(&self.req.left_label, &self.req.right_label, badges),
        ]
        .spacing(8)
        .padding([8, 12]);

        // --- 2. ボディ部: 現在の ViewState に応じたメインコンテンツ ---
        let body: Element<'_, Message> = match &self.state {
            ViewState::Loading => container(text("Loading...").size(14))
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into(),
            ViewState::SkippedLargeFile { .. } => container(
                crate::views::badge_container(
                    text(tr(self.lang, TextKey::LargeFileSkipMessage)).size(13),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([6, 10]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::BinarySkipped => container(
                crate::views::badge_container(
                    text(tr(self.lang, TextKey::BinaryFileSkipMessage)).size(13),
                    crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg),
                )
                .padding([6, 10]),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::Error(msg) => container(
                text(msg)
                    .size(13)
                    .color(crate::theme::color(resolved_theme, crate::theme::ColorKey::TextError)),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .padding(24)
            .into(),
            ViewState::Ready {
                rows,
                line_no_cache,
                max_chars,
                left_empty,
                right_empty,
                ..
            } => render_diff_table(
                rows,
                line_no_cache,
                *max_chars,
                *left_empty,
                *right_empty,
                self.scroll_offset_y,
                self.viewport_height,
                self.scroll_id.clone(),
                resolved_theme,
            ),
        };

        // --- 3. フッター部: 右寄せの Close ボタン ---
        let footer = container(
            row![
                space::horizontal(),
                button(text(tr(self.lang, TextKey::CloseButton)).size(13))
                    .on_press(Message::CloseRequested),
            ]
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill);

        // 全体を縦積み（ヘッダー / ボディ / フッター）で配置
        column![header, body, footer]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    /// 指定した行インデックスへ仮想スクロールを移動します。
    fn scroll_to_hunk(&mut self, row_idx: usize) -> Task<Message> {
        const ROW_HEIGHT: f32 = 22.0;
        let total_rows = match &self.state {
            ViewState::Ready { rows, .. } => rows.len(),
            _ => 0,
        };
        // 対象行の2行上が先頭に来るようにオフセットを計算（前後のコンテキストを見やすくするため）
        let max_y = (total_rows as f32 * ROW_HEIGHT - self.viewport_height).max(0.0);
        let target_y = ((row_idx.saturating_sub(2) as f32) * ROW_HEIGHT).clamp(0.0, max_y);
        self.scroll_offset_y = target_y;
        operation::scroll_to(
            self.scroll_id.clone(),
            operation::AbsoluteOffset { x: 0.0, y: target_y },
        )
    }
}

/// 連続する変更行（`Delete` / `Insert`）の先頭行インデックス一覧を抽出します。
fn compute_hunk_indices(rows: &[DiffRow]) -> Vec<usize> {
    let mut indices = Vec::new();
    let mut in_hunk = false;
    for (idx, row) in rows.iter().enumerate() {
        let is_change = matches!(row.kind, DiffLineKind::Delete | DiffLineKind::Insert);
        if is_change && !in_hunk {
            indices.push(idx);
            in_hunk = true;
        } else if !is_change {
            in_hunk = false;
        }
    }
    indices
}

/// 内蔵簡易 Diff ビューアを起動します。
pub fn run_diff_view(req: DiffRequest) {
    let _ = iced::application(
        move || DiffViewApp::new(req.clone()),
        DiffViewApp::update,
        DiffViewApp::view,
    )
    .title(|state: &DiffViewApp| format!("CrustGit - Diff ({})", state.req.path))
    .subscription(DiffViewApp::subscription)
    .theme({
        let t = crate::theme::current_resolved_theme().iced_theme();
        move |_: &DiffViewApp| t.clone()
    })
    .window(iced::window::Settings {
        size: iced::Size::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
        position: iced::window::Position::Centered,
        min_size: Some(iced::Size::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)),
        ..Default::default()
    })
    .settings({
        let (app_fonts, default_font) = load_app_fonts_with_default();
        iced::Settings {
            fonts: app_fonts,
            default_font,
            default_text_size: iced::Pixels(13.0),
            ..Default::default()
        }
    })
    .run();
}


/// 単一の双方向仮想スクロール（`scrollable::Direction::Both`）で Unified Diff を描画します。
/// 子要素の幅には `Length::Shrink` を指定し、水平方向の `Fill` 伝播を回避します。
#[allow(clippy::too_many_arguments)]
fn render_diff_table<'a>(
    rows: &'a [DiffRow],
    line_no_cache: &'a LineNumberCache,
    max_chars: usize,
    left_empty: bool,
    right_empty: bool,
    scroll_offset_y: f32,
    viewport_height: f32,
    scroll_id: Id,
    resolved_theme: crate::theme::ResolvedTheme,
) -> Element<'a, Message> {
    const ROW_HEIGHT: f32 = 22.0;
    let total_rows = rows.len();
    // 仮想スクロールの可視範囲を計算（スクロール時のちらつき防止のため前後 5 行を余分に描画）
    let overscan = 5usize;
    let first_visible = (scroll_offset_y / ROW_HEIGHT).floor().max(0.0) as usize;
    let visible_count = (viewport_height / ROW_HEIGHT).ceil().max(1.0) as usize;
    let start = first_visible.saturating_sub(overscan).min(total_rows);
    let end = (first_visible + visible_count + overscan).min(total_rows);

    // 未描画領域の高さを上下のスペーサーで補い、スクロールバーの全体長を正しく維持する
    let top_spacer = start as f32 * ROW_HEIGHT;
    let bottom_spacer = total_rows.saturating_sub(end) as f32 * ROW_HEIGHT;

    let visible_count_actual = end.saturating_sub(start);
    // 最長行の文字数から横幅を概算（最低 900px を確保）
    let row_width = (140.0 + max_chars as f32 * 8.0).max(900.0);

    let mono = crate::fonts::mono_font();
    let colors = DiffViewColors::from_theme(resolved_theme);

    let mut row_elements: Vec<Element<'a, Message>> = Vec::with_capacity(visible_count_actual + 2);
    if top_spacer > 0.0 {
        row_elements.push(Space::new().height(top_spacer).into());
    }
    for r in &rows[start..end] {
        row_elements.push(render_unified_diff_row(
            r,
            line_no_cache,
            ROW_HEIGHT,
            row_width,
            left_empty,
            right_empty,
            mono,
            colors,
        ));
    }
    if bottom_spacer > 0.0 {
        row_elements.push(Space::new().height(bottom_spacer).into());
    }

    let content = column(row_elements)
        .spacing(0)
        .width(Length::Shrink)
        .height(Length::Shrink);

    // 縦横両方向のスクロールを有効化し、スクロール位置の変化を Message::Scrolled で受け取る
    scrollable(content)
        .id(scroll_id)
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::default(),
            horizontal: scrollable::Scrollbar::default(),
        })
        .on_scroll(Message::Scrolled)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Unified Diff の 1 行分 `[旧行番号(5桁) | 新行番号(5桁) | +/- マーカー | コード本文]` を描画します。
#[allow(clippy::too_many_arguments)]
fn render_unified_diff_row<'a>(
    row_data: &'a DiffRow,
    line_no_cache: &'a LineNumberCache,
    row_height: f32,
    row_width: f32,
    left_empty: bool,
    right_empty: bool,
    mono: iced::Font,
    colors: DiffViewColors,
) -> Element<'a, Message> {
    let (bg, fg, marker) = match row_data.kind {
        DiffLineKind::Equal => (None, colors.equal_fg, " "),
        DiffLineKind::Delete => (Some(Background::Color(colors.del_bg)), colors.del_fg, "-"),
        DiffLineKind::Insert => (Some(Background::Color(colors.add_bg)), colors.add_fg, "+"),
    };

    let ln_color = match row_data.kind {
        DiffLineKind::Equal => colors.line_number,
        DiffLineKind::Delete | DiffLineKind::Insert => fg,
    };

    let left_ln = line_no_cache.get(row_data.left_line_no, left_empty);
    let right_ln = line_no_cache.get(row_data.right_line_no, right_empty);

    let left_ln_widget = cached_text(left_ln).font(mono).size(13.0).color(ln_color);
    let right_ln_widget = cached_text(right_ln).font(mono).size(13.0).color(ln_color);
    let marker_widget = cached_text(marker).font(mono).size(13.0).color(fg);
    let code_widget = cached_text(row_data.text.as_str())
        .font(mono)
        .size(13.0)
        .color(fg);

    container(
        row![left_ln_widget, right_ln_widget, marker_widget, code_widget]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .width(Length::Fixed(row_width))
    .height(row_height)
    .center_y(row_height)
    .padding([1, 6])
    .style(move |_theme| container::Style {
        background: bg,
        ..Default::default()
    })
    .into()
}

/// 行番号セルの表示文字列（5桁右寄せ）を生成します。
/// `line_no` が `None` の場合、ファイル新規追加・削除時（`show_dash_when_none == true`）のみ `-` を表示し、
/// 通常の Diff では何も表示しません（桁位置を揃えるため 5 文字の空白を返します）。
fn format_line_no(line_no: Option<usize>, show_dash_when_none: bool) -> std::borrow::Cow<'static, str> {
    match line_no {
        Some(n) => std::borrow::Cow::Owned(format!("{n:>5}")),
        None if show_dash_when_none => std::borrow::Cow::Borrowed("    -"),
        None => std::borrow::Cow::Borrowed("     "),
    }
}

/// 左右バイト列の取得・バイナリ/サイズ/行長ガード・差分計算を一括実行します。
fn load_and_compute_diff(req: &DiffRequest) -> DiffLoadResult {
    // 1. 比較先（右側）のバイト列を取得
    let right_bytes = match fetch_revision_bytes(&req.working_dir, &req.right_rev, &req.path) {
        Ok(b) => b,
        Err(e) => return DiffLoadResult::Error(e),
    };
    // 2. 比較元（左側）のバイト列を取得（--remerge-diff 時はパッチ逆適用で仮想マージ元を復元）
    let left_bytes = if req.remerge_diff {
        match fetch_remerge_left_bytes(
            &req.working_dir,
            &req.right_rev,
            &req.path,
            req.old_path.as_deref(),
            &right_bytes,
        ) {
            Ok(b) => b,
            Err(e) => return DiffLoadResult::Error(e),
        }
    } else {
        let left_path = req.old_path.as_deref().unwrap_or(&req.path);
        match fetch_revision_bytes(&req.working_dir, &req.left_rev, left_path) {
            Ok(b) => b,
            Err(e) => return DiffLoadResult::Error(e),
        }
    };

    // 3. ファイルサイズ上限（5MB）ガード
    if left_bytes.len() > MAX_FILE_BYTES || right_bytes.len() > MAX_FILE_BYTES {
        return DiffLoadResult::SkippedLargeFile { badges: None };
    }

    // 新規追加・削除ファイル（EMPTY_TREE_HASH または 0 バイト）は空側として扱い、
    // 0 バイトに対する UTF-8/None 判定で反対側との誤ったエンコード差異警告を出さない
    let left_empty = req.left_rev == EMPTY_TREE_HASH || left_bytes.is_empty();
    let right_empty = req.right_rev == EMPTY_TREE_HASH || right_bytes.is_empty();

    // 左右独立でエンコード・改行コード・バイナリ判定を行う（Shift_JIS -> UTF-8 等に対応）
    let mut left_dec = detect_and_decode(&left_bytes);
    let mut right_dec = detect_and_decode(&right_bytes);

    // いずれか片方でもバイナリ判定された場合は差分計算を行わず終了
    if left_dec.format.is_binary || right_dec.format.is_binary {
        return DiffLoadResult::BinarySkipped;
    }

    // .gitattributes の working-tree-encoding 指定がある場合、Git 内部 Blob 側の判定エンコードを正規化
    if let Some(wte) = query_working_tree_encoding(&req.working_dir, &req.path) {
        if !left_empty && req.left_rev != WORKING_TREE_REV {
            left_dec.format.encoding = wte;
        }
        if !right_empty && req.right_rev != WORKING_TREE_REV {
            right_dec.format.encoding = wte;
        }
    }

    let badges = compute_pane_format_badges(
        &left_dec.format,
        left_empty,
        &right_dec.format,
        right_empty,
    );

    // ミニファイ済みファイル等による UI 描画フリーズを防ぐため 10,000 文字超の行をガード
    if has_oversized_line(&left_dec.text) || has_oversized_line(&right_dec.text) {
        return DiffLoadResult::SkippedLargeFile {
            badges: Some(badges),
        };
    }

    let rows = build_diff_rows(&left_dec.text, &right_dec.text);
    DiffLoadResult::Ready {
        rows,
        badges,
        left_empty,
        right_empty,
    }
}

/// `git show --remerge-diff` のパッチを取得し、右側バイト列へ逆適用して仮想マージ元バイト列を復元します。
fn fetch_remerge_left_bytes(
    working_dir: &Path,
    merge_rev: &str,
    rel_path: &str,
    old_path: Option<&str>,
    right_bytes: &[u8],
) -> Result<Vec<u8>, String> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args([
        "show",
        "--remerge-diff",
        "--format=",
        "-p",
        "-U0",
        "--no-color",
        merge_rev,
        "--",
    ]);
    if let Some(old) = old_path {
        cmd.arg(old);
    }
    cmd.arg(rel_path);
    cmd.stdin(Stdio::null());
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git show --remerge-diff: {e}"))?;
    if !output.status.success() {
        return Err(crate::git::output::format_git_command_error(
            &output,
            "git show --remerge-diff",
        ));
    }
    Ok(apply_reverse_unified_patch_for_path(
        right_bytes,
        &output.stdout,
        Some(rel_path),
    ))
}

/// unified diff パッチを右側（変更後）バイト列に逆適用して左側（変更前）バイト列を復元します。
#[cfg_attr(not(test), allow(dead_code))]
fn apply_reverse_unified_patch(right_bytes: &[u8], patch_bytes: &[u8]) -> Vec<u8> {
    apply_reverse_unified_patch_for_path(right_bytes, patch_bytes, None)
}

/// 対象パス（指定時）に一致するセクションの unified diff ハンクのみを右側バイト列に逆適用します。
fn apply_reverse_unified_patch_for_path(
    right_bytes: &[u8],
    patch_bytes: &[u8],
    target_path: Option<&str>,
) -> Vec<u8> {
    let right_lines: Vec<&[u8]> = right_bytes.split_inclusive(|&b| b == b'\n').collect();
    let patch_lines: Vec<&[u8]> = patch_bytes.split_inclusive(|&b| b == b'\n').collect();

    let mut out = Vec::with_capacity(right_bytes.len());
    let mut right_idx: usize = 0;
    let mut i: usize = 0;
    let mut in_target_file = true;

    while i < patch_lines.len() {
        let line = patch_lines[i];
        if let Some(target) = target_path {
            if line.starts_with(b"diff --git ") {
                in_target_file = diff_git_header_matches_path(line, target);
                i += 1;
                continue;
            }
            if !in_target_file {
                i += 1;
                continue;
            }
        }
        if let Some((old_count, new_start, new_count)) = parse_hunk_header(line) {
            let target_idx = if new_count == 0 {
                new_start.min(right_lines.len())
            } else {
                new_start.saturating_sub(1).min(right_lines.len())
            };
            while right_idx < target_idx {
                out.extend_from_slice(right_lines[right_idx]);
                right_idx += 1;
            }
            i += 1;

            let mut old_seen = 0usize;
            let mut new_seen = 0usize;
            while i < patch_lines.len() && (old_seen < old_count || new_seen < new_count) {
                let hline = patch_lines[i];
                if hline.starts_with(b"@@ ") {
                    break;
                } else if let Some(rest) = hline.strip_prefix(b"-") {
                    out.extend_from_slice(rest);
                    old_seen += 1;
                } else if hline.starts_with(b"+") {
                    if right_idx < right_lines.len() {
                        right_idx += 1;
                    }
                    new_seen += 1;
                } else if let Some(rest) = hline.strip_prefix(b" ") {
                    out.extend_from_slice(rest);
                    if right_idx < right_lines.len() {
                        right_idx += 1;
                    }
                    old_seen += 1;
                    new_seen += 1;
                } else if hline.starts_with(b"\\") {
                    // "\ No newline at end of file" はスキップ
                } else {
                    break;
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }

    while right_idx < right_lines.len() {
        out.extend_from_slice(right_lines[right_idx]);
        right_idx += 1;
    }
    out
}

fn diff_git_header_matches_path(line: &[u8], target_path: &str) -> bool {
    let s = String::from_utf8_lossy(line);
    let trimmed = s.trim_end_matches(['\r', '\n']);
    let b_suffix = format!(" b/{target_path}");
    if trimmed.ends_with(&b_suffix) {
        return true;
    }
    let quoted_suffix = format!("\"b/{target_path}\"");
    trimmed.ends_with(&quoted_suffix)
}

/// `@@ -old_start(,old_count)? +new_start(,new_count)? @@` 形式のハンクヘッダをパースします。
fn parse_hunk_header(line: &[u8]) -> Option<(usize, usize, usize)> {
    let s = std::str::from_utf8(line).ok()?;
    let rest = s.strip_prefix("@@ ")?;
    let end = rest.find(" @@")?;
    let ranges = &rest[..end];
    let mut parts = ranges.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;

    let old_count = match old_part.split_once(',') {
        Some((_, c)) => c.parse::<usize>().ok()?,
        None => 1,
    };
    let (new_start, new_count) = match new_part.split_once(',') {
        Some((st, c)) => (st.parse::<usize>().ok()?, c.parse::<usize>().ok()?),
        None => (new_part.parse::<usize>().ok()?, 1),
    };
    Some((old_count, new_start, new_count))
}

/// `.gitattributes` の `working-tree-encoding` 属性を取得し、`encoding_rs::Encoding` へ解決します。
fn query_working_tree_encoding(
    working_dir: &Path,
    rel_path: &str,
) -> Option<&'static encoding_rs::Encoding> {
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["check-attr", "working-tree-encoding", "--", rel_path])
        .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = decode_git_output(&out.stdout);
    let val = stdout
        .lines()
        .next()?
        .split(": working-tree-encoding:")
        .nth(1)?
        .trim();
    if val.is_empty() || matches!(val, "unspecified" | "unset" | "set") {
        return None;
    }
    encoding_rs::Encoding::for_label(val.as_bytes())
}

/// 指定リビジョン（または `WORKING_TREE` / `EMPTY_TREE_HASH`）から対象ファイルの生バイト列を取得します。
fn fetch_revision_bytes(working_dir: &Path, rev: &str, rel_path: &str) -> Result<Vec<u8>, String> {
    if rev == EMPTY_TREE_HASH {
        return Ok(Vec::new());
    }
    if rev == WORKING_TREE_REV {
        let clean_dir = strip_unc_prefix(working_dir);
        let full = clean_dir.join(rel_path);
        if !full.exists() {
            return Ok(Vec::new());
        }
        return std::fs::read(&full).map_err(|e| format!("Failed to read {}: {e}", full.display()));
    }

    let spec = format!("{rev}:{rel_path}");
    let mut cmd = GitRepo::new(working_dir).command(false);
    cmd.args(["cat-file", "-p", "--", &spec]).stdin(Stdio::null());
    let out = cmd
        .output()
        .map_err(|e| format!("Failed to run git cat-file: {e}"))?;
    if !out.status.success() {
        let stderr = decode_git_output(&out.stderr);
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("not a valid object name")
            || lower.contains("does not exist")
            || lower.contains("path")
        {
            return Ok(Vec::new());
        }
        return Err(crate::git::output::format_git_command_error(
            &out,
            "git cat-file",
        ));
    }
    Ok(out.stdout)
}

/// 1行の文字数が `MAX_LINE_CHARS` (10,000文字) を超える行が存在するかを判定します。
pub fn has_oversized_line(text: &str) -> bool {
    text.lines().any(|l| l.chars().count() > MAX_LINE_CHARS)
}


/// Diff 行テキストからタブ文字を半角スペース 4 つに展開し、制御文字を除去します。
///
/// Iced のテキスト描画では `\t` や制御文字が豆腐（□）として描画されるため、
/// `TextDiff::from_lines` による差分比較後に表示用テキストをサニタイズします。
fn sanitize_diff_line(line: &str) -> String {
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

/// `similar::TextDiff` を用いて Unified 1 ペイン用の `DiffRow` リストを構築します。
pub fn build_diff_rows(left_text: &str, right_text: &str) -> Vec<DiffRow> {
    let diff = TextDiff::from_lines(left_text, right_text);
    let left_lines: Vec<&str> = left_text.lines().collect();
    let right_lines: Vec<&str> = right_text.lines().collect();
    let mut rows = Vec::new();

    for op in diff.ops() {
        match *op {
            // 変更なし行: 左右両方の行番号を出力
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for i in 0..len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Equal,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
            // 削除行: 左側の行番号のみ出力
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                for i in 0..old_len {
                    let l_text = left_lines.get(old_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: None,
                        kind: DiffLineKind::Delete,
                        text: sanitize_diff_line(l_text),
                    });
                }
            }
            // 追加行: 右側の行番号のみ出力
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                for i in 0..new_len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: None,
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Insert,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
            // 置換ブロック: Unified 形式として削除行群を先に出力し、続けて追加行群を出力
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                for i in 0..old_len {
                    let l_text = left_lines.get(old_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: Some(old_index + i + 1),
                        right_line_no: None,
                        kind: DiffLineKind::Delete,
                        text: sanitize_diff_line(l_text),
                    });
                }
                for i in 0..new_len {
                    let r_text = right_lines.get(new_index + i).copied().unwrap_or("");
                    rows.push(DiffRow {
                        left_line_no: None,
                        right_line_no: Some(new_index + i + 1),
                        kind: DiffLineKind::Insert,
                        text: sanitize_diff_line(r_text),
                    });
                }
            }
        }
    }

    rows
}

/// 50% : 50% 均等分割による `[リビジョンラベル | エンコード | 改行コード]` 形式のカラムヘッダーを描画します。
fn render_pane_column_headers<'a>(
    left_label: &str,
    right_label: &str,
    badges: Option<&PaneFormatBadges>,
) -> Element<'a, Message> {
    let left = render_single_pane_header(
        &format!("Left: {left_label}"),
        badges.map(|b| {
            (
                b.left_enc.as_str(),
                b.left_enc_style,
                b.left_eol.as_str(),
                b.left_eol_style,
            )
        }),
    );
    let right = render_single_pane_header(
        &format!("Right: {right_label}"),
        badges.map(|b| {
            (
                b.right_enc.as_str(),
                b.right_enc_style,
                b.right_eol.as_str(),
                b.right_eol_style,
            )
        }),
    );

    row![left, right]
        .spacing(4)
        .width(Length::Fill)
        .into()
}

/// 片側ペインのカラムヘッダー（`| ラベル | エンコード | 改行コード |`）を描画します。
fn render_single_pane_header<'a>(
    label: &str,
    format_info: Option<(&str, HeaderCellStyle, &str, HeaderCellStyle)>,
) -> Element<'a, Message> {
    let (enc_text, enc_style, eol_text, eol_style) = format_info.unwrap_or((
        "-",
        HeaderCellStyle::Normal,
        "-",
        HeaderCellStyle::Normal,
    ));

    let label_el = container(text(label.to_string()).size(12.5))
        .width(Length::Fill)
        .padding([3, 6]);

    let enc_el = render_header_meta_cell(enc_text, enc_style, 88.0);
    let eol_el = render_header_meta_cell(eol_text, eol_style, 56.0);

    container(
        row![label_el, enc_el, eol_el]
            .spacing(2)
            .align_y(Alignment::Center),
    )
    .width(Length::FillPortion(1))
    .style(|theme| container::Style {
        background: Some(Background::Color(crate::theme::ColorKey::SurfaceTableHeaderBg.from_iced(theme))),
        border: Border {
            color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
            width: 1.0,
            radius: 3.0.into(),
        },
        ..Default::default()
    })
    .into()
}

/// カラムヘッダー内のメタデータセル（エンコード / 改行コード）を描画します。
fn render_header_meta_cell<'a>(
    label: &str,
    style: HeaderCellStyle,
    width: f32,
) -> Element<'a, Message> {
    let resolved_theme = crate::theme::current_resolved_theme();
    let (bg, fg) = match style {
        HeaderCellStyle::Normal => (None, crate::theme::color(resolved_theme, crate::theme::ColorKey::TextPrimary)),
        HeaderCellStyle::Diff => (
            Some(Background::Color(crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeWarningBg))),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge),
        ),
        HeaderCellStyle::Mixed => (
            Some(Background::Color(crate::theme::color(resolved_theme, crate::theme::ColorKey::BadgeErrorBg))),
            crate::theme::color(resolved_theme, crate::theme::ColorKey::TextOnBadge),
        ),
    };

    container(text(label.to_string()).font(crate::fonts::mono_font()).size(11.5).color(fg))
        .width(width)
        .center_x(width)
        .padding([3, 4])
        .style(move |theme| container::Style {
            background: bg,
            border: Border {
                color: crate::theme::ColorKey::SurfacePanelBorder.from_iced(theme),
                width: 1.0,
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// 左右の `FileFormat` と空側フラグからペイン別のエンコード・改行コードバッジ情報を計算します。
pub fn compute_pane_format_badges(
    left: &FileFormat,
    left_empty: bool,
    right: &FileFormat,
    right_empty: bool,
) -> PaneFormatBadges {
    let (left_enc, left_eol) = if left_empty {
        ("-".to_string(), "-".to_string())
    } else {
        (format_encoding_name(left), format_line_ending_name(left.line_ending))
    };
    let (right_enc, right_eol) = if right_empty {
        ("-".to_string(), "-".to_string())
    } else {
        (format_encoding_name(right), format_line_ending_name(right.line_ending))
    };

    let both_non_empty = !left_empty && !right_empty;
    // 両側とも空でない場合のみエンコード・BOM 差異を Diff として強調する
    let enc_style = if both_non_empty && (left.encoding != right.encoding || left.has_bom != right.has_bom) {
        HeaderCellStyle::Diff
    } else {
        HeaderCellStyle::Normal
    };

    let eol_diff = both_non_empty && left.line_ending != right.line_ending;
    // 対象側が空でなく Mixed である場合は、左右に差分がなくても必ず Mixed（クリムゾン帯）を優先する
    let left_eol_style = if !left_empty && left.line_ending == LineEnding::Mixed {
        HeaderCellStyle::Mixed
    } else if eol_diff {
        HeaderCellStyle::Diff
    } else {
        HeaderCellStyle::Normal
    };
    let right_eol_style = if !right_empty && right.line_ending == LineEnding::Mixed {
        HeaderCellStyle::Mixed
    } else if eol_diff {
        HeaderCellStyle::Diff
    } else {
        HeaderCellStyle::Normal
    };

    PaneFormatBadges {
        left_enc,
        left_eol,
        right_enc,
        right_eol,
        left_enc_style: enc_style,
        right_enc_style: enc_style,
        left_eol_style,
        right_eol_style,
    }
}

/// `FileFormat` からヘッダーバッジ用のエンコード名文字列を生成します。
fn format_encoding_name(fmt: &FileFormat) -> String {
    if fmt.encoding == encoding_rs::UTF_8 {
        if fmt.has_bom {
            "UTF-8(BOM)".to_string()
        } else {
            "UTF-8".to_string()
        }
    } else if fmt.encoding == encoding_rs::SHIFT_JIS {
        "Shift_JIS".to_string()
    } else if fmt.encoding == encoding_rs::UTF_16LE {
        "UTF-16LE".to_string()
    } else if fmt.encoding == encoding_rs::UTF_16BE {
        "UTF-16BE".to_string()
    } else {
        fmt.encoding.name().to_string()
    }
}

/// `LineEnding` からヘッダーバッジ用の改行コード名文字列を生成します。
fn format_line_ending_name(eol: LineEnding) -> String {
    match eol {
        LineEnding::CrLf => "CRLF".to_string(),
        LineEnding::Lf => "LF".to_string(),
        LineEnding::Mixed => "Mixed".to_string(),
        LineEnding::None => "-".to_string(),
    }
}


/// 任意の `DiffRequest` を受け取り、外部 Diff ツール（VS Code / WinMerge）を直接起動します。
/// ツール未設定・未検出の場合は案内メッセージを `Some(String)` で返します。
pub fn launch_external_diff(req: &DiffRequest, lang: Lang) -> Option<String> {
    let settings = AppSettings::load();
    let detected = detect_external_tools();
    launch_external_diff_with(req, settings.tool_kind, &detected, lang)
}

/// 事前に取得済みの設定・検出済みツール情報を使用して外部 Diff ツールを起動します。
pub fn launch_external_diff_with(
    req: &DiffRequest,
    tool_kind: DiffMergeToolKind,
    detected: &DetectedTools,
    lang: Lang,
) -> Option<String> {
    // 1. 使用する外部ツールと実行ファイルパスを解決
    let (exe, tool_kind) = match tool_kind {
        DiffMergeToolKind::BuiltIn => {
            return Some(tr(lang, TextKey::ExternalToolNotConfigured).to_string());
        }
        DiffMergeToolKind::VsCode => {
            let Some(exe) = detected.vscode.clone() else {
                return Some(tr(lang, TextKey::VsCodeNotDetected).to_string());
            };
            (exe, DiffMergeToolKind::VsCode)
        }
        DiffMergeToolKind::WinMerge => {
            let Some(exe) = detected.winmerge.clone() else {
                return Some(tr(lang, TextKey::WinMergeNotDetected).to_string());
            };
            (exe, DiffMergeToolKind::WinMerge)
        }
    };

    // 2. UI スレッドをブロックしないよう別スレッドで一時ファイル生成とツール起動を行う
    let req = req.clone();
    thread::spawn(move || {
        let tmp_dir = crate::temp_files::diff_tmp_dir();
        if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
            crate::logger::log_line(
                "ERROR",
                &format!("Failed to create temp diff dir ({}): {e}", tmp_dir.display()),
            );
            return;
        }
        crate::temp_files::cleanup_old_files_in_dir(
            &tmp_dir,
            std::time::Duration::from_secs(24 * 60 * 60),
        );

        // 複数回の同時起動でも一時ファイル名が衝突しないよう PID + 連番を付与
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let pid = std::process::id();
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

        let left_rel = req.old_path.as_deref().unwrap_or(&req.path);
        let (left_path, left_is_readonly, right_path, right_is_readonly) =
            match resolve_external_diff_panes(&req, &tmp_dir, pid, seq) {
                Ok(panes) => panes,
                Err(e) => {
                    crate::logger::log_line("ERROR", &e);
                    return;
                }
            };

        let mut cmd = std::process::Command::new(&exe);
        match tool_kind {
            DiffMergeToolKind::VsCode => {
                cmd.arg("--wait")
                    .arg("--diff")
                    .arg(&left_path)
                    .arg(&right_path);
            }
            DiffMergeToolKind::WinMerge => {
                let dl = format_winmerge_pane_label(left_rel, &req.left_label);
                let dr = format_winmerge_pane_label(&req.path, &req.right_label);
                let args = build_winmerge_diff_args(left_is_readonly, right_is_readonly, &dl, &dr);
                cmd.args(args)
                    .arg(&left_path)
                    .arg(&right_path);
            }
            DiffMergeToolKind::BuiltIn => return,
        }
        if let Err(e) = cmd.spawn() {
            crate::logger::log_line(
                "ERROR",
                &format!("Failed to launch external diff tool ({}): {e}", exe.display()),
            );
        }
    });

    None
}

/// 外部 Diff の左右ペインのパスと読み取り専用フラグを解決します。
fn resolve_external_diff_panes(
    req: &DiffRequest,
    tmp_dir: &Path,
    pid: u32,
    seq: usize,
) -> Result<(PathBuf, bool, PathBuf, bool), String> {
    let left_rel = req.old_path.as_deref().unwrap_or(&req.path);

    let (right_bytes_opt, right_path, right_is_readonly) = if req.right_rev == WORKING_TREE_REV {
        let wt_opt = crate::temp_files::validate_safe_rel_path(&req.path)
            .ok()
            .map(|safe| req.working_dir.join(safe))
            .filter(|wt| wt.is_file());
        if let Some(wt) = wt_opt {
            (None, wt, false)
        } else {
            let p = write_temp_diff_file_with_fallback(
                tmp_dir, &req.path, "right", pid, seq, "right", b"",
            )?;
            (Some(Vec::new()), p, true)
        }
    } else {
        let bytes = fetch_revision_bytes(&req.working_dir, &req.right_rev, &req.path)
            .unwrap_or_default();
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, &req.path, "right", pid, seq, "right", &bytes,
        )?;
        (Some(bytes), p, true)
    };

    let (left_path, left_is_readonly) = if req.remerge_diff {
        let right_bytes = right_bytes_opt.unwrap_or_default();
        let bytes = fetch_remerge_left_bytes(
            &req.working_dir,
            &req.right_rev,
            &req.path,
            req.old_path.as_deref(),
            &right_bytes,
        )?;
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, left_rel, "left", pid, seq, "left", &bytes,
        )?;
        (p, true)
    } else if req.left_rev == WORKING_TREE_REV {
        let wt_opt = crate::temp_files::validate_safe_rel_path(left_rel)
            .ok()
            .map(|safe| req.working_dir.join(safe))
            .filter(|wt| wt.is_file());
        if let Some(wt) = wt_opt {
            (wt, false)
        } else {
            let p = write_temp_diff_file_with_fallback(
                tmp_dir, left_rel, "left", pid, seq, "left", b"",
            )?;
            (p, true)
        }
    } else {
        let bytes =
            fetch_revision_bytes(&req.working_dir, &req.left_rev, left_rel).unwrap_or_default();
        let p = write_temp_diff_file_with_fallback(
            tmp_dir, left_rel, "left", pid, seq, "left", &bytes,
        )?;
        (p, true)
    };

    Ok((left_path, left_is_readonly, right_path, right_is_readonly))
}

/// WinMerge の `/dl`・`/dr` 用に `ファイル名 (リビジョンラベル)` 形式の表示文字列を組み立てます。
fn format_winmerge_pane_label(raw_rel_path: &str, rev_label: &str) -> String {
    let file_name: String = raw_rel_path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let trimmed = file_name.trim();
    if trimmed.is_empty() {
        rev_label.to_string()
    } else {
        format!("{trimmed} ({rev_label})")
    }
}

/// WinMerge 起動時のフラグ引数（`/e` `/u`、および必要に応じた `/wl` `/wr`、`/dl` `/dr`）を組み立てます。
fn build_winmerge_diff_args(
    left_is_readonly: bool,
    right_is_readonly: bool,
    dl: &str,
    dr: &str,
) -> Vec<String> {
    let mut args = vec!["/e".to_string(), "/u".to_string()];
    if left_is_readonly {
        args.push("/wl".to_string());
    }
    if right_is_readonly {
        args.push("/wr".to_string());
    }
    args.push("/dl".to_string());
    args.push(dl.to_string());
    args.push("/dr".to_string());
    args.push(dr.to_string());
    args
}

/// 外部 Diff 用の一時ファイルを書き込み、読み取り専用属性を付与します。
///
/// Primary パス（ファイル名先頭 + `MAX_PATH` 制限内）で失敗した場合は最短フォールバック名で1回リトライします。
fn write_temp_diff_file_with_fallback(
    tmp_dir: &Path,
    raw_rel_path: &str,
    side: &str,
    pid: u32,
    seq: usize,
    fallback_stem: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let primary = crate::temp_files::build_bounded_diff_temp_path(
        tmp_dir,
        raw_rel_path,
        side,
        pid,
        seq,
        fallback_stem,
    );
    let written = match std::fs::write(&primary, bytes) {
        Ok(()) => primary,
        Err(primary_err) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Primary temp diff file write failed ({}): {primary_err}; retrying with fallback name",
                    primary.display()
                ),
            );
            let fallback = crate::temp_files::fallback_diff_temp_path(tmp_dir, side, pid, seq);
            std::fs::write(&fallback, bytes)
                .map(|()| fallback.clone())
                .map_err(|fallback_err| {
                    format!(
                        "Failed to write temp diff file ({}) and fallback ({}): {primary_err} / {fallback_err}",
                        primary.display(),
                        fallback.display()
                    )
                })?
        }
    };

    match std::fs::metadata(&written) {
        Ok(meta) => {
            let mut perms = meta.permissions();
            perms.set_readonly(true);
            if let Err(e) = std::fs::set_permissions(&written, perms) {
                crate::logger::log_line(
                    "WARN",
                    &format!(
                        "Failed to set readonly on temp diff file ({}): {e}",
                        written.display()
                    ),
                );
            }
        }
        Err(e) => {
            crate::logger::log_line(
                "WARN",
                &format!(
                    "Failed to read metadata for temp diff file ({}): {e}",
                    written.display()
                ),
            );
        }
    }

    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_reverse_unified_patch_restores_left_bytes() {
        let right = b"line1\nnew2\nline3\nadded4\n";
        let patch = b"--- a/file.txt\n+++ b/file.txt\n@@ -2 +2 @@\n-old2\n+new2\n@@ -3,0 +4 @@\n+added4\n";
        let left = apply_reverse_unified_patch(right, patch);
        assert_eq!(left, b"line1\nold2\nline3\n");
    }

    #[test]
    fn test_apply_reverse_unified_patch_for_path_skips_other_files() {
        let right = b"alpha\nbeta-new\ngamma\n";
        let patch = b"diff --git a/other.txt b/other.txt\n--- a/other.txt\n+++ b/other.txt\n@@ -1 +1 @@\n-foo\n+bar\ndiff --git a/target.txt b/target.txt\n--- a/target.txt\n+++ b/target.txt\n@@ -2 +2 @@\n-beta-old\n+beta-new\n";
        let left = apply_reverse_unified_patch_for_path(right, patch, Some("target.txt"));
        assert_eq!(left, b"alpha\nbeta-old\ngamma\n");
    }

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

    #[test]
    fn test_has_oversized_line_guard() {
        let ok_line = "a".repeat(MAX_LINE_CHARS);
        assert!(!has_oversized_line(&ok_line));

        let over_line = "a".repeat(MAX_LINE_CHARS + 1);
        assert!(has_oversized_line(&over_line));
    }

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

    #[test]
    fn test_sanitize_diff_line_and_build_diff_rows_tab_expansion() {
        assert_eq!(sanitize_diff_line("\tfoo\tbar\r\x07"), "    foo    bar");
        assert_eq!(sanitize_diff_line("\t日本語\tテスト"), "    日本語    テスト");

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

    #[test]
    fn test_load_and_compute_diff_remerge_with_rename() {
        let base = std::env::temp_dir().join(format!(
            "crustgit_test_diff_remerge_rename_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&base).unwrap();

        let git = |args: &[&str]| {
            let out = GitRepo::new(&base).command(false)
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
        std::fs::write(base.join("old.txt"), "line1\nline2-main\nline3\nline4\nline5\n").unwrap();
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
            working_dir: base.clone(),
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

        let _ = std::fs::remove_dir_all(&base);
    }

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

    #[test]
    fn test_build_winmerge_diff_args() {
        assert_eq!(
            build_winmerge_diff_args(true, true, "a (HEAD)", "a (Index (:0))"),
            vec!["/e", "/u", "/wl", "/wr", "/dl", "a (HEAD)", "/dr", "a (Index (:0))"]
        );
        assert_eq!(
            build_winmerge_diff_args(true, false, "a (Index (:0))", "a (Working Tree)"),
            vec!["/e", "/u", "/wl", "/dl", "a (Index (:0))", "/dr", "a (Working Tree)"]
        );
        assert_eq!(
            build_winmerge_diff_args(false, false, "a (L)", "a (R)"),
            vec!["/e", "/u", "/dl", "a (L)", "/dr", "a (R)"]
        );
    }

    #[test]
    fn test_write_temp_diff_file_with_fallback_writes_primary() {
        let base = std::env::temp_dir().join(format!(
            "crustgit_diff_write_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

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

        let mut perms = std::fs::metadata(&written).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(&written, perms);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_resolve_external_diff_panes_working_tree_preserves_writable_file() {
        let base = std::env::temp_dir().join(format!(
            "crustgit_diff_resolve_wt_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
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

        let _ = std::fs::remove_dir_all(&base);
    }
}
