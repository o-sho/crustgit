//! Changes 画面の右クリックコンテキストメニュー描画。

use iced::widget::{Column, Space, column, container, mouse_area, row, rule};
use iced::{Background, Border, Element, Length};

use crate::fonts::icons;
use crate::git::status::SpecialStatus;
use crate::i18n::{TextKey, tr};
use crate::views::icon_menu_button;

use super::update::{is_dirty_only_submodule, is_unstaged_revertable};
use super::{ChangesApp, ContextMenuState, ContextSection, Message, ResolveMode};

impl ChangesApp {
    /// 右クリックコンテキストメニューのオーバーレイを描画します（セクション種別・選択数に応じて項目を出し分け）。
    pub(super) fn view_context_menu<'a>(
        &'a self,
        menu: &'a ContextMenuState,
    ) -> Element<'a, Message> {
        let lang = self.lang();
        let mut items = Column::new().spacing(2).width(250.0);
        let mut item_count = 0usize;
        let mut sep_count = 0usize;

        let is_single = menu.paths.len() == 1;
        let single_path = if is_single {
            Some(menu.paths[0].clone())
        } else {
            None
        };

        // 共通メニュー項目（Diff / Log / Open in Explorer / パスコピー）を追加するクロージャ
        let push_common_refs = |mut items: Column<'a, Message>, count: &mut usize| {
            if let Some(p) = single_path.clone() {
                if menu.can_diff {
                    items = items.push(icon_menu_button(
                        icons::DIFF,
                        tr(lang, TextKey::MenuDiff),
                        Message::MenuDiff {
                            section: menu.section,
                            path: p.clone(),
                        },
                    ));
                    *count += 1;
                }
                if menu.section != ContextSection::Ignored
                    && !self
                        .find_file(menu.section, &p)
                        .is_some_and(|f| f.status_code.trim() == "??")
                {
                    items = items.push(icon_menu_button(
                        icons::LOG,
                        tr(lang, TextKey::MenuLog),
                        Message::MenuLog(p.clone()),
                    ));
                    *count += 1;
                }
                items = items.push(icon_menu_button(
                    icons::FILE_DIRECTORY,
                    tr(lang, TextKey::MenuOpenInExplorer),
                    Message::MenuOpenInExplorer(p),
                ));
                *count += 1;
            }
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                tr(lang, TextKey::MenuCopyFullPath),
                Message::MenuCopyFullPath(menu.paths.clone()),
            ));
            *count += 1;
            items = items.push(icon_menu_button(
                icons::CONTENT_COPY,
                tr(lang, TextKey::MenuCopyRelativePath),
                Message::MenuCopyRelativePath(menu.paths.clone()),
            ));
            *count += 1;
            items
        };

        // セクション種別ごとにコンテキストメニュー項目を組み立て
        match menu.section {
            ContextSection::Unmerged => {
                let mut has_top_items = false;
                if let Some(p) = single_path.clone()
                    && menu.can_merge
                {
                    items = items.push(icon_menu_button(
                        icons::MERGE,
                        tr(lang, TextKey::MenuMerge),
                        Message::MenuMerge(p),
                    ));
                    item_count += 1;
                    has_top_items = true;
                }
                if !self.busy {
                    let is_rebasing = self.snapshot.special_status == Some(SpecialStatus::Rebasing);
                    let ours_label = if is_rebasing {
                        tr(lang, TextKey::MenuResolveOursUpstream)
                    } else {
                        tr(lang, TextKey::MenuResolveOurs)
                    };
                    let theirs_label = if is_rebasing {
                        tr(lang, TextKey::MenuResolveTheirsCurrent)
                    } else {
                        tr(lang, TextKey::MenuResolveTheirs)
                    };
                    items = items.push(icon_menu_button(
                        icons::ARROW_LEFT,
                        ours_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Ours,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::ARROW_RIGHT,
                        theirs_label,
                        Message::MenuResolve {
                            mode: ResolveMode::Theirs,
                            paths: menu.paths.clone(),
                        },
                    ));
                    items = items.push(icon_menu_button(
                        icons::CHECK,
                        tr(lang, TextKey::MenuResolveCurrent),
                        Message::MenuResolve {
                            mode: ResolveMode::Current,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 3;
                    has_top_items = true;
                }
                if has_top_items {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
            }
            ContextSection::Staged => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::MINUS,
                        tr(lang, TextKey::MenuUnstage),
                        Message::MenuUnstage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            tr(lang, TextKey::DeleteButton),
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Unstaged => {
                if !self.busy {
                    let has_stageable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_none_or(|f| !is_dirty_only_submodule(f))
                    });
                    if has_stageable {
                        items = items.push(icon_menu_button(
                            icons::PLUS,
                            tr(lang, TextKey::MenuStage),
                            Message::MenuStage(menu.paths.clone()),
                        ));
                        item_count += 1;
                    }
                    let has_revertable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(is_unstaged_revertable)
                    });
                    if has_revertable {
                        items = items.push(icon_menu_button(
                            icons::REVERT,
                            tr(lang, TextKey::MenuRevertChanges),
                            Message::MenuRevert {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                    if has_stageable || has_revertable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                    }
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    let has_deletable = menu.paths.iter().any(|p| {
                        self.find_file(menu.section, p)
                            .is_some_and(|f| f.status_code.trim() != "D")
                    });
                    if has_deletable {
                        items = items.push(rule::horizontal(1));
                        sep_count += 1;
                        items = items.push(icon_menu_button(
                            icons::TRASH,
                            tr(lang, TextKey::DeleteButton),
                            Message::MenuDeleteConfirm {
                                section: menu.section,
                                paths: menu.paths.clone(),
                            },
                        ));
                        item_count += 1;
                    }
                }
            }
            ContextSection::Ignored => {
                if !self.busy {
                    items = items.push(icon_menu_button(
                        icons::PLUS,
                        tr(self.lang(), TextKey::StageForceAddLabel),
                        Message::MenuForceStage(menu.paths.clone()),
                    ));
                    item_count += 1;
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                }
                items = push_common_refs(items, &mut item_count);
                if !self.busy {
                    items = items.push(rule::horizontal(1));
                    sep_count += 1;
                    items = items.push(icon_menu_button(
                        icons::TRASH,
                        tr(lang, TextKey::DeleteButton),
                        Message::MenuDeleteConfirm {
                            section: menu.section,
                            paths: menu.paths.clone(),
                        },
                    ));
                    item_count += 1;
                }
            }
        }

        // クリック位置にメニューカードを配置（画面端で見切れないようクランプ）し、背景クリックでメニューを閉じる
        let card = container(items).padding(4).style(|theme| container::Style {
            background: Some(Background::Color(
                crate::theme::ColorKey::MenuBg.from_iced(theme),
            )),
            border: Border {
                color: crate::theme::ColorKey::MenuBorder.from_iced(theme),
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        });

        let menu_w = 258.0_f32;
        let menu_h = (item_count as f32) * 28.0 + (sep_count as f32) * 9.0 + 12.0;
        let max_x = (self.window_size.width - menu_w - 8.0).max(4.0);
        let max_y = (self.window_size.height - menu_h - 8.0).max(4.0);
        let x = menu.position.x.clamp(4.0, max_x);
        let y = menu.position.y.clamp(4.0, max_y);

        let positioned = column![Space::new().height(y), row![Space::new().width(x), card],];

        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::CloseContextMenu)
        .on_right_press(Message::CloseContextMenu)
        .into()
    }
}
