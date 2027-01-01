//! 超軽量テーマカラーユーティリティモジュール。
//!
//! 外部クレートを使用せず、`ResolvedTheme` と `ColorKey` によるコンパイル時網羅チェック付きの
//! 色解決関数 `color` および OS テーマ（Dark / Light）の自動判定を提供します。
//! 将来的な `ThemePreference`（System / Dark / Light）の 3 種設定にも対応します。
//!
//! # パフォーマンスとキャッシュ方針
//! [`detect_os_theme`]（および [`ThemePreference::System`] の [`ThemePreference::resolve`]）は
//! Windows 環境で `reg.exe` プロセスを起動します。毎フレームの `view()` や `.style()` クロージャ内から
//! 直接呼び出すと描画パフォーマンスが劣化するため、**アプリケーション起動時またはテーマ設定変更時に
//! 1 回だけ `resolve()` を呼び出してアプリ状態（`ResolvedTheme`）へキャッシュし、描画時はキャッシュ値または
//! [`ResolvedTheme::from_iced`] を使用してください。**

use std::sync::OnceLock;

use iced::Color;
use serde::{Deserialize, Serialize};

/// ユーザーが選択するテーマ設定（将来的に `AppSettings` へ永続化する想定）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreference {
    Dark,
    Light,
    #[default]
    #[serde(other)]
    System,
}

impl ThemePreference {
    /// 設定値を実際の描画テーマへ解決します。
    pub fn resolve(self) -> ResolvedTheme {
        match self {
            Self::System => detect_os_theme(),
            Self::Dark => ResolvedTheme::Dark,
            Self::Light => ResolvedTheme::Light,
        }
    }
}

/// 実際に描画へ使用する解決済みテーマ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTheme {
    Dark,
    Light,
}

impl ResolvedTheme {
    /// `iced::Theme` へ変換します。
    pub fn iced_theme(self) -> iced::Theme {
        let (name, primary) = match self {
            Self::Dark => ("CrustGit Dark", DARK_PALETTE.primary_button_bg),
            Self::Light => ("CrustGit Light", LIGHT_PALETTE.primary_button_bg),
        };

        iced::Theme::custom(
            name.to_string(),
            iced::theme::Palette {
                background: color(self, ColorKey::SurfacePanelBg),
                text: color(self, ColorKey::TextPrimary),
                primary,
                success: color(self, ColorKey::TextSuccess),
                warning: color(self, ColorKey::TextWarning),
                danger: color(self, ColorKey::TextError),
            },
        )
    }

    /// `iced::Theme` から解決済みテーマを取得します（`.style(|theme, _| ...)` 内での利用向け）。
    pub fn from_iced(theme: &iced::Theme) -> Self {
        if theme.extended_palette().is_dark {
            Self::Dark
        } else {
            Self::Light
        }
    }
}

/// OS のアプリテーマ設定（Dark / Light）を自動判定します。
///
/// Windows では `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` の
/// `AppsUseLightTheme`（`0` = Dark, `1` = Light）を参照し、取得失敗時は `Dark` を返します。
/// 初回の判定結果をプロセス内でキャッシュするため、2 回目以降は `reg.exe` を起動しません。
pub fn detect_os_theme() -> ResolvedTheme {
    static OS_THEME: OnceLock<ResolvedTheme> = OnceLock::new();
    *OS_THEME.get_or_init(|| {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            use std::path::Path;
            use std::process::{Command, Stdio};

            let Some(root) = std::env::var_os("SystemRoot")
                .filter(|r| !r.is_empty() && Path::new(r).is_absolute())
            else {
                return ResolvedTheme::Dark;
            };
            let reg_path = Path::new(&root).join("System32").join("reg.exe");
            let mut cmd = Command::new(reg_path);
            cmd.args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                "AppsUseLightTheme",
            ])
            .stdin(Stdio::null())
            .creation_flags(0x08000000);

            if let Ok(out) = cmd.output()
                && out.status.success()
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    if line.contains("AppsUseLightTheme")
                        && let Some(val) = line.split_whitespace().last()
                    {
                        if val == "0x1" || val == "1" {
                            return ResolvedTheme::Light;
                        }
                        if val == "0x0" || val == "0" {
                            return ResolvedTheme::Dark;
                        }
                    }
                }
            }
            ResolvedTheme::Dark
        }
        #[cfg(not(target_os = "windows"))]
        {
            ResolvedTheme::Dark
        }
    })
}

/// 現在のプロセスで解決済みのテーマをキャッシュ付きで返します。
///
/// 初回呼び出し時のみ `AppSettings::load().theme.resolve()` を実行し、以降はキャッシュ値を返します。
/// 毎フレームの `view()` やスタイルクロージャ内から安全に呼び出せます。
pub fn current_resolved_theme() -> ResolvedTheme {
    static CURRENT_THEME: OnceLock<ResolvedTheme> = OnceLock::new();
    *CURRENT_THEME.get_or_init(|| crate::settings::AppSettings::load().theme.resolve())
}

/// アプリケーション全体で使用するセマンティックカラートークン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorKey {
    // --- テキスト階層 ---
    TextPrimary,
    TextSecondary,
    TextMuted,
    TextDisabled,
    TextOnBadge,

    // --- サーフェス・枠線・オーバーレイ ---
    SurfacePanelBg,
    SurfacePanelBorder,
    SurfaceCardBg,
    SurfaceCardBorder,
    SurfaceTableHeaderBg,
    OverlayBackdrop,
    MenuBg,
    MenuBorder,
    MenuHoverBg,
    TooltipBg,
    TooltipBorder,
    SplitterHandle,

    // --- 選択・タブ・フラットボタン ---
    RowSelectedBg,
    TableRowAltBg,
    TableRowHoverBg,
    TabActiveBg,
    TabActiveBorder,
    TabInactiveBg,
    TabHoverBg,
    TabInactiveBorder,
    FlatButtonBg,
    FlatButtonHoverBg,
    FlatButtonPressedBg,
    FlatButtonDisabledBg,

    // --- ヘッダー・ブランチ強調 ---
    HeaderIcon,
    HeaderSeparator,
    HeaderPath,
    BranchCurrent,

    // --- ステータスバッジ背景（白文字前提） ---
    BadgeWarningBg,
    BadgeErrorBg,
    BadgeSuccessBg,
    BadgeInfoBg,
    BadgeNeutralBg,

    // --- Git ファイルステータス文字 ---
    GitModified,
    GitAdded,
    GitDeleted,
    GitRenamed,
    GitConflict,
    #[allow(dead_code)]
    GitUntracked,

    // --- インライン状態文字 ---
    TextError,
    TextWarning,
    TextSuccess,
    TextInfo,

    // --- Diff / Submodule Diff ---
    DiffAddBg,
    DiffAddText,
    DiffDelBg,
    DiffDelText,
    DiffEqualText,
    DiffLineNumber,

    // --- Merge ビュー ---
    MergeOursBg,
    MergeOursText,
    MergeBaseBg,
    MergeBaseText,
    MergeTheirsBg,
    MergeTheirsText,
    MergeResolvedBorder,
    MergeUnresolvedBorder,

    // --- Logs 専用 ---
    LogUnpushedBg,
    LogUnpulledBg,
    LogTagIcon,
    LogRemoteIcon,
    LogPinIcon,

    // --- Console ログ領域 ---
    ConsoleBg,
    ConsoleBorder,
    ConsoleDefaultText,

    // --- 内蔵 Blame 画面 ---
    /// 年代ヒートマップ帯（最新・高彩度）
    BlameAge0,
    BlameAge1,
    BlameAge2,
    BlameAge3,
    /// 年代ヒートマップ帯（最古・低彩度）
    BlameAge4,
    /// 同一コミット行の淡いアクセント背景
    BlameSameCommitBg,
    /// 検索一致行の淡いハイライト背景
    BlameSearchMatchBg,
    /// 検索フォーカス中（現在行）の濃いハイライト背景
    BlameSearchCurrentBg,
}

impl ColorKey {
    /// すべての `ColorKey` バリアントを列挙したスライス（テストや網羅検証用）。
    #[cfg(test)]
    pub const ALL: &'static [Self] = &[
        Self::TextPrimary,
        Self::TextSecondary,
        Self::TextMuted,
        Self::TextDisabled,
        Self::TextOnBadge,
        Self::SurfacePanelBg,
        Self::SurfacePanelBorder,
        Self::SurfaceCardBg,
        Self::SurfaceCardBorder,
        Self::SurfaceTableHeaderBg,
        Self::OverlayBackdrop,
        Self::MenuBg,
        Self::MenuBorder,
        Self::MenuHoverBg,
        Self::TooltipBg,
        Self::TooltipBorder,
        Self::SplitterHandle,
        Self::RowSelectedBg,
        Self::TableRowAltBg,
        Self::TableRowHoverBg,
        Self::TabActiveBg,
        Self::TabActiveBorder,
        Self::TabInactiveBg,
        Self::TabHoverBg,
        Self::TabInactiveBorder,
        Self::FlatButtonBg,
        Self::FlatButtonHoverBg,
        Self::FlatButtonPressedBg,
        Self::FlatButtonDisabledBg,
        Self::HeaderIcon,
        Self::HeaderSeparator,
        Self::HeaderPath,
        Self::BranchCurrent,
        Self::BadgeWarningBg,
        Self::BadgeErrorBg,
        Self::BadgeSuccessBg,
        Self::BadgeInfoBg,
        Self::BadgeNeutralBg,
        Self::GitModified,
        Self::GitAdded,
        Self::GitDeleted,
        Self::GitRenamed,
        Self::GitConflict,
        Self::GitUntracked,
        Self::TextError,
        Self::TextWarning,
        Self::TextSuccess,
        Self::TextInfo,
        Self::DiffAddBg,
        Self::DiffAddText,
        Self::DiffDelBg,
        Self::DiffDelText,
        Self::DiffEqualText,
        Self::DiffLineNumber,
        Self::MergeOursBg,
        Self::MergeOursText,
        Self::MergeBaseBg,
        Self::MergeBaseText,
        Self::MergeTheirsBg,
        Self::MergeTheirsText,
        Self::MergeResolvedBorder,
        Self::MergeUnresolvedBorder,
        Self::LogUnpushedBg,
        Self::LogUnpulledBg,
        Self::LogTagIcon,
        Self::LogRemoteIcon,
        Self::LogPinIcon,
        Self::ConsoleBg,
        Self::ConsoleBorder,
        Self::ConsoleDefaultText,
        Self::BlameAge0,
        Self::BlameAge1,
        Self::BlameAge2,
        Self::BlameAge3,
        Self::BlameAge4,
        Self::BlameSameCommitBg,
        Self::BlameSearchMatchBg,
        Self::BlameSearchCurrentBg,
    ];

    /// 指定された `ResolvedTheme` に対応する `iced::Color` を返します。
    #[cfg(test)]
    pub fn color(self, theme: ResolvedTheme) -> Color {
        color(theme, self)
    }

    /// `iced::Theme` から直接 `iced::Color` を解決します。
    #[allow(clippy::wrong_self_convention)]
    pub fn from_iced(self, theme: &iced::Theme) -> Color {
        color(ResolvedTheme::from_iced(theme), self)
    }
}

/// テーマごとの共通ベースカラー定義（重複トークンの一元管理用）。
struct ThemePalette {
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    text_disabled: Color,
    surface_panel_bg: Color,
    surface_panel_border: Color,
    surface_card_bg: Color,
    surface_card_border: Color,
    surface_table_header_bg: Color,
    overlay_backdrop: Color,
    menu_hover_bg: Color,
    tooltip_border: Color,
    splitter_handle: Color,
    row_selected_bg: Color,
    table_row_alt_bg: Color,
    table_row_hover_bg: Color,
    tab_active_border: Color,
    tab_inactive_bg: Color,
    tab_hover_bg: Color,
    tab_inactive_border: Color,
    primary_button_bg: Color,
    flat_button_bg: Color,
    flat_button_hover_bg: Color,
    flat_button_pressed_bg: Color,
    flat_button_disabled_bg: Color,
    accent_blue: Color,
    header_separator: Color,
    branch_current: Color,
    badge_warning_bg: Color,
    badge_error_bg: Color,
    badge_success_bg: Color,
    badge_info_bg: Color,
    badge_neutral_bg: Color,
    git_modified: Color,
    git_added: Color,
    git_deleted: Color,
    git_renamed: Color,
    git_conflict: Color,
    git_untracked: Color,
    text_error: Color,
    text_warning: Color,
    text_info: Color,
    diff_add_bg: Color,
    diff_add_text: Color,
    diff_del_bg: Color,
    diff_del_text: Color,
    diff_equal_text: Color,
    merge_ours_bg: Color,
    merge_ours_text: Color,
    merge_base_bg: Color,
    merge_base_text: Color,
    merge_theirs_bg: Color,
    merge_theirs_text: Color,
    merge_resolved_border: Color,
    merge_unresolved_border: Color,
    log_tag_icon: Color,
    log_remote_icon: Color,
    log_pin_icon: Color,
    console_border: Color,
    blame_age_0: Color,
    blame_age_1: Color,
    blame_age_2: Color,
    blame_age_3: Color,
    blame_age_4: Color,
    blame_same_commit_bg: Color,
    blame_search_match_bg: Color,
    blame_search_current_bg: Color,
}
const DARK_PALETTE: ThemePalette = ThemePalette {
    text_primary: Color::from_rgb(234.0 / 255.0, 237.0 / 255.0, 242.0 / 255.0),
    text_secondary: Color::from_rgb(188.0 / 255.0, 193.0 / 255.0, 204.0 / 255.0),
    text_muted: Color::from_rgb(158.0 / 255.0, 164.0 / 255.0, 176.0 / 255.0),
    text_disabled: Color::from_rgba(180.0 / 255.0, 185.0 / 255.0, 195.0 / 255.0, 0.38),
    surface_panel_bg: Color::from_rgb(28.0 / 255.0, 31.0 / 255.0, 37.0 / 255.0),
    surface_panel_border: Color::from_rgb(65.0 / 255.0, 68.0 / 255.0, 76.0 / 255.0),
    surface_card_bg: Color::from_rgb(36.0 / 255.0, 40.0 / 255.0, 48.0 / 255.0),
    surface_card_border: Color::from_rgb(75.0 / 255.0, 82.0 / 255.0, 98.0 / 255.0),
    surface_table_header_bg: Color::from_rgb(38.0 / 255.0, 41.0 / 255.0, 48.0 / 255.0),
    overlay_backdrop: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
    menu_hover_bg: Color::from_rgb(48.0 / 255.0, 78.0 / 255.0, 120.0 / 255.0),
    tooltip_border: Color::from_rgb(72.0 / 255.0, 78.0 / 255.0, 92.0 / 255.0),
    splitter_handle: Color::from_rgb(95.0 / 255.0, 102.0 / 255.0, 116.0 / 255.0),
    row_selected_bg: Color::from_rgb(34.0 / 255.0, 58.0 / 255.0, 92.0 / 255.0),
    table_row_alt_bg: Color::from_rgba8(255, 255, 255, 0.022),
    table_row_hover_bg: Color::from_rgba8(255, 255, 255, 0.055),
    tab_active_border: Color::from_rgb(88.0 / 255.0, 148.0 / 255.0, 220.0 / 255.0),
    tab_inactive_bg: Color::from_rgb(33.0 / 255.0, 36.0 / 255.0, 44.0 / 255.0),
    tab_hover_bg: Color::from_rgb(44.0 / 255.0, 48.0 / 255.0, 58.0 / 255.0),
    tab_inactive_border: Color::from_rgb(58.0 / 255.0, 63.0 / 255.0, 75.0 / 255.0),
    primary_button_bg: Color::from_rgb(38.0 / 255.0, 98.0 / 255.0, 172.0 / 255.0),
    flat_button_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.10),
    flat_button_hover_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.20),
    flat_button_pressed_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.06),
    flat_button_disabled_bg: Color::from_rgba(1.0, 1.0, 1.0, 0.03),
    accent_blue: Color::from_rgb(120.0 / 255.0, 188.0 / 255.0, 1.0),
    header_separator: Color::from_rgb(105.0 / 255.0, 112.0 / 255.0, 126.0 / 255.0),
    branch_current: Color::from_rgb(130.0 / 255.0, 195.0 / 255.0, 1.0),
    badge_warning_bg: Color::from_rgb(155.0 / 255.0, 78.0 / 255.0, 0.0),
    badge_error_bg: Color::from_rgb(160.0 / 255.0, 40.0 / 255.0, 40.0 / 255.0),
    badge_success_bg: Color::from_rgb(30.0 / 255.0, 115.0 / 255.0, 52.0 / 255.0),
    badge_info_bg: Color::from_rgb(32.0 / 255.0, 96.0 / 255.0, 165.0 / 255.0),
    badge_neutral_bg: Color::from_rgb(78.0 / 255.0, 85.0 / 255.0, 98.0 / 255.0),
    git_modified: Color::from_rgb(235.0 / 255.0, 195.0 / 255.0, 95.0 / 255.0),
    git_added: Color::from_rgb(115.0 / 255.0, 218.0 / 255.0, 138.0 / 255.0),
    git_deleted: Color::from_rgb(1.0, 134.0 / 255.0, 134.0 / 255.0),
    git_renamed: Color::from_rgb(145.0 / 255.0, 202.0 / 255.0, 1.0),
    git_conflict: Color::from_rgb(1.0, 130.0 / 255.0, 130.0 / 255.0),
    git_untracked: Color::from_rgb(182.0 / 255.0, 188.0 / 255.0, 198.0 / 255.0),
    text_error: Color::from_rgb(250.0 / 255.0, 120.0 / 255.0, 120.0 / 255.0),
    text_warning: Color::from_rgb(245.0 / 255.0, 192.0 / 255.0, 85.0 / 255.0),
    text_info: Color::from_rgb(135.0 / 255.0, 190.0 / 255.0, 235.0 / 255.0),
    diff_add_bg: Color::from_rgba(42.0 / 255.0, 165.0 / 255.0, 72.0 / 255.0, 0.25),
    diff_add_text: Color::from_rgb(162.0 / 255.0, 244.0 / 255.0, 182.0 / 255.0),
    diff_del_bg: Color::from_rgba(210.0 / 255.0, 52.0 / 255.0, 52.0 / 255.0, 0.26),
    diff_del_text: Color::from_rgb(1.0, 172.0 / 255.0, 172.0 / 255.0),
    diff_equal_text: Color::from_rgb(230.0 / 255.0, 233.0 / 255.0, 238.0 / 255.0),
    merge_ours_bg: Color::from_rgba(58.0 / 255.0, 138.0 / 255.0, 228.0 / 255.0, 0.23),
    merge_ours_text: Color::from_rgb(170.0 / 255.0, 214.0 / 255.0, 1.0),
    merge_base_bg: Color::from_rgba(155.0 / 255.0, 164.0 / 255.0, 178.0 / 255.0, 0.16),
    merge_base_text: Color::from_rgb(210.0 / 255.0, 215.0 / 255.0, 224.0 / 255.0),
    merge_theirs_bg: Color::from_rgba(168.0 / 255.0, 94.0 / 255.0, 228.0 / 255.0, 0.23),
    merge_theirs_text: Color::from_rgb(224.0 / 255.0, 186.0 / 255.0, 1.0),
    merge_resolved_border: Color::from_rgb(45.0 / 255.0, 145.0 / 255.0, 75.0 / 255.0),
    merge_unresolved_border: Color::from_rgb(230.0 / 255.0, 145.0 / 255.0, 50.0 / 255.0),
    log_tag_icon: Color::from_rgb(240.0 / 255.0, 195.0 / 255.0, 95.0 / 255.0),
    log_remote_icon: Color::from_rgb(130.0 / 255.0, 195.0 / 255.0, 1.0),
    log_pin_icon: Color::from_rgb(185.0 / 255.0, 155.0 / 255.0, 1.0),
    console_border: Color::from_rgb(50.0 / 255.0, 56.0 / 255.0, 66.0 / 255.0),
    blame_age_0: Color::from_rgb(56.0 / 255.0, 165.0 / 255.0, 255.0 / 255.0),
    blame_age_1: Color::from_rgb(66.0 / 255.0, 134.0 / 255.0, 200.0 / 255.0),
    blame_age_2: Color::from_rgb(76.0 / 255.0, 110.0 / 255.0, 152.0 / 255.0),
    blame_age_3: Color::from_rgb(80.0 / 255.0, 92.0 / 255.0, 114.0 / 255.0),
    blame_age_4: Color::from_rgb(72.0 / 255.0, 76.0 / 255.0, 86.0 / 255.0),
    blame_same_commit_bg: Color::from_rgba(88.0 / 255.0, 148.0 / 255.0, 220.0 / 255.0, 0.14),
    blame_search_match_bg: Color::from_rgba(235.0 / 255.0, 195.0 / 255.0, 65.0 / 255.0, 0.20),
    blame_search_current_bg: Color::from_rgba(245.0 / 255.0, 175.0 / 255.0, 45.0 / 255.0, 0.42),
};

const LIGHT_PALETTE: ThemePalette = ThemePalette {
    text_primary: Color::from_rgb(26.0 / 255.0, 30.0 / 255.0, 38.0 / 255.0),
    text_secondary: Color::from_rgb(70.0 / 255.0, 77.0 / 255.0, 90.0 / 255.0),
    text_muted: Color::from_rgb(94.0 / 255.0, 102.0 / 255.0, 114.0 / 255.0),
    text_disabled: Color::from_rgba(80.0 / 255.0, 85.0 / 255.0, 95.0 / 255.0, 0.42),
    surface_panel_bg: Color::from_rgb(245.0 / 255.0, 247.0 / 255.0, 250.0 / 255.0),
    surface_panel_border: Color::from_rgb(208.0 / 255.0, 214.0 / 255.0, 224.0 / 255.0),
    surface_card_bg: Color::WHITE,
    surface_card_border: Color::from_rgb(194.0 / 255.0, 202.0 / 255.0, 214.0 / 255.0),
    surface_table_header_bg: Color::from_rgb(234.0 / 255.0, 238.0 / 255.0, 244.0 / 255.0),
    overlay_backdrop: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
    menu_hover_bg: Color::from_rgb(218.0 / 255.0, 233.0 / 255.0, 252.0 / 255.0),
    tooltip_border: Color::from_rgb(185.0 / 255.0, 192.0 / 255.0, 205.0 / 255.0),
    splitter_handle: Color::from_rgb(165.0 / 255.0, 173.0 / 255.0, 188.0 / 255.0),
    row_selected_bg: Color::from_rgb(216.0 / 255.0, 232.0 / 255.0, 252.0 / 255.0),
    table_row_alt_bg: Color::from_rgba8(0, 0, 0, 0.025),
    table_row_hover_bg: Color::from_rgba8(0, 0, 0, 0.05),
    tab_active_border: Color::from_rgb(38.0 / 255.0, 108.0 / 255.0, 198.0 / 255.0),
    tab_inactive_bg: Color::from_rgb(236.0 / 255.0, 240.0 / 255.0, 246.0 / 255.0),
    tab_hover_bg: Color::from_rgb(224.0 / 255.0, 230.0 / 255.0, 240.0 / 255.0),
    tab_inactive_border: Color::from_rgb(200.0 / 255.0, 208.0 / 255.0, 220.0 / 255.0),
    primary_button_bg: Color::from_rgb(32.0 / 255.0, 102.0 / 255.0, 188.0 / 255.0),
    flat_button_bg: Color::from_rgba(0.0, 0.0, 0.0, 0.08),
    flat_button_hover_bg: Color::from_rgba(0.0, 0.0, 0.0, 0.16),
    flat_button_pressed_bg: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
    flat_button_disabled_bg: Color::from_rgba(0.0, 0.0, 0.0, 0.03),
    accent_blue: Color::from_rgb(18.0 / 255.0, 95.0 / 255.0, 188.0 / 255.0),
    header_separator: Color::from_rgb(130.0 / 255.0, 138.0 / 255.0, 152.0 / 255.0),
    branch_current: Color::from_rgb(14.0 / 255.0, 88.0 / 255.0, 185.0 / 255.0),
    badge_warning_bg: Color::from_rgb(162.0 / 255.0, 80.0 / 255.0, 0.0),
    badge_error_bg: Color::from_rgb(175.0 / 255.0, 38.0 / 255.0, 38.0 / 255.0),
    badge_success_bg: Color::from_rgb(26.0 / 255.0, 118.0 / 255.0, 50.0 / 255.0),
    badge_info_bg: Color::from_rgb(24.0 / 255.0, 96.0 / 255.0, 172.0 / 255.0),
    badge_neutral_bg: Color::from_rgb(98.0 / 255.0, 105.0 / 255.0, 118.0 / 255.0),
    git_modified: Color::from_rgb(140.0 / 255.0, 88.0 / 255.0, 0.0),
    git_added: Color::from_rgb(16.0 / 255.0, 118.0 / 255.0, 38.0 / 255.0),
    git_deleted: Color::from_rgb(178.0 / 255.0, 28.0 / 255.0, 28.0 / 255.0),
    git_renamed: Color::from_rgb(16.0 / 255.0, 92.0 / 255.0, 182.0 / 255.0),
    git_conflict: Color::from_rgb(185.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0),
    git_untracked: Color::from_rgb(86.0 / 255.0, 94.0 / 255.0, 106.0 / 255.0),
    text_error: Color::from_rgb(178.0 / 255.0, 28.0 / 255.0, 28.0 / 255.0),
    text_warning: Color::from_rgb(142.0 / 255.0, 86.0 / 255.0, 0.0),
    text_info: Color::from_rgb(18.0 / 255.0, 95.0 / 255.0, 180.0 / 255.0),
    diff_add_bg: Color::from_rgb(220.0 / 255.0, 246.0 / 255.0, 226.0 / 255.0),
    diff_add_text: Color::from_rgb(10.0 / 255.0, 92.0 / 255.0, 28.0 / 255.0),
    diff_del_bg: Color::from_rgb(252.0 / 255.0, 226.0 / 255.0, 226.0 / 255.0),
    diff_del_text: Color::from_rgb(138.0 / 255.0, 18.0 / 255.0, 18.0 / 255.0),
    diff_equal_text: Color::from_rgb(30.0 / 255.0, 34.0 / 255.0, 42.0 / 255.0),
    merge_ours_bg: Color::from_rgb(222.0 / 255.0, 238.0 / 255.0, 252.0 / 255.0),
    merge_ours_text: Color::from_rgb(12.0 / 255.0, 55.0 / 255.0, 100.0 / 255.0),
    merge_base_bg: Color::from_rgb(238.0 / 255.0, 241.0 / 255.0, 245.0 / 255.0),
    merge_base_text: Color::from_rgb(50.0 / 255.0, 56.0 / 255.0, 66.0 / 255.0),
    merge_theirs_bg: Color::from_rgb(242.0 / 255.0, 228.0 / 255.0, 252.0 / 255.0),
    merge_theirs_text: Color::from_rgb(75.0 / 255.0, 25.0 / 255.0, 105.0 / 255.0),
    merge_resolved_border: Color::from_rgb(35.0 / 255.0, 130.0 / 255.0, 65.0 / 255.0),
    merge_unresolved_border: Color::from_rgb(190.0 / 255.0, 105.0 / 255.0, 15.0 / 255.0),
    log_tag_icon: Color::from_rgb(138.0 / 255.0, 85.0 / 255.0, 0.0),
    log_remote_icon: Color::from_rgb(16.0 / 255.0, 90.0 / 255.0, 178.0 / 255.0),
    log_pin_icon: Color::from_rgb(115.0 / 255.0, 45.0 / 255.0, 175.0 / 255.0),
    console_border: Color::from_rgb(180.0 / 255.0, 188.0 / 255.0, 200.0 / 255.0),
    blame_age_0: Color::from_rgb(24.0 / 255.0, 118.0 / 255.0, 218.0 / 255.0),
    blame_age_1: Color::from_rgb(64.0 / 255.0, 136.0 / 255.0, 206.0 / 255.0),
    blame_age_2: Color::from_rgb(108.0 / 255.0, 152.0 / 255.0, 192.0 / 255.0),
    blame_age_3: Color::from_rgb(148.0 / 255.0, 168.0 / 255.0, 186.0 / 255.0),
    blame_age_4: Color::from_rgb(186.0 / 255.0, 194.0 / 255.0, 204.0 / 255.0),
    blame_same_commit_bg: Color::from_rgba(32.0 / 255.0, 112.0 / 255.0, 208.0 / 255.0, 0.10),
    blame_search_match_bg: Color::from_rgba(245.0 / 255.0, 205.0 / 255.0, 65.0 / 255.0, 0.28),
    blame_search_current_bg: Color::from_rgba(245.0 / 255.0, 172.0 / 255.0, 35.0 / 255.0, 0.50),
};

/// 指定されたテーマとカラーキーに対応する `iced::Color` を返します。
pub fn color(theme: ResolvedTheme, key: ColorKey) -> Color {
    let p = match theme {
        ResolvedTheme::Dark => &DARK_PALETTE,
        ResolvedTheme::Light => &LIGHT_PALETTE,
    };

    match key {
        // --- テキスト階層 ---
        ColorKey::TextPrimary => p.text_primary,
        ColorKey::TextSecondary => p.text_secondary,
        ColorKey::TextMuted => p.text_muted,
        ColorKey::TextDisabled => p.text_disabled,
        ColorKey::TextOnBadge => Color::WHITE,

        // --- サーフェス・枠線・オーバーレイ ---
        ColorKey::SurfacePanelBg => p.surface_panel_bg,
        ColorKey::SurfacePanelBorder => p.surface_panel_border,
        ColorKey::SurfaceCardBg => p.surface_card_bg,
        ColorKey::SurfaceCardBorder => p.surface_card_border,
        ColorKey::SurfaceTableHeaderBg => p.surface_table_header_bg,
        ColorKey::OverlayBackdrop => p.overlay_backdrop,
        ColorKey::MenuBg => p.surface_card_bg,
        ColorKey::MenuBorder => p.surface_card_border,
        ColorKey::MenuHoverBg => p.menu_hover_bg,
        ColorKey::TooltipBg => p.surface_card_bg,
        ColorKey::TooltipBorder => p.tooltip_border,
        ColorKey::SplitterHandle => p.splitter_handle,

        // --- 選択・タブ・フラットボタン ---
        ColorKey::RowSelectedBg => p.row_selected_bg,
        ColorKey::TableRowAltBg => p.table_row_alt_bg,
        ColorKey::TableRowHoverBg => p.table_row_hover_bg,
        ColorKey::TabActiveBg => p.row_selected_bg,
        ColorKey::TabActiveBorder => p.tab_active_border,
        ColorKey::TabInactiveBg => p.tab_inactive_bg,
        ColorKey::TabHoverBg => p.tab_hover_bg,
        ColorKey::TabInactiveBorder => p.tab_inactive_border,
        ColorKey::FlatButtonBg => p.flat_button_bg,
        ColorKey::FlatButtonHoverBg => p.flat_button_hover_bg,
        ColorKey::FlatButtonPressedBg => p.flat_button_pressed_bg,
        ColorKey::FlatButtonDisabledBg => p.flat_button_disabled_bg,

        // --- ヘッダー・ブランチ強調 ---
        ColorKey::HeaderIcon => p.accent_blue,
        ColorKey::HeaderSeparator => p.header_separator,
        ColorKey::HeaderPath => p.text_secondary,
        ColorKey::BranchCurrent => p.branch_current,

        // --- ステータスバッジ背景（白文字前提） ---
        ColorKey::BadgeWarningBg => p.badge_warning_bg,
        ColorKey::BadgeErrorBg => p.badge_error_bg,
        ColorKey::BadgeSuccessBg => p.badge_success_bg,
        ColorKey::BadgeInfoBg => p.badge_info_bg,
        ColorKey::BadgeNeutralBg => p.badge_neutral_bg,

        // --- Git ファイルステータス文字 ---
        ColorKey::GitModified => p.git_modified,
        ColorKey::GitAdded => p.git_added,
        ColorKey::GitDeleted => p.git_deleted,
        ColorKey::GitRenamed => p.git_renamed,
        ColorKey::GitConflict => p.git_conflict,
        ColorKey::GitUntracked => p.git_untracked,

        // --- インライン状態文字 ---
        ColorKey::TextError => p.text_error,
        ColorKey::TextWarning => p.text_warning,
        ColorKey::TextSuccess => p.git_added,
        ColorKey::TextInfo => p.text_info,

        // --- Diff / Submodule Diff ---
        ColorKey::DiffAddBg => p.diff_add_bg,
        ColorKey::DiffAddText => p.diff_add_text,
        ColorKey::DiffDelBg => p.diff_del_bg,
        ColorKey::DiffDelText => p.diff_del_text,
        ColorKey::DiffEqualText => p.diff_equal_text,
        ColorKey::DiffLineNumber => p.text_muted,

        // --- Merge ビュー ---
        ColorKey::MergeOursBg => p.merge_ours_bg,
        ColorKey::MergeOursText => p.merge_ours_text,
        ColorKey::MergeBaseBg => p.merge_base_bg,
        ColorKey::MergeBaseText => p.merge_base_text,
        ColorKey::MergeTheirsBg => p.merge_theirs_bg,
        ColorKey::MergeTheirsText => p.merge_theirs_text,
        ColorKey::MergeResolvedBorder => p.merge_resolved_border,
        ColorKey::MergeUnresolvedBorder => p.merge_unresolved_border,

        // --- Logs 専用 ---
        ColorKey::LogUnpushedBg => p.diff_add_bg,
        ColorKey::LogUnpulledBg => p.diff_del_bg,
        ColorKey::LogTagIcon => p.log_tag_icon,
        ColorKey::LogRemoteIcon => p.log_remote_icon,
        ColorKey::LogPinIcon => p.log_pin_icon,

        // --- Console ログ領域（ターミナル視認性のため黒基調を維持） ---
        ColorKey::ConsoleBg => Color::from_rgb(16.0 / 255.0, 18.0 / 255.0, 22.0 / 255.0),
        ColorKey::ConsoleBorder => p.console_border,
        ColorKey::ConsoleDefaultText => {
            Color::from_rgb(218.0 / 255.0, 222.0 / 255.0, 228.0 / 255.0)
        }

        // --- 内蔵 Blame 画面 ---
        ColorKey::BlameAge0 => p.blame_age_0,
        ColorKey::BlameAge1 => p.blame_age_1,
        ColorKey::BlameAge2 => p.blame_age_2,
        ColorKey::BlameAge3 => p.blame_age_3,
        ColorKey::BlameAge4 => p.blame_age_4,
        ColorKey::BlameSameCommitBg => p.blame_same_commit_bg,
        ColorKey::BlameSearchMatchBg => p.blame_search_match_bg,
        ColorKey::BlameSearchCurrentBg => p.blame_search_current_bg,
    }
}

/// Console（黒基調背景 `ColorKey::ConsoleBg`）向けの ANSI SGR カラーコード（30–37, 90–97）を解決します。
pub fn ansi_sgr_color(code: &str) -> Option<Color> {
    match code {
        "30" => Some(Color::from_rgb8(120, 120, 120)),
        "31" => Some(Color::from_rgb8(235, 87, 87)),
        "32" => Some(Color::from_rgb8(111, 207, 151)),
        "33" => Some(Color::from_rgb8(242, 201, 76)),
        "34" => Some(Color::from_rgb8(86, 156, 214)),
        "35" => Some(Color::from_rgb8(197, 134, 192)),
        "36" => Some(Color::from_rgb8(78, 201, 176)),
        "37" => Some(Color::from_rgb8(220, 220, 220)),
        "90" => Some(Color::from_rgb8(150, 150, 150)),
        "91" => Some(Color::from_rgb8(255, 110, 110)),
        "92" => Some(Color::from_rgb8(130, 230, 170)),
        "93" => Some(Color::from_rgb8(255, 220, 100)),
        "94" => Some(Color::from_rgb8(110, 180, 255)),
        "95" => Some(Color::from_rgb8(220, 160, 220)),
        "96" => Some(Color::from_rgb8(100, 230, 210)),
        "97" => Some(Color::WHITE),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_theme_preference_roundtrip() {
        for pref in [
            ThemePreference::System,
            ThemePreference::Dark,
            ThemePreference::Light,
        ] {
            let json = serde_json::to_string(&pref).unwrap();
            let parsed: ThemePreference = serde_json::from_str(&json).unwrap();
            assert_eq!(pref, parsed);
        }

        let fallback: ThemePreference = serde_json::from_str("\"UnknownTheme\"").unwrap();
        assert_eq!(fallback, ThemePreference::System);
    }

    #[test]
    fn test_theme_preference_resolve() {
        assert_eq!(ThemePreference::Dark.resolve(), ResolvedTheme::Dark);
        assert_eq!(ThemePreference::Light.resolve(), ResolvedTheme::Light);
        let sys = ThemePreference::System.resolve();
        assert!(matches!(sys, ResolvedTheme::Dark | ResolvedTheme::Light));
    }

    #[test]
    fn test_iced_theme_roundtrip() {
        assert_eq!(
            ResolvedTheme::from_iced(&ResolvedTheme::Dark.iced_theme()),
            ResolvedTheme::Dark
        );
        assert_eq!(
            ResolvedTheme::from_iced(&ResolvedTheme::Light.iced_theme()),
            ResolvedTheme::Light
        );
    }

    #[test]
    fn test_all_color_keys_resolve_for_both_themes() {
        for &key in ColorKey::ALL {
            let dark = key.color(ResolvedTheme::Dark);
            let light = key.color(ResolvedTheme::Light);
            assert!(dark.a > 0.0);
            assert!(light.a > 0.0);
        }
    }

    fn srgb_to_linear(c: f32) -> f64 {
        let c = c as f64;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Color) -> f64 {
        0.2126 * srgb_to_linear(c.r) + 0.7152 * srgb_to_linear(c.g) + 0.0722 * srgb_to_linear(c.b)
    }

    fn blend_over(fg: Color, bg: Color) -> Color {
        let a = fg.a;
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    fn contrast_ratio(fg: Color, bg: Color) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (bright, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (bright + 0.05) / (dark + 0.05)
    }

    #[test]
    fn test_wcag_aa_contrast_for_key_pairs() {
        let pairs = [
            (ColorKey::TextPrimary, ColorKey::SurfacePanelBg),
            (ColorKey::TextSecondary, ColorKey::SurfacePanelBg),
            (ColorKey::TextMuted, ColorKey::SurfacePanelBg),
            (ColorKey::TextMuted, ColorKey::SurfaceCardBg),
            (ColorKey::TextMuted, ColorKey::RowSelectedBg),
            (ColorKey::TextSecondary, ColorKey::RowSelectedBg),
            (ColorKey::TextPrimary, ColorKey::RowSelectedBg),
            (ColorKey::TextPrimary, ColorKey::MenuHoverBg),
            (ColorKey::TextPrimary, ColorKey::TabActiveBg),
            (ColorKey::BranchCurrent, ColorKey::SurfacePanelBg),
            (ColorKey::BranchCurrent, ColorKey::RowSelectedBg),
            (ColorKey::TextOnBadge, ColorKey::BadgeWarningBg),
            (ColorKey::TextOnBadge, ColorKey::BadgeErrorBg),
            (ColorKey::TextOnBadge, ColorKey::BadgeSuccessBg),
            (ColorKey::TextOnBadge, ColorKey::BadgeInfoBg),
            (ColorKey::TextOnBadge, ColorKey::BadgeNeutralBg),
            (ColorKey::GitModified, ColorKey::SurfacePanelBg),
            (ColorKey::GitModified, ColorKey::RowSelectedBg),
            (ColorKey::GitAdded, ColorKey::SurfacePanelBg),
            (ColorKey::GitAdded, ColorKey::RowSelectedBg),
            (ColorKey::GitDeleted, ColorKey::SurfacePanelBg),
            (ColorKey::GitDeleted, ColorKey::RowSelectedBg),
            (ColorKey::GitRenamed, ColorKey::SurfacePanelBg),
            (ColorKey::GitRenamed, ColorKey::RowSelectedBg),
            (ColorKey::GitConflict, ColorKey::SurfacePanelBg),
            (ColorKey::GitConflict, ColorKey::RowSelectedBg),
            (ColorKey::GitUntracked, ColorKey::SurfacePanelBg),
            (ColorKey::GitUntracked, ColorKey::RowSelectedBg),
            (ColorKey::TextError, ColorKey::SurfacePanelBg),
            (ColorKey::TextWarning, ColorKey::SurfacePanelBg),
            (ColorKey::TextSuccess, ColorKey::SurfacePanelBg),
            (ColorKey::TextInfo, ColorKey::SurfacePanelBg),
            (ColorKey::DiffAddText, ColorKey::DiffAddBg),
            (ColorKey::DiffDelText, ColorKey::DiffDelBg),
            (ColorKey::DiffLineNumber, ColorKey::SurfacePanelBg),
            (ColorKey::DiffLineNumber, ColorKey::DiffAddBg),
            (ColorKey::DiffLineNumber, ColorKey::DiffDelBg),
            (ColorKey::MergeOursText, ColorKey::MergeOursBg),
            (ColorKey::MergeBaseText, ColorKey::MergeBaseBg),
            (ColorKey::MergeTheirsText, ColorKey::MergeTheirsBg),
            (ColorKey::TextPrimary, ColorKey::LogUnpushedBg),
            (ColorKey::TextPrimary, ColorKey::LogUnpulledBg),
            (ColorKey::DiffAddText, ColorKey::LogUnpushedBg),
            (ColorKey::DiffDelText, ColorKey::LogUnpulledBg),
            (ColorKey::LogTagIcon, ColorKey::LogUnpushedBg),
            (ColorKey::LogRemoteIcon, ColorKey::LogUnpushedBg),
            (ColorKey::LogPinIcon, ColorKey::LogUnpushedBg),
            (ColorKey::LogTagIcon, ColorKey::LogUnpulledBg),
            (ColorKey::LogRemoteIcon, ColorKey::LogUnpulledBg),
            (ColorKey::LogPinIcon, ColorKey::LogUnpulledBg),
            (ColorKey::ConsoleDefaultText, ColorKey::ConsoleBg),
        ];

        for theme in [ResolvedTheme::Dark, ResolvedTheme::Light] {
            let panel_bg = ColorKey::SurfacePanelBg.color(theme);
            for (fg_key, bg_key) in pairs {
                let raw_bg = bg_key.color(theme);
                let bg = if raw_bg.a < 1.0 {
                    blend_over(raw_bg, panel_bg)
                } else {
                    raw_bg
                };
                let fg = fg_key.color(theme);
                let ratio = contrast_ratio(fg, bg);
                assert!(
                    ratio >= 4.5,
                    "{theme:?}: contrast {fg_key:?} on {bg_key:?} was {ratio:.2}:1 (< 4.5:1)"
                );
            }

            // LogUnpushedBg は緑基調（G 成分が R/B より明確に高い）であることを確認
            let unpushed = ColorKey::LogUnpushedBg.color(theme);
            assert!(
                unpushed.g > unpushed.r && unpushed.g > unpushed.b,
                "{theme:?}: LogUnpushedBg should be green-tinted"
            );
        }
    }
}
