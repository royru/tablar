//! The history section: curated groups.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Icon, IconName, IconNamed, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::timefmt::date_label;
use tablar_core::{Group, Tablar};

use super::browser::open_choices;
use super::row::{DraggedPage, Place, Row, group_row_id};
use super::selection::Selected;
use super::style::{SELECTED, Tone, Toned, highlighted, plural, section_title};
use super::{Filter, HISTORY_PAGE, ROW_LIMIT, TablarView};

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
        let filter_button =
            |id: &'static str, label: &'static str, filter: Filter, current: Filter| {
                let b = Button::new(id).xsmall().label(label).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.set_filter(filter, cx);
                    },
                ));
                if filter == current {
                    b.toned(Tone::Strong, cx)
                } else {
                    b.ghost()
                }
            };
        let header = h_flex()
            .justify_between()
            .items_center()
            .child(section_title("HISTORY", cx))
            .child(
                h_flex()
                    .gap_1()
                    .child(filter_button(
                        "filter-modified",
                        "↓ by modification",
                        Filter::Modified,
                        self.filter,
                    ))
                    .child(filter_button(
                        "filter-used",
                        "↓ by usage",
                        Filter::Used,
                        self.filter,
                    ))
                    .child(filter_button(
                        "filter-starred",
                        "★ starred",
                        Filter::Starred,
                        self.filter,
                    )),
            );

        // the hidden buttons of each group add to the gap
        let mut body = v_flex().gap_4();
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
                Button::new("history-more")
                    .small()
                    .toned(Tone::Quiet, cx)
                    .label(format!("show more ({hidden} remaining)"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.history_limit += HISTORY_PAGE;
                        cx.notify();
                    })),
            );
        }

        v_flex()
            .gap_5()
            .pt_10()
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
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_text()
                    .when(empty, |d| {
                        d.italic()
                            .text_color(theme.muted_foreground)
                            .child("describe this group")
                    })
                    .when(!empty, |d| {
                        d.text_lg().font_weight(FontWeight::BOLD).child(highlighted(
                            group.label.clone(),
                            &self.words,
                            cx,
                        ))
                    })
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
                Icon::new(IconName::Star).text_color(rgb(SELECTED))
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
        let header = group_header(cx).child(star).child(title).child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(date_label(group.ts_modified, now)),
        );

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
                .mt_1p5()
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
            Button::new(SharedString::from(format!("add-{id}")))
                .small()
                .toned(Tone::Selected, cx)
                .label("add selected")
                .on_click(cx.listener(move |this, _, _, cx| this.add_selected_to(gid.clone(), cx)))
        });
        let open = open_choices(tablar, n).into_iter().map(|(browser, label)| {
            let urls = group.pages.clone();
            Button::new(SharedString::from(format!("{label}-{id}")))
                .small()
                .toned(Tone::Quiet, cx)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_pages(urls.clone(), browser.as_ref(), cx)
                }))
        });
        let pages: Vec<Selected> = group
            .pages
            .iter()
            .map(|u| Selected {
                group_id: Some(id.clone()),
                url: u.clone(),
            })
            .collect();
        let select = Button::new(SharedString::from(format!("select-{id}")))
            .small()
            .toned(Tone::Quiet, cx)
            .label(if n > 1 { "select all" } else { "select" })
            .on_click(cx.listener(move |this, _, _, cx| this.select(pages.clone(), cx)));
        let close = group.pages.iter().any(|u| tablar.is_open(u)).then(|| {
            let pages = group.pages.clone();
            Button::new(SharedString::from(format!("close-{id}")))
                .small()
                .toned(Tone::Quiet, cx)
                .label(format!("close open tab{}", plural(n)))
                .on_click(cx.listener(move |this, _, _, cx| this.close_pages(&pages, cx)))
        });
        let gid = id.clone();
        let remove = Button::new(SharedString::from(format!("remove-group-{id}")))
            .small()
            .toned(Tone::Danger, cx)
            .label("remove group")
            .on_click(cx.listener(move |this, _, _, cx| this.remove_group(gid.clone(), cx)));

        let hover_group = SharedString::from(format!("group-{id}"));
        let buttons = h_flex().gap_2p5().pt_2p5().children(add_selected).child(
            h_flex()
                .flex_1()
                .gap_2p5()
                .when(!has_cursor, |b| {
                    b.opacity(0.)
                        .group_hover(hover_group.clone(), |s| s.opacity(1.))
                })
                .children(open)
                .child(select)
                .children(close)
                .child(div().flex_1())
                .child(remove),
        );

        let to = id.clone();
        let target = id.clone();
        v_flex()
            .id(SharedString::from(format!("drop-{id}")))
            .group(hover_group)
            .rounded_md()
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
            .child(header)
            .children(rows)
            .children(toggle_rows)
            .child(buttons)
            .into_any_element()
    }
}

/// The line above a group's rows: icon, title, details.
fn group_header(cx: &App) -> Div {
    h_flex()
        .gap_2()
        .items_center()
        .px(px(5.))
        .py(px(9.))
        .border_b_1()
        .border_color(cx.theme().border)
}
