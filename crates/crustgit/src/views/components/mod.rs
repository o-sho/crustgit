//! 複数ビューで共有される再利用可能な UI コンポーネント・スタイル・ヘルパー群。

pub mod ansi;
pub mod create_stash;
pub mod input_filter;
pub mod modal;
pub mod multiline_editor;
pub mod styles;
pub mod table_utils;
pub mod tooltip;
pub mod virtual_scroll;

pub use input_filter::{filter_ascii, filter_ascii_digits, filter_ascii_ref};
pub use modal::{
    ModalCopy, ModalSeverity, busy_overlay, message_modal, modal_backdrop, modal_backdrop_on_press,
};
pub use styles::{
    ahead_behind_badge, badge_container, card_container_style, copy_icon_button, icon_menu_button,
    menu_container_style, panel_container_style, table_row_button_style,
};
pub use table_utils::sanitize_code_line;
pub use tooltip::{info_tooltip, lazy_info_tooltip};
pub use virtual_scroll::{compute_fixed_virtual_window, compute_virtual_window_from_offsets};
