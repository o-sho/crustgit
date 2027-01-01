//! CrustGit GUI ビューモジュール群。

pub mod about;
pub mod askpass;
pub mod blame;
pub mod branch_tag;
pub mod changes;
pub mod components;
pub mod console;
pub mod diff_view;
pub mod git_config;
pub mod logs;
pub mod merge_view;
pub mod rename;
pub mod settings;
pub mod sparse_checkout;
pub mod stash;
pub mod submodule_diff;
pub mod submodules;

pub use components::{
    ModalCopy, ModalSeverity, ahead_behind_badge, badge_container, busy_overlay,
    card_container_style, compute_fixed_virtual_window, compute_virtual_window_from_offsets,
    copy_icon_button, filter_ascii, filter_ascii_digits, filter_ascii_ref, icon_menu_button,
    info_tooltip, lazy_info_tooltip, menu_container_style, message_modal, modal_backdrop,
    modal_backdrop_on_press, panel_container_style, sanitize_code_line, table_row_button_style,
};

/// 作業ツリー上のファイルを直接読み込むための特別リビジョン識別子。
pub const WORKING_TREE_REV: &str = "WORKING_TREE";

/// コンパクトな単一行 `text_input` 用の共通パディング（上下 `3.0px` / 左右 `6.0px`）。
pub const TEXT_INPUT_PADDING: [f32; 2] = [3.0, 6.0];

use std::sync::atomic::{AtomicU64, Ordering};

use iced::Point;

/// 未設定を示すセンチネル値（`u64::MAX` は通常の `f32` ビット列と衝突しない）。
const CURSOR_UNSET: u64 = u64::MAX;
/// 通常時の `CursorMoved` による `view()` 再構築を抑止しつつ最新カーソル座標を保持するための共有スロット。
static LAST_CURSOR_PACKED: AtomicU64 = AtomicU64::new(CURSOR_UNSET);

#[inline]
fn pack_cursor_point(p: Point) -> u64 {
    let x = p.x.to_bits() as u64;
    let y = p.y.to_bits() as u64;
    let packed = x | (y << 32);
    if packed == CURSOR_UNSET {
        packed ^ 1
    } else {
        packed
    }
}

/// 最新のマウスカーソル座標を `AtomicU64` スロットへ記録します（再描画を抑止する用途）。
#[inline]
pub fn store_last_cursor(p: Point) {
    LAST_CURSOR_PACKED.store(pack_cursor_point(p), Ordering::Relaxed);
}

/// `store_last_cursor` で記録した最新のマウスカーソル座標を読み出します。
#[inline]
pub fn load_last_cursor() -> Option<Point> {
    let packed = LAST_CURSOR_PACKED.load(Ordering::Relaxed);
    if packed == CURSOR_UNSET {
        None
    } else {
        let x = f32::from_bits(packed as u32);
        let y = f32::from_bits((packed >> 32) as u32);
        Some(Point::new(x, y))
    }
}
