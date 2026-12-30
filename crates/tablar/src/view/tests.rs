use gpui_kit::component::input::{Copy, Redo, Undo};
use gpui_kit::{
    Action, Entity, Modifiers, MouseButton, Pixels, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use tablar_core::config::Config;
use tablar_core::protocol::{Inbound, Tab, Window};
use tablar_core::store::Store;
use tablar_core::{Tablar, server};

use super::TablarView;
use super::scroll::{NestedScroll, is_scrolling};
use crate::model::AppModel;

#[test]
fn a_list_scrolls_only_between_its_ends() {
    let scrolling = |before, after| is_scrolling(px(before), px(after), px(100.));
    assert!(scrolling(0., -10.));
    assert!(scrolling(-95., -120.), "the last bit");
    assert!(!scrolling(-100., -110.), "at the bottom");
    assert!(!scrolling(-110., -120.), "several events in one frame");
    assert!(!scrolling(0., 10.), "at the top");
    assert!(!is_scrolling(px(0.), px(-10.), px(0.)), "nothing to scroll");
}

fn open_view(
    tablar: Tablar,
    cx: &mut TestAppContext,
) -> (Entity<TablarView>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(crate::shortcuts());
    });
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .unwrap()
        .port();
    let (handle, events) = server::spawn(port).unwrap();
    let (view, cx) = cx.add_window_view(|window, cx| {
        let model = gpui_kit::AppContext::new(cx, |cx| AppModel::new(tablar, handle, events, cx));
        let view = TablarView::new(model, window, cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(760.), px(860.)));
    cx.run_until_parked();
    (view, cx)
}

#[gpui_kit::test]
fn grouping_keeps_the_order_of_the_selection(cx: &mut TestAppContext) {
    let tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    let (view, cx) = open_view(tablar, cx);
    let urls: Vec<String> = ["a", "b", "c"].map(String::from).into();
    let grouped = view.update_in(cx, |view, window, cx| {
        view.select_urls(urls.clone(), cx);
        view.start_new_group(window, cx);
        view.label_input
            .update(cx, |input, cx| input.set_value("trip", window, cx));
        view.create_group(cx);
        view.model.read(cx).tablar().groups()[0].pages.clone()
    });
    assert_eq!(grouped, urls);
}

/// Two groups; the one with a, b, c is first.
fn two_groups() -> Tablar {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    let urls = |names: &[&str]| names.iter().map(|n| format!("https://{n}.com")).collect();
    let (id, _) = tablar
        .create_group("first", urls(&["a", "b", "c"]))
        .unwrap();
    tablar.create_group("second", urls(&["x", "y"])).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    tablar.add_to_group(&id, urls(&["d"])).unwrap();
    tablar.finish_change();
    tablar
}

/// The names of the selected pages, e.g. "a b".
fn selected(view: &Entity<TablarView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |view, _| names(&view.selected_urls()))
}

fn names(urls: &[String]) -> String {
    let names = urls.iter().map(|u| u.trim_start_matches("https://"));
    let names: Vec<_> = names.map(|u| u.trim_end_matches(".com")).collect();
    names.join(" ")
}

#[gpui_kit::test]
fn the_keyboard_searches_selects_and_groups(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    cx.simulate_keystrokes("down down space shift-down shift-down");
    assert_eq!(selected(&view, cx), "b c d");
    cx.simulate_keystrokes("escape");
    assert_eq!(selected(&view, cx), "");

    // the search applies at once, and a space in it is just a space
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("second y");
    cx.simulate_keystrokes("down space");
    assert_eq!(selected(&view, cx), "y", "the best match comes first");
    cx.simulate_keystrokes("cmd-g");
    cx.simulate_input("new group");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |view, cx| {
        let group = view.model.read(cx).tablar().groups()[0].clone();
        assert_eq!(
            (group.label.as_str(), names(&group.pages)),
            ("new group", "y".into())
        );
    });

    // the shortcuts still work after the field for the label is gone
    cx.simulate_keystrokes("escape");
    view.read_with(cx, |view, _| assert_eq!(view.query, ""));
    cx.simulate_keystrokes("down space");
    assert_eq!(selected(&view, cx), "y");
}

#[gpui_kit::test]
fn escape_leaves_the_label_before_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    cx.simulate_keystrokes("down space cmd-g escape");
    assert_eq!(selected(&view, cx), "a");
    cx.simulate_keystrokes("down space");
    assert_eq!(selected(&view, cx), "a b");
}

#[gpui_kit::test]
fn only_actions_on_the_selection_clear_it(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    cx.simulate_keystrokes("down space down space");
    view.update(cx, |view, cx| {
        let id = view.model.read(cx).tablar().groups()[0].id.clone();
        let url = |name: &str| format!("https://{name}.com");
        view.open_pages(vec![url("x")], None, cx);
        assert_eq!(names(&view.selected_urls()), "a b");
        view.show_message("error", true, cx);
        assert_eq!(names(&view.selected_urls()), "a b");
        view.remove_pages(vec![(id, url("a"))], cx);
        assert_eq!(names(&view.selected_urls()), "b", "a is gone");
        view.open_selected(None, cx);
        assert!(view.selection.is_empty() && view.message.is_some());
    });
}

#[gpui_kit::test]
fn removing_a_group_can_be_undone(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    let count = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| view.model.read(cx).tablar().groups().len())
    };
    let offers_undo = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.message.as_ref().unwrap().change.is_some()
        })
    };
    view.update(cx, |view, cx| {
        let id = view.model.read(cx).tablar().groups()[0].id.clone();
        view.remove_group(id, cx);
    });
    assert_eq!((count(cx), offers_undo(cx)), (1, true));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!((count(cx), offers_undo(cx)), (2, false));
    cx.simulate_keystrokes("down space");
    assert_eq!(selected(&view, cx), "a", "it is back in its place");
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(count(cx), 1);
    assert_eq!(selected(&view, cx), "", "the page is gone");

    // opening pages changes nothing that could be undone
    view.update(cx, |view, cx| {
        view.open_pages(vec!["https://x.com".into()], None, cx)
    });
    assert!(!offers_undo(cx));

    // the menu greys out what can't be done
    let available = |cx: &mut VisualTestContext, action: &dyn Action| {
        cx.update(|window, cx| window.is_action_available(action, cx))
    };
    assert!(available(cx, &Undo) && !available(cx, &Redo));
    assert!(!available(cx, &Copy));
    cx.simulate_keystrokes("down space");
    assert!(available(cx, &Copy));
    cx.simulate_keystrokes("cmd-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("https://x.com"));

    // in a text field, the shortcut is about the text
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("x");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(count(cx), 1);
}

#[gpui_kit::test]
fn shift_click_selects_a_range(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    view.update(cx, |view, cx| {
        let mut rows = view.visible_rows(view.model.read(cx).tablar());
        assert_eq!(rows.len(), 6);
        let last = rows.swap_remove(3);
        let first = rows.swap_remove(1);
        view.click_row(last.id, last.page, false, cx);
        view.click_row(first.id, first.page, true, cx);
    });
    assert_eq!(selected(&view, cx), "d b c");
}

#[gpui_kit::test]
fn dragging_reorders_and_moves_pages(cx: &mut TestAppContext) {
    let (view, cx) = open_view(two_groups(), cx);
    let groups = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let groups = view.model.read(cx).tablar().groups();
            groups.iter().map(|g| names(&g.pages)).collect::<Vec<_>>()
        })
    };
    let drag = |cx: &mut VisualTestContext, from: &str, to: &str| {
        let at = |cx: &mut VisualTestContext, name: &str| {
            let id = view.read_with(cx, |view, cx| {
                let rows = view.visible_rows(view.model.read(cx).tablar());
                let row = rows
                    .into_iter()
                    .find(|r| names(std::slice::from_ref(&r.page.url)) == name);
                row.unwrap().id
            });
            cx.debug_bounds(Box::leak(id.into_boxed_str()))
                .unwrap()
                .center()
        };
        let (from, to) = (at(cx, from), at(cx, to));
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        for position in [from + point(px(0.), px(5.)), to] {
            cx.simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
    };
    drag(cx, "a", "c");
    assert_eq!(groups(cx), ["b c a d", "x y"], "down: below");
    drag(cx, "d", "b");
    assert_eq!(groups(cx), ["d b c a", "x y"], "up: above");
    drag(cx, "b", "y");
    assert_eq!(groups(cx), ["x b y", "d c a"], "into another group");
    assert_eq!(selected(&view, cx), "", "a drag is not a click");
}

#[gpui_kit::test]
fn scrolling_the_shelf_does_not_scroll_the_window(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    tablar
        .shelve(
            (0..30)
                .map(|i| format!("https://example.com/{i}"))
                .collect(),
        )
        .unwrap();
    for i in 0..30 {
        let urls = vec![format!("https://a.com/{i}"), format!("https://b.com/{i}")];
        tablar.create_group("group", urls).unwrap();
    }
    let (view, cx) = open_view(tablar, cx);

    let shelf =
        |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.shelf_scroll.handle.clone());
    let scroll = |cx: &mut VisualTestContext, dy: Pixels| {
        let position = shelf(cx).bounds().center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), dy)),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    // the shelf moves up on the screen when the window scrolls
    let top = shelf(cx).bounds().top();
    let end = shelf(cx).max_offset().y;
    assert!(end > px(100.), "the shelf has something to scroll");

    scroll(cx, px(-50.));
    assert_eq!(shelf(cx).offset().y, px(-50.));
    assert_eq!(shelf(cx).bounds().top(), top);

    // reaching the end within the same gesture does not move the window either
    scroll(cx, -end);
    scroll(cx, px(-50.));
    assert_eq!(shelf(cx).offset().y, -end);
    assert_eq!(shelf(cx).bounds().top(), top);

    // a new gesture at the end does
    std::thread::sleep(NestedScroll::GESTURE_GAP * 2);
    scroll(cx, px(-50.));
    assert_eq!(shelf(cx).bounds().top(), top - px(50.));
}

#[gpui_kit::test]
fn one_window_shows_its_tabs(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    for (client, name, page) in [(1, "Google Chrome", "a"), (2, "Firefox", "b")] {
        let tab = Tab {
            id: 1,
            url: format!("https://{page}.com"),
            active: true,
            ..Default::default()
        };
        let windows = vec![Window {
            id: 1,
            focused: false,
            tabs: vec![tab],
        }];
        let name = name.into();
        tablar
            .handle_message(client, Inbound::Browser { name, windows })
            .unwrap();
    }
    let (view, cx) = open_view(tablar, cx);
    let rows = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, cx| {
            let rows = view.visible_rows(view.model.read(cx).tablar());
            rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
        })
    };
    let click = |cx: &mut VisualTestContext, card: &'static str| {
        let position = cx.debug_bounds(card).unwrap().center();
        cx.simulate_click(position, Modifiers::default());
    };
    assert!(rows(cx).is_empty());
    click(cx, "window-2-1");
    assert_eq!(rows(cx), ["tab-2-1"]);
    let card = cx.debug_bounds("window-2-1").unwrap();
    click(cx, "window-1-1");
    assert_eq!(rows(cx), ["tab-1-1"], "instead of the other window");
    assert_eq!(cx.debug_bounds("window-2-1"), Some(card), "nothing moves");
    click(cx, "window-1-1");
    assert!(rows(cx).is_empty());
    for shown in [1, 0] {
        view.update(cx, |view, cx| view.toggle_windows(cx));
        assert_eq!(rows(cx).len(), shown);
    }
}

#[gpui_kit::test]
fn window_cards_scroll_sideways(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    let windows = (1..=4)
        .map(|id| Window {
            id,
            focused: false,
            tabs: vec![Tab {
                id,
                url: format!("https://{id}.com"),
                ..Default::default()
            }],
        })
        .collect();
    let name = "Firefox".into();
    tablar
        .handle_message(1, Inbound::Browser { name, windows })
        .unwrap();
    let (_, cx) = open_view(tablar, cx);
    let cards = ["window-1-1", "window-1-2", "window-1-3", "window-1-4"];
    let left = |cx: &mut VisualTestContext| {
        let mut all = cards.map(|card| cx.debug_bounds(card).unwrap().left());
        all.sort_by(|a, b| a.partial_cmp(b).unwrap());
        all
    };
    let before = left(cx);
    let width = cx.debug_bounds("window-1-1").unwrap().size.width;
    let visible = (px(760.) - before[2]) / width;
    assert!((0.45..0.55).contains(&visible), "half of the third card");

    let swipe = |cx: &mut VisualTestContext, x: f32, y: f32| {
        cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(60.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    let top = cx.debug_bounds("window-1-1").unwrap().top();
    swipe(cx, -50., 0.);
    assert_eq!(left(cx)[0], before[0] - px(50.));
    assert_eq!(cx.debug_bounds("window-1-1").unwrap().top(), top);
    swipe(cx, 0., -30.);
    assert_eq!(
        left(cx)[0],
        before[0] - px(50.),
        "up and down is for the page"
    );
}

#[gpui_kit::test]
fn the_rightmost_tab_is_listed_first(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    let tabs = (1..=3).map(|id| Tab {
        id,
        url: format!("https://{id}.com"),
        ..Default::default()
    });
    let windows = vec![Window {
        id: 1,
        focused: false,
        tabs: tabs.collect(),
    }];
    let name = "Firefox".into();
    tablar
        .handle_message(1, Inbound::Browser { name, windows })
        .unwrap();
    let (view, cx) = open_view(tablar, cx);
    view.update(cx, |view, cx| view.toggle_windows(cx));
    cx.run_until_parked();
    let rows = view.read_with(cx, |view, cx| {
        let rows = view.visible_rows(view.model.read(cx).tablar());
        rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
    });
    assert_eq!(rows, ["tab-1-3", "tab-1-2", "tab-1-1"]);
}

#[gpui_kit::test]
fn pages_open_in_the_default_browser_if_connected(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    for (client, name) in [(1, "Google Chrome"), (2, "Firefox")] {
        let (name, windows) = (name.into(), Vec::new());
        tablar
            .handle_message(client, Inbound::Browser { name, windows })
            .unwrap();
    }
    let (view, cx) = open_view(tablar, cx);
    for (app, message) in [
        (None, "Opened 1 web page in browser."),
        (Some("Safari"), "Opened 1 web page in browser."),
        (Some("Google Chrome"), "Opened 1 web page in Chrome."),
        (
            Some("Firefox Developer Edition"),
            "Opened 1 web page in Firefox.",
        ),
    ] {
        view.update(cx, |view, cx| {
            view.default_browser = app.map(str::to_owned);
            view.open_pages(vec!["https://x.com".into()], None, cx);
            assert_eq!(view.message.as_ref().unwrap().text, message);
        });
    }
}

#[gpui_kit::test]
fn tabs_move_to_the_most_likely_other_browser(cx: &mut TestAppContext) {
    let mut tablar = Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap();
    // the higher, the later it was used
    for (client, name, used) in [
        (1, "Google Chrome", 30.),
        (2, "Firefox", 10.),
        (3, "Arc", 20.),
    ] {
        let windows = vec![Window {
            id: 1,
            focused: false,
            tabs: vec![Tab {
                id: 1,
                url: format!("https://{client}.com"),
                active: true,
                last_accessed: Some(used),
                ..Default::default()
            }],
        }];
        let name = name.into();
        tablar
            .handle_message(client, Inbound::Browser { name, windows })
            .unwrap();
    }
    let (view, cx) = open_view(tablar, cx);
    for (default, from, to) in [
        (Some("Firefox"), 1, "Firefox"),
        (Some("Firefox"), 2, "Chrome"),
        (Some("Safari"), 1, "Arc"),
        (None, 3, "Chrome"),
    ] {
        view.update(cx, |view, cx| {
            view.default_browser = default.map(str::to_owned);
            let mut others = view.model.read(cx).tablar().browsers();
            others.retain(|b| b.client != from);
            assert_eq!(view.likely_browser(&others, cx).unwrap().name, to);
        });
    }
}
