//! Page rows. They look the same everywhere: one line with a tile, the title and the URL, and
//! actions on hover.

use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use tablar_core::browser::OpenTab;
use tablar_core::{Group, Tablar, urls};

use super::TablarView;
use super::browser_button::Label;
use super::panel::PANEL_SPACE;
use super::scroll::scroll_into;
use super::selection::Selected;
use super::style::{action_button, highlighted};
use super::tile::TILE_SIZE;
use crate::theme::palette;

pub(super) const ROW_HEIGHT: f32 = 30.;
/// How far the background of a row goes beyond its line on both sides.
const OVERHANG: f32 = 6.;
/// The part of a row that belongs to the title. The rest is for the URL.
const TITLE_WIDTH: f32 = 0.6;

/// Where a page row is shown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Only open tabs, so there is no URL column.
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
    /// A one-line page row: tile | title | URL. Clicking toggles selection.
    pub(super) fn render_row(
        &mut self,
        tablar: &Tablar,
        mut row: Row,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let palette = palette(cx);
        let show_url = row.place != Place::Browser;
        let (surface, line): (Hsla, Hsla) = match row.place {
            Place::Browser => (rgb(palette.field).into(), theme.border),
            Place::Shelf | Place::Panel => {
                (rgb(palette.card).into(), rgb(palette.card_line).into())
            }
            Place::Group => (theme.background, theme.border),
        };
        let open = show_url && tablar.is_open(&row.page.url);
        let cursor = row.place != Place::Panel && self.is_cursor(&row.id);
        // in the panel, all rows are selected
        let selected = row.place != Place::Panel && self.selection.contains(&row.page);
        let (background, hover) = if selected {
            let fill = Hsla::from(rgb(palette.selected_fill));
            let opacity = palette.selected_opacity;
            (fill.opacity(opacity), fill.opacity(opacity * 1.5))
        } else {
            (transparent_black(), theme.foreground.opacity(0.05))
        };
        // the list in the panel cuts off what is outside
        let overhang = px(if row.place == Place::Panel {
            0.
        } else {
            -OVERHANG
        });
        // open pages have a mark, in the color of their group
        let mark = (open && row.place != Place::Panel).then(|| {
            let group = row.page.group_id.as_deref();
            let color = group.and_then(|id| self.group_colors.get(id));
            div()
                .absolute()
                .left(px(-5.))
                .top(px(5.))
                .w(px(3.))
                .h(px(TILE_SIZE))
                .bg(color.unwrap_or(theme.muted_foreground))
        });
        let tile = self.render_tile(tablar, &row.page.url, row.place, cx);

        let open_id = format!("{}-open", row.id);
        let menu_open = self.is_menu_open(&open_id);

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
            let mut browsers = tablar.browsers();
            browsers.retain(|b| !tablar.is_open_in(b.client, &row.page.url));
            if !(open && browsers.is_empty()) {
                let page = row.page.url.clone();
                actions.push(self.browser_button(
                    open_id.clone(),
                    Label::Open("open tab"),
                    browsers,
                    action_button,
                    move |this, browser, cx| this.open_pages(vec![page.clone()], browser, cx),
                    cx,
                ));
            }
            row.actions.splice(0..0, actions);
        }

        let hover_group = SharedString::from(format!("row-{}", row.id));
        let words = &self.words;
        let cell = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .child(highlighted(text, words, cx))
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
            .gap_2()
            .border_b_1()
            .border_color(line)
            .cursor_pointer()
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
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(overhang)
                    .right(overhang)
                    .bg(if cursor || menu_open {
                        hover
                    } else {
                        background
                    })
                    .group_hover(hover_group.clone(), |s| s.bg(hover))
                    .when(selected, |b| {
                        b.border_l_2().border_color(rgb(palette.selected))
                    }),
            )
            .when(cursor, |r| r.child(self.cursor_mark(row.place, cx)))
            .children(mark)
            .child(tile)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .child(if show_url {
                        cell(row.title).flex_none().w(relative(TITLE_WIDTH)).pr_3()
                    } else {
                        cell(row.title).flex_1()
                    })
                    .when(!row.tags.is_empty(), |r| {
                        r.child(
                            h_flex()
                                .flex_none()
                                .max_w(relative(0.5))
                                .gap_1()
                                .pl_2()
                                .children(row.tags),
                        )
                    })
                    .when(show_url, |r| {
                        r.child(
                            cell(url)
                                .flex_1()
                                .text_size(px(13.))
                                .text_color(theme.muted_foreground),
                        )
                    }),
            )
            // shown while hovering, over the end of the text
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .bg(surface)
                    .when(!menu_open, |b| b.opacity(0.))
                    .group_hover(hover_group, |s| s.opacity(1.))
                    .child(
                        h_flex()
                            .h_full()
                            .items_center()
                            .gap(px(1.))
                            .pl_3()
                            .bg(hover)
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
        .left(px(-OVERHANG))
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
