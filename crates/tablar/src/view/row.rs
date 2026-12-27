//! Page rows. They look the same everywhere: one line with title | URL columns, and badges as
//! dots that turn into labels, next to actions, on hover.

use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::OpenTab;
use tablar_core::{Group, Tablar, urls};

use super::TablarView;
use super::browser::open_choices;
use super::panel::PANEL_SPACE;
use super::scroll::scroll_into;
use super::selection::Selected;
use super::style::{
    CARD_BORDER, CARD_ROW, OPEN, SELECTED, action_button, badge, dot, field_background, highlighted,
};

pub(super) const ROW_HEIGHT: f32 = 30.;

/// Where a page row is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Only open tabs, so there are no URL column and no "open" badge.
    Browser,
    Shelf,
    Group,
    Panel,
}

/// A page row to render.
pub(super) struct Row {
    pub(super) id: String,
    pub(super) place: Place,
    pub(super) page: Selected,
    pub(super) title: String,
    pub(super) border: bool,
    pub(super) actions: Vec<AnyElement>,
    /// shown after the title
    pub(super) tags: Vec<AnyElement>,
}

impl Row {
    pub(super) fn new(
        id: String,
        place: Place,
        group_id: Option<&str>,
        url: &str,
        title: String,
    ) -> Self {
        Row {
            id,
            place,
            page: Selected {
                group_id: group_id.map(str::to_owned),
                url: url.to_owned(),
            },
            title,
            border: true,
            actions: Vec::new(),
            tags: Vec::new(),
        }
    }
}

// The ids of page rows. A page can be in several places, so they say where it is.

pub(super) fn tab_row_id(tab: &OpenTab) -> String {
    format!("tab-{}-{}", tab.client, tab.tab_id)
}

pub(super) fn shelf_row_id(group_id: &str, url: &str) -> String {
    format!("shelf-{group_id}-{url}")
}

pub(super) fn group_row_id(group_id: &str, url: &str) -> String {
    format!("group-{group_id}-{url}")
}

/// A page row that is being dragged.
pub(super) struct DraggedPage {
    pub(super) page: Selected,
    pub(super) title: SharedString,
}

/// What follows the pointer while dragging a page.
struct DragLabel {
    title: SharedString,
    /// where the pointer grabbed the row
    offset: Point<Pixels>,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .pl(self.offset.x + px(10.))
            .pt(self.offset.y + px(6.))
            .child(
                div()
                    .max_w(px(300.))
                    .truncate()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_md()
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(self.title.clone()),
            )
    }
}

impl TablarView {
    pub(super) fn render_favicon(&mut self, tablar: &Tablar, url: &str, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let globe = move || {
            Icon::new(IconName::Globe)
                .small()
                .text_color(muted)
                .into_any_element()
        };
        match tablar.favicon(url).and_then(|f| self.favicons.get(&f)) {
            // some favicons are valid for browsers but not for gpui's decoder
            Some(image) => img(image)
                .size_4()
                .flex_none()
                .with_fallback(globe)
                .into_any_element(),
            None => globe(),
        }
    }

    /// A one-line page row: favicon | title | URL. Badges are dots that turn
    /// into labels on hover, next to the row's actions. Clicking toggles selection.
    pub(super) fn render_row(
        &mut self,
        tablar: &Tablar,
        mut row: Row,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selected = self.selection.contains(&row.page);
        let show_url = row.place != Place::Browser;
        let (surface, line): (Hsla, Hsla) = match row.place {
            Place::Browser => (field_background(cx), theme.border),
            Place::Shelf | Place::Panel => (rgb(CARD_ROW).into(), rgb(CARD_BORDER).into()),
            Place::Group => (theme.background, theme.border),
        };
        let open = show_url && tablar.is_open(&row.page.url);
        let cursor = row.place != Place::Panel && self.is_cursor(&row.id);
        // in the panel, all rows are selected
        let (background, hover) = if selected && row.place != Place::Panel {
            let yellow = Hsla::from(rgb(SELECTED));
            (yellow.opacity(0.07), yellow.opacity(0.12))
        } else {
            (transparent_black(), theme.list_hover)
        };
        let icon = self.render_favicon(tablar, &row.page.url, cx);

        if show_url {
            let mut actions = Vec::new();
            if open {
                let page = row.page.url.clone();
                actions.push(
                    action_button(format!("{}-close", row.id), "close tab", cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_pages(std::slice::from_ref(&page), cx);
                        }))
                        .into_any_element(),
                );
            }
            for (browser, label) in open_choices(tablar, 1) {
                // with one browser there is a choice between opening and closing
                if browser
                    .as_ref()
                    .map_or(open, |b| tablar.is_open_in(b.client, &row.page.url))
                {
                    continue;
                }
                let page = row.page.url.clone();
                actions.push(
                    action_button(format!("{}-{label}", row.id), label, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_pages(vec![page.clone()], browser.as_ref(), cx);
                        }))
                        .into_any_element(),
                );
            }
            row.actions.splice(0..0, actions);
        }

        let mut badges: Vec<(&'static str, u32)> = Vec::new();
        if selected {
            badges.push(("selected", SELECTED));
        }
        if open {
            badges.push(("open", OPEN));
        }

        let hover_group = SharedString::from(format!("row-{}", row.id));
        let words = &self.words;
        // the padding is inside, so that the columns are equally wide with and without dots
        let cell = |text: String, dots: usize| {
            div().flex_1().min_w_0().px(px(5.)).child(
                div()
                    .when(dots > 0, |text| text.pr(px(dots as f32 * 18. + 1.)))
                    .truncate()
                    .child(highlighted(text, words, cx)),
            )
        };
        // the last text ends before the dots
        let dots = badges.len();
        let title_dots = if show_url || !row.tags.is_empty() {
            0
        } else {
            dots
        };
        let url = urls::without_protocol(&row.page.url).to_owned();
        let dragged = DraggedPage {
            page: row.page.clone(),
            title: row.title.clone().into(),
        };
        // the rows are not in the order of the group while searching
        let drop_target =
            (row.place == Place::Group && self.words.is_empty()).then(|| row.page.clone());
        let id = row.id.clone();
        let page = row.page;

        div()
            .id(SharedString::from(row.id))
            .debug_selector(|| id.clone())
            .group(hover_group.clone())
            .relative()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .flex_none()
            .when(row.border, |r| r.border_b_1().border_color(line))
            .cursor_pointer()
            .bg(if cursor { hover } else { background })
            .hover(|s| s.bg(hover))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if row.place == Place::Panel {
                    this.toggle(page.clone(), cx);
                } else {
                    this.click_row(id.clone(), page.clone(), event.modifiers().shift, cx);
                }
            }))
            .when(row.place != Place::Panel, |r| {
                r.on_drag(dragged, |dragged, offset, _, cx| {
                    let title = dragged.title.clone();
                    cx.new(|_| DragLabel { title, offset })
                })
            })
            .when_some(drop_target, |r, target| self.drop_zone(r, target, cx))
            .when(cursor, |r| r.child(self.cursor_mark(row.place, cx)))
            .child(
                div()
                    .flex_none()
                    .w(px(ROW_HEIGHT))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .child(
                        cell(row.title, title_dots)
                            .when(show_url, |c| c.border_r_1().border_color(line)),
                    )
                    .when(!row.tags.is_empty(), |r| {
                        r.child(
                            h_flex()
                                .flex_none()
                                .max_w(relative(0.5))
                                .gap_1()
                                .pl_2()
                                // next to the dot of selected rows
                                .pr(px(if selected { 24. } else { 6. }))
                                .children(row.tags),
                        )
                    })
                    .when(show_url, |r| {
                        r.child(cell(url, dots).text_color(theme.muted_foreground))
                    }),
            )
            // badge dots, hidden while hovering
            .when(!badges.is_empty(), |r| {
                r.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .pr_1p5()
                        .gap_1p5()
                        .items_center()
                        .group_hover(hover_group.clone(), |s| s.opacity(0.))
                        .children(badges.iter().map(|(_, color)| dot(*color, 12.))),
                )
            })
            // badge labels and actions, shown while hovering
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .bg(surface)
                    .opacity(0.)
                    .group_hover(hover_group, |s| s.opacity(1.))
                    .child(
                        h_flex()
                            .h_full()
                            .items_center()
                            .gap_1()
                            .px_1()
                            .bg(hover)
                            .children(badges.iter().map(|(text, color)| badge(text, *color)))
                            .children(row.actions),
                    ),
            )
            .into_any_element()
    }

    /// Lets pages be dropped above or below the row of `target`.
    pub(super) fn drop_zone(
        &self,
        row: Stateful<Div>,
        target: Selected,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let group_id = target.group_id.unwrap_or_default();
        let url = target.url;
        let model = self.model.clone();
        let (gid, page) = (group_id.clone(), url.clone());
        row.drag_over::<DraggedPage>(move |style, dragged, _, cx| {
            let below = model
                .read(cx)
                .tablar()
                .group(&gid)
                .is_some_and(|group| drops_below(group, &dragged.page, &page));
            let style = style.border_color(cx.theme().foreground);
            if below {
                style.border_b_2()
            } else {
                style.border_b_0().border_t_2()
            }
        })
        .on_drop(cx.listener(move |this, dragged: &DraggedPage, _, cx| {
            let Some(group) = this.model.read(cx).tablar().group(&group_id) else {
                return;
            };
            let before = if drops_below(group, &dragged.page, &url) {
                let mut after = group.pages.iter().skip_while(|u| **u != url).skip(1);
                after.next().cloned()
            } else {
                Some(url.clone())
            };
            this.drop_page(&dragged.page, &group_id, before, cx);
        }))
    }

    /// The bar on the left of the row that the keyboard has reached. Scrolls it into view.
    pub(super) fn cursor_mark(&self, place: Place, cx: &Context<Self>) -> impl IntoElement + use<> {
        let reveal = self.reveal.clone();
        let page = self.page_scroll.clone();
        let shelf = (place == Place::Shelf && !self.shelf_expanded)
            .then(|| self.shelf_scroll.handle.clone());
        let covered = px(if self.selection.is_empty() {
            0.
        } else {
            PANEL_SPACE
        });
        canvas(
            move |bounds, window, _| {
                if !reveal.take() {
                    return;
                }
                let mut row = bounds;
                if let Some(shelf) = shelf {
                    row.origin.y += scroll_into(&shelf, shelf.bounds(), row);
                }
                let mut view = page.bounds();
                view.size.height -= covered;
                // also show what is around it, like the title of its group
                let around = px(50.);
                row.origin.y -= around;
                row.size.height += around * 2.;
                scroll_into(&page, view, row);
                window.request_animation_frame();
            },
            |_, _, _, _| {},
        )
        .absolute()
        .left_0()
        .top_0()
        .bottom_0()
        .w(px(2.))
        .bg(cx.theme().foreground)
    }
}

/// Where a page goes when it is dropped on a row of a group: `true` for below the row.
/// Dragging down within a group puts it below, everything else above.
fn drops_below(group: &Group, dragged: &Selected, url: &str) -> bool {
    let position = |url: &str| group.pages.iter().position(|u| u == url);
    dragged.group_id.as_deref() == Some(group.id.as_str()) && position(&dragged.url) < position(url)
}
