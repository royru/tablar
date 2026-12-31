//! The history section: curated groups. Its heading is the choice of what to show.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, IconName, IconNamed, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::timefmt::{date_label, short_date};
use tablar_core::{Group, Tablar};

use super::browser_button::Label;
use super::row::{DraggedPage, Place, Row, group_row_id};
use super::selection::Selected;
use super::style::{
    Tone, Toned, bar_button, button_bar, dated, group_label, heading, highlighted_in, plural,
};
use super::tile::TILE_SIZE;
use super::{Filter, HISTORY_PAGE, ROW_LIMIT, TablarView};
use crate::theme::{MEDIUM, palette};

/// The icon of groups that are not starred.
struct Puzzle;

impl IconNamed for Puzzle {
    fn path(self) -> SharedString {
        "icons/puzzle.svg".into()
    }
}

impl TablarView {
    pub(super) fn render_history(
        &mut self,
        tablar: &Tablar,
        history: &[&Group],
        searching: bool,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let choice = |id: &'static str, label: &'static str, filter: Filter| {
            let current = self.filter == filter;
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(current)
                .cursor_pointer()
                .when(!current, |d| {
                    d.text_color(theme.muted_foreground.opacity(0.65))
                        .hover(|s| s.text_color(theme.muted_foreground))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter, cx)))
                .child(label)
        };
        let header = heading()
            .flex()
            .flex_wrap()
            .gap_x(px(18.))
            .child(choice("filter-modified", "Recent", Filter::Modified))
            .child(choice("filter-used", "Last used", Filter::Used))
            .child(choice("filter-starred", "Starred", Filter::Starred));

        // Space instead of lines keeps the groups apart. With the hidden buttons of each group,
        // it is as high as two rows.
        let mut body = v_flex().gap_6();
        if history.is_empty() {
            let text = if searching {
                "No curated groups match."
            } else if tablar.groups().is_empty() {
                "No curated groups yet. Select pages and group them to start."
            } else {
                "No curated groups found."
            };
            body = body.child(div().text_color(theme.muted_foreground).child(text));
        }
        for group in history.iter().take(self.history_limit) {
            body = body.child(self.render_group(tablar, group, now, cx));
        }
        if history.len() > self.history_limit {
            let hidden = history.len() - self.history_limit;
            body = body.child(
                button_bar().child(
                    bar_button(
                        "history-more".into(),
                        format!("show more ({hidden} remaining)"),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_limit += HISTORY_PAGE;
                        cx.notify();
                    })),
                ),
            );
        }

        v_flex()
            .gap_3p5()
            .pt_8()
            .child(header)
            .child(body)
            .into_any_element()
    }

    pub(super) fn render_group(
        &mut self,
        tablar: &Tablar,
        group: &Group,
        now: i64,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let id = group.id.clone();
        let n = group.pages.len();

        let color = self.group_colors.get(&id);
        let title: AnyElement =
            if self.editing_group.as_deref() == Some(id.as_str()) {
                div()
                    .flex_1()
                    .child(Input::new(&self.title_input).small())
                    .into_any_element()
            } else {
                let gid = id.clone();
                let empty = group.label.is_empty();
                div()
                    .id(SharedString::from(format!("title-{id}")))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .cursor_text()
                    .child(
                        color
                            .map_or(div().min_w_0().truncate(), group_label)
                            .when(empty, |d| {
                                d.italic()
                                    .when(color.is_none(), |d| d.text_color(theme.muted_foreground))
                                    .child("describe this group")
                            })
                            .when(!empty, |d| {
                                d.text_base().font_weight(MEDIUM).child(highlighted_in(
                                    color.map_or(theme.foreground, |_| white()),
                                    group.label.clone(),
                                    &self.words,
                                ))
                            }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_title(gid.clone(), window, cx)
                    }))
                    .into_any_element()
            };

        let starred = group.is_starred;
        let gid = id.clone();
        let star = Button::new(SharedString::from(format!("star-{id}")))
            .ghost()
            .xsmall()
            .icon(if starred {
                Icon::new(IconName::Star).text_color(rgb(palette(cx).selected))
            } else {
                Icon::new(Puzzle).text_color(theme.muted_foreground)
            })
            .tooltip(if starred {
                "unstar group"
            } else {
                "star group"
            })
            .on_click(
                cx.listener(move |this, _, _, cx| this.set_starred(gid.clone(), !starred, cx)),
            );
        let header = h_flex()
            .gap_2()
            .items_center()
            .h(px(38.))
            .border_b_1()
            .border_color(theme.border)
            // above the tiles of the pages
            .child(h_flex().w(px(TILE_SIZE)).justify_center().child(star))
            .child(title);

        let expanded = self.expanded_groups.contains(&id);
        let mut has_cursor = false;
        let rows: Vec<AnyElement> = self
            .shown_pages(tablar, group)
            .iter()
            .map(|url| {
                let row = Row::new(
                    group_row_id(&id, url),
                    Place::Group,
                    Some(&id),
                    url,
                    tablar.title(url).to_owned(),
                );
                has_cursor |= self.is_cursor(&row.id);
                self.render_row(tablar, row, cx)
            })
            .collect();
        let toggle_rows = (n > ROW_LIMIT).then(|| {
            let gid = id.clone();
            div()
                .id(SharedString::from(format!("rows-{id}")))
                .text_color(theme.muted_foreground)
                .underline()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(if expanded {
                    "show less".to_owned()
                } else {
                    format!("+ {} more", n - ROW_LIMIT)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.expanded_groups.remove(&gid) {
                        this.expanded_groups.insert(gid.clone());
                    }
                    cx.notify();
                }))
        });

        let gid = id.clone();
        let add_selected = (!self.selection.is_empty()).then(|| {
            bar_button(format!("add-{id}"), "add selected", cx)
                .toned(Tone::Selected, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.add_selected_to(gid.clone(), cx)))
        });
        let urls = group.pages.clone();
        let open_id = format!("open-{id}");
        let menu_open = self.is_menu_open(&open_id);
        let open = self.browser_button(
            open_id,
            Label::Open("open group"),
            tablar.browsers(),
            bar_button,
            move |this, browser, cx| this.open_pages(urls.clone(), browser, cx),
            cx,
        );
        let pages: Vec<Selected> = group
            .pages
            .iter()
            .map(|u| Selected {
                group_id: Some(id.clone()),
                url: u.clone(),
            })
            .collect();
        let select = if n > 1 { "select all" } else { "select" };
        let select = bar_button(format!("select-{id}"), select, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.select(pages.clone(), cx)));
        let close = group.pages.iter().any(|u| tablar.is_open(u)).then(|| {
            let pages = group.pages.clone();
            bar_button(format!("close-{id}"), format!("close tab{}", plural(n)), cx)
                .on_click(cx.listener(move |this, _, _, cx| this.close_pages(&pages, cx)))
        });
        let gid = id.clone();
        let remove = bar_button(format!("remove-group-{id}"), "remove group", cx)
            .toned(Tone::Danger, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.remove_group(gid.clone(), cx)));

        let gid = id.clone();
        let label = if starred { "unstar" } else { "star" };
        let toggle_star = bar_button(format!("toggle-star-{id}"), label, cx).on_click(
            cx.listener(move |this, _, _, cx| this.set_starred(gid.clone(), !starred, cx)),
        );

        let hover_group = SharedString::from(format!("group-{id}"));
        let footer = h_flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_3()
            .gap_y_1()
            .py_1p5()
            .child(
                h_flex()
                    .gap_3()
                    .children(toggle_rows)
                    .children(add_selected),
            )
            .child(
                button_bar()
                    .when(!has_cursor && !menu_open, |b| {
                        b.opacity(0.)
                            .group_hover(hover_group.clone(), |s| s.opacity(1.))
                    })
                    .child(open)
                    .child(select)
                    .children(close)
                    .child(toggle_star)
                    .child(remove),
            );
        let exact = SharedString::from(date_label(group.ts_modified, now));
        let date = div()
            .id(SharedString::from(format!("date-{id}")))
            .pt(px(11.))
            .child(short_date(group.ts_modified, now))
            .tooltip(move |window, cx| Tooltip::new(exact.clone()).build(window, cx));

        let to = id.clone();
        let target = id.clone();
        let pages = v_flex().child(header).children(rows).child(footer);
        dated(date, pages, cx)
            .id(SharedString::from(format!("drop-{id}")))
            .group(hover_group)
            .drag_over::<DraggedPage>(move |style, dragged, _, cx| {
                if dragged.page.group_id.as_deref() == Some(target.as_str()) {
                    style
                } else {
                    style.bg(cx.theme().foreground.opacity(0.05))
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
                if dragged.page.group_id.as_deref() != Some(to.as_str()) {
                    this.drop_page(&dragged.page, &to, None, cx);
                }
            }))
            .into_any_element()
    }
}
