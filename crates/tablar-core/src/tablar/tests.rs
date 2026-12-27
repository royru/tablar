use super::*;
use crate::protocol::*;

fn tablar() -> Tablar {
    Tablar::open(Store::open_in_memory().unwrap(), Config::default()).unwrap()
}

fn tab(id: i64, url: &str, active: bool) -> Tab {
    Tab {
        id,
        url: url.into(),
        title: format!("title of {url}"),
        active,
        fav_icon_url: Some(format!("{url}/favicon.ico")),
        ..Default::default()
    }
}

fn browser(focused: bool, tabs: Vec<Tab>) -> Inbound {
    Inbound::Browser {
        name: "Chrome".into(),
        windows: vec![Window {
            id: 1,
            focused,
            tabs,
        }],
    }
}

#[test]
fn group_lifecycle_is_persisted() -> Result<()> {
    let mut tablar = tablar();
    let (id, _) = tablar.create_group(
        " research ",
        vec!["https://a.com".into(), "https://b.com".into()],
    )?;
    tablar.set_starred(&id, true)?;
    tablar.add_to_group(&id, vec!["https://c.com".into(), "https://a.com".into()])?;
    assert_eq!(tablar.group(&id).unwrap().label, "research");
    assert_eq!(tablar.group(&id).unwrap().pages.len(), 3);

    // reload from the same store
    let reloaded = Tablar::open(
        std::mem::replace(&mut tablar.store, Store::open_in_memory()?),
        Config::default(),
    )?;
    assert_eq!(reloaded.group(&id), tablar.group(&id));

    tablar.remove_pages(&[(id.clone(), "https://a.com".into())])?;
    assert_eq!(
        tablar.group(&id).unwrap().pages,
        vec!["https://b.com", "https://c.com"]
    );
    tablar.remove_pages(&[
        (id.clone(), "https://b.com".into()),
        (id.clone(), "https://c.com".into()),
    ])?;
    assert!(tablar.group(&id).is_none(), "empty groups are deleted");
    Ok(())
}

#[test]
fn shelving_several_pages_keeps_their_order() -> Result<()> {
    let mut tablar = tablar();
    let urls: Vec<String> = (0..20).map(|i| format!("https://a.com/{i}")).collect();
    tablar.shelve(urls.clone())?;
    let shelved: Vec<&String> = tablar.groups().iter().map(|g| &g.pages[0]).collect();
    assert_eq!(shelved, urls.iter().collect::<Vec<_>>());
    Ok(())
}

#[test]
fn opening_a_group_passes_its_label() -> Result<()> {
    let mut tablar = tablar();
    let urls = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
    tablar.create_group("everything", urls(&["a", "b", "c"]))?;
    tablar.create_group("trip", urls(&["a", "b"]))?;
    tablar.create_group("", urls(&["c", "d"]))?;
    let label = |list: &[&str]| match tablar.open_pages(urls(list), None).send.remove(0).1 {
        Outbound::OpenTabs { label, .. } => label,
        other => panic!("{other:?}"),
    };
    assert_eq!(label(&["a", "b"]).as_deref(), Some("trip"));
    assert_eq!(label(&["b", "c"]).as_deref(), Some("everything"));
    assert_eq!(label(&["c", "d"]), None, "the group has no label");
    assert_eq!(label(&["a", "d"]), None, "not in the same group");
    assert_eq!(label(&["a"]), None, "a single page needs no tab group");
    Ok(())
}

#[test]
fn closing_pages_finds_their_tabs_in_every_browser() -> Result<()> {
    let mut tablar = tablar();
    tablar.handle_message(
        1,
        browser(true, vec![tab(1, "a", true), tab(2, "b", false)]),
    )?;
    tablar.handle_message(
        2,
        browser(false, vec![tab(1, "c", true), tab(5, "a", false)]),
    )?;
    let close = |id, url: &str| Outbound::CloseTabs {
        tabs: vec![TabRef {
            id,
            url: url.into(),
        }],
    };
    assert_eq!(
        tablar.close_pages(&["a".into(), "not open".into()]).send,
        vec![
            (Target::Client(1), close(1, "a")),
            (Target::Client(2), close(5, "a"))
        ]
    );
    assert!(tablar.close_pages(&["not open".into()]).send.is_empty());
    Ok(())
}

#[test]
fn finds_the_groups_of_a_window() -> Result<()> {
    let mut tablar = tablar();
    let urls = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
    tablar.create_group("trip", urls(&["a", "b", "x"]))?;
    tablar.create_group("recipes", urls(&["c"]))?;
    tablar.shelve(urls(&["d"]))?;
    let tabs = (1..)
        .zip(["a", "b", "c", "d"])
        .map(|(id, url)| tab(id, url, id == 1));
    tablar.handle_message(1, browser(true, tabs.collect()))?;
    let tabs = tablar.open_windows().remove(0).tabs;
    let labels = |tabs| -> Vec<&str> {
        let groups = tablar.groups_of(tabs).into_iter();
        groups.map(|g| g.label.as_str()).collect()
    };
    assert_eq!(labels(&tabs), ["trip", "recipes"]);
    assert!(labels(&tabs[3..]).is_empty(), "the shelf is not a group");

    // "a" is in both groups, but only shown in the bigger one
    let recipes = tablar.groups_of(&tabs)[1].id.clone();
    tablar.add_to_group(&recipes, urls(&["a"]))?;
    tablar.create_group("trip 2", urls(&["a", "b", "c"]))?;
    let sections = tablar.sections(tabs.clone()).into_iter();
    let sections: Vec<_> = sections
        .map(|(group, tabs)| {
            let label = group.map(|g| g.label.as_str());
            (label, tabs.iter().map(|t| t.tab_id).collect::<Vec<_>>())
        })
        .collect();
    assert_eq!(sections, [(Some("trip 2"), vec![1, 2, 3]), (None, vec![4])]);

    let effects = tablar.show_tab(&tabs[2]);
    assert_eq!(effects.show_browser.as_deref(), Some("Chrome"));
    assert_eq!(
        effects.send,
        [(Target::Client(1), Outbound::ShowTab { id: 3 })]
    );
    Ok(())
}

#[test]
fn moved_tabs_are_closed_only_when_they_are_open_elsewhere() -> Result<()> {
    let mut tablar = tablar();
    let pages = [
        "https://a.com/",
        "https://b.com/",
        "chrome://settings/",
        "chrome://newtab/",
    ];
    let tabs = (1..).zip(pages).map(|(id, url)| tab(id, url, id == 1));
    tablar.handle_message(1, browser(true, tabs.collect()))?;
    tablar.handle_message(2, browser(false, vec![tab(1, "c", true)]))?;
    let window = tablar.open_windows().remove(0);

    let mut sent = tablar.move_tabs(window.tabs, Some("trip".into()), 2).send;
    let (
        target,
        Outbound::OpenTabs {
            urls,
            label,
            request,
            ..
        },
    ) = sent.remove(0)
    else {
        panic!()
    };
    assert_eq!(label.as_deref(), Some("trip"));
    assert_eq!(
        (target, urls),
        (
            Target::Client(2),
            pages[..2].iter().map(|u| u.to_string()).collect()
        )
    );

    let request = request.unwrap();
    let mut opened = |client, urls: &[&str]| -> Result<Vec<i64>> {
        let urls = urls.iter().map(|u| u.to_string()).collect();
        let effects = tablar.handle_message(client, Inbound::Opened { request, urls })?;
        Ok(effects
            .send
            .into_iter()
            .flat_map(|(target, msg)| {
                assert_eq!(target, Target::Client(1));
                let Outbound::CloseTabs { tabs } = msg else {
                    panic!()
                };
                tabs.into_iter().map(|t| t.id)
            })
            .collect())
    };
    assert!(opened(1, &pages[..2])?.is_empty(), "the wrong browser");
    assert!(opened(2, &[])?.is_empty(), "nothing could be opened");
    assert_eq!(
        opened(2, &pages[..1])?,
        [1, 4],
        "b was not opened, settings can't be"
    );
    assert!(opened(2, &pages[..2])?.is_empty(), "only once");
    Ok(())
}

#[test]
fn extension_connect_tracks_tabs_visits_and_favicons() -> Result<()> {
    let mut tablar = tablar();
    let effects = tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
    assert!(effects.send.is_empty());
    assert_eq!(
        effects.fetch_favicons,
        vec![FaviconRequest {
            host: "a.com".into(),
            favicon_url: "https://a.com/favicon.ico".into()
        }]
    );
    assert!(tablar.is_open("https://a.com"));

    // no duplicate fetch while in flight
    let effects = tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
    assert!(effects.fetch_favicons.is_empty());
    assert_eq!(tablar.title("https://a.com"), "title of https://a.com");
    assert!(tablar.last_visit("https://a.com").is_some());

    let req = FaviconRequest {
        host: "a.com".into(),
        favicon_url: "https://a.com/favicon.ico".into(),
    };
    tablar.favicon_fetched(
        &req,
        Ok(Favicon {
            favicon_url: req.favicon_url.clone(),
            content_type: "image/png".into(),
            data: vec![1],
        }),
    )?;
    assert!(tablar.favicon("https://a.com/page").is_some());

    tablar.handle_disconnected(1)?;
    assert!(!tablar.is_connected());
    assert!(tablar.store().load_pages()?[0].1.last_visit.is_some());
    Ok(())
}

#[test]
fn shelving_and_selecting_pages() -> Result<()> {
    let mut tablar = tablar();
    let urls = vec!["u".to_string()];
    tablar.handle_message(1, Inbound::Shelve { urls: urls.clone() })?;
    tablar.handle_message(1, Inbound::Shelve { urls: urls.clone() })?;
    assert_eq!(tablar.groups().len(), 1, "same page is not shelved twice");

    let effects = tablar.handle_message(1, Inbound::Select { urls })?;
    assert_eq!(effects.select_pages, vec!["u"]);
    Ok(())
}

#[test]
fn grouping_a_selection_moves_shelved_pages_and_copies_the_rest() -> Result<()> {
    let mut tablar = tablar();
    let (shelved, _) = tablar.create_group("", vec!["s".into()])?;
    let (structured, _) = tablar.create_group("keep", vec!["k1".into(), "k2".into()])?;
    // an open tab that was never focused: its title comes from the tab
    tablar.handle_message(1, browser(false, vec![tab(1, "t", false)]))?;
    assert_eq!(tablar.title("t"), "title of t");

    let selection = vec![
        (Some(shelved.clone()), "s".to_string()),
        (Some(structured.clone()), "k1".to_string()),
        (None, "t".to_string()),
        (None, "s".to_string()),
    ];
    let (id, _) = tablar.create_group_from("new", &selection)?;
    assert_eq!(tablar.group(&id).unwrap().pages, vec!["s", "k1", "t"]);
    assert!(tablar.group(&shelved).is_none(), "the shelved page moved");
    assert_eq!(
        tablar.group(&structured).unwrap().pages.len(),
        2,
        "structured groups keep their pages"
    );
    assert!(
        tablar
            .store()
            .load_pages()?
            .iter()
            .any(|(u, p)| u == "t" && p.title == "title of t")
    );

    let (other, _) = tablar.create_group("", vec!["o".into()])?;
    tablar.add_selection_to_group(
        &structured,
        &[
            (Some(other.clone()), "o".into()),
            (Some(structured.clone()), "k1".into()),
        ],
    )?;
    assert_eq!(
        tablar.group(&structured).unwrap().pages,
        vec!["k1", "k2", "o"]
    );
    assert!(tablar.group(&other).is_none());
    Ok(())
}

#[test]
fn moves_pages_within_and_between_groups() -> Result<()> {
    let mut tablar = tablar();
    let urls = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    let (a, _) = tablar.create_group("a", urls("1 2 3"))?;
    let (b, _) = tablar.create_group("b", urls("4"))?;
    let modified = tablar.group(&a).unwrap().ts_modified;

    tablar.move_page(Some(&a), "3", &a, Some("1"))?;
    assert_eq!(tablar.group(&a).unwrap().pages, urls("3 1 2"));
    tablar.move_page(Some(&a), "3", &a, None)?;
    tablar.move_page(Some(&a), "1", &a, Some("1"))?;
    assert_eq!(tablar.group(&a).unwrap().pages, urls("1 2 3"));
    assert_eq!(tablar.group(&a).unwrap().ts_modified, modified);

    tablar.move_page(Some(&a), "2", &b, Some("4"))?;
    assert_eq!(tablar.group(&a).unwrap().pages, urls("1 3"));
    assert_eq!(tablar.group(&b).unwrap().pages, urls("2 4"));

    // an open tab is copied, and the last page takes its group with it
    tablar.move_page(None, "5", &a, None)?;
    tablar.move_page(Some(&b), "4", &a, None)?;
    tablar.move_page(Some(&b), "2", &a, None)?;
    assert_eq!(tablar.group(&a).unwrap().pages, urls("1 3 5 4 2"));
    assert!(tablar.group(&b).is_none());
    assert_eq!(tablar.store().load_groups()?.len(), 1);
    Ok(())
}

#[test]
fn every_change_can_be_undone_and_redone() -> Result<()> {
    type Command<'a> = (&'a str, Box<dyn Fn(&mut Tablar) -> Result<Effects> + 'a>);
    let mut tablar = tablar();
    let (a, _) = tablar.create_group("a", vec!["1".into(), "2".into(), "3".into()])?;
    let (b, _) = tablar.create_group("b", vec!["4".into()])?;
    let (shelved, _) = tablar.create_group("", vec!["s".into()])?;
    tablar.finish_change();
    let selection = [(Some(shelved), "s".to_owned()), (None, "tab".to_owned())];

    // in this order: each command works on what the ones before it left
    let commands: Vec<Command> = vec![
        (
            "shelve",
            Box::new(|t| t.shelve(vec!["x".into(), "y".into()])),
        ),
        ("rename group", Box::new(|t| t.set_label(&a, "new"))),
        ("star group", Box::new(|t| t.set_starred(&a, true))),
        ("unstar group", Box::new(|t| t.set_starred(&a, false))),
        (
            "move page",
            Box::new(|t| t.move_page(Some(&a), "3", &a, Some("1"))),
        ),
        (
            "move page",
            Box::new(|t| t.move_page(Some(&b), "4", &a, None)),
        ),
        (
            "new group",
            Box::new(|t| Ok(t.create_group_from("c", &selection)?.1)),
        ),
        (
            "add pages",
            Box::new(|t| t.add_selection_to_group(&a, &selection)),
        ),
        (
            "remove pages",
            Box::new(|t| t.remove_pages(&[(a.clone(), "1".into())])),
        ),
        ("remove group", Box::new(|t| t.remove_group(&a))),
    ];
    let state = |t: &Tablar| -> Result<Vec<Group>> {
        let groups: Vec<Group> = t.groups().into_iter().cloned().collect();
        let mut stored = t.store().load_groups()?;
        stored.sort_by(|a, b| (b.ts_modified, &a.id).cmp(&(a.ts_modified, &b.id)));
        assert_eq!(groups, stored, "the database has the same");
        Ok(groups)
    };
    let mut states = vec![state(&tablar)?];
    for (_, command) in &commands {
        command(&mut tablar)?;
        tablar.finish_change();
        states.push(state(&tablar)?);
    }
    for (i, (what, _)) in commands.iter().enumerate().rev() {
        assert_eq!(tablar.undo()?, Some(*what));
        assert_eq!(state(&tablar)?, states[i], "undo {what}");
    }
    for (i, (what, _)) in commands.iter().enumerate() {
        assert_eq!(tablar.redo()?, Some(*what));
        assert_eq!(state(&tablar)?, states[i + 1], "redo {what}");
    }
    assert_eq!(tablar.redo()?, None);

    // a new change ends redoing, a command without effect does not
    tablar.undo()?;
    tablar.shelve(vec!["x".into()])?;
    assert_eq!(tablar.redo()?, Some("remove group"));
    tablar.undo()?;
    tablar.shelve(vec!["z".into()])?;
    assert_eq!(tablar.redo()?, None);
    Ok(())
}

#[test]
fn searches_propose_labels() -> Result<()> {
    let mut tablar = tablar();
    let mut go = |tab_id, opener_tab_id, url: &str, follows_link| {
        tablar.handle_message(
            1,
            Inbound::Navigation {
                tab_id,
                opener_tab_id,
                url: url.into(),
                follows_link,
            },
        )
    };
    go(
        1,
        None,
        "https://www.google.com/search?q=gpui+text+input",
        false,
    )?;
    go(1, None, "https://zed.dev/docs", true)?;
    // a link opened in a new tab continues the trail, a typed address does not
    go(2, Some(1), "https://zed.dev/blog", true)?;
    go(1, None, "https://example.com", false)?;
    go(1, None, "https://example.com/next", true)?;

    for url in ["https://zed.dev/docs", "https://zed.dev/blog"] {
        assert_eq!(tablar.propose_label(&[url.into()]), "gpui text input");
    }
    for url in ["https://example.com", "https://example.com/next"] {
        assert_eq!(tablar.propose_label(&[url.into()]), "");
    }
    Ok(())
}

#[test]
fn a_title_that_arrives_late_is_saved() -> Result<()> {
    let mut tablar = tablar();
    let mut loading = tab(1, "https://a.com", true);
    loading.title = String::new();
    tablar.handle_message(1, browser(true, vec![loading]))?;
    tablar.handle_message(1, browser(true, vec![tab(1, "https://a.com", true)]))?;
    assert_eq!(
        tablar.store().load_pages()?[0].1.title,
        "title of https://a.com"
    );
    Ok(())
}
