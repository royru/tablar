//! The menu bar, and the actions in it that are about the app and not about its window.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::*;

use crate::{
    CloseWindow, FocusSearch, GroupSelection, MainModel, OpenGroup, Quit, SortByModification,
    SortByUsage, StarredOnly, ToggleBrowser, ToggleShelf, WindowPath, open_main_window,
};

const REPOSITORY: &str = "https://github.com/royru/tablar";

actions!(
    tablar,
    [
        About,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        ShowWindow,
        OpenHelp,
        ReportIssue,
        OpenDataFolder,
    ]
);

pub fn shortcuts() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-0", ShowWindow, None),
    ]
}

/// macOS greys out items whose action nothing handles at the moment. It also adds a few of
/// its own, like "Enter Full Screen" and the list of windows.
fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Tablar").items([
            MenuItem::action("About Tablar", About),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Tablar", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Tablar", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Group Selected Pages", GroupSelection),
            MenuItem::action("Open Group in Browser", OpenGroup),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        // text fields handle the same actions, so these work on whatever has the focus
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Find", FocusSearch),
        ]),
        Menu::new("View").items([
            MenuItem::action("Sort by Modification", SortByModification),
            MenuItem::action("Sort by Usage", SortByUsage),
            MenuItem::action("Only Starred Groups", StarredOnly),
            MenuItem::separator(),
            MenuItem::action("Show or Hide Tabs of Browser Window", ToggleBrowser),
            MenuItem::action("Expand or Minimize Shelf", ToggleShelf),
            MenuItem::separator(),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::separator(),
            MenuItem::action("Show Tablar", ShowWindow),
        ]),
        Menu::new("Help").items([
            MenuItem::action("Tablar Help", OpenHelp),
            MenuItem::action("Report an Issue", ReportIssue),
            MenuItem::separator(),
            MenuItem::action("Open Data Folder", OpenDataFolder),
        ]),
    ]
}

pub fn init(cx: &mut App) {
    cx.on_action(|_: &About, _| {
        if let Some(main_thread) = objc2::MainThreadMarker::new() {
            objc2_app_kit::NSApplication::sharedApplication(main_thread)
                .orderFrontStandardAboutPanel(None);
        }
    });
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &ShowWindow, cx| cx.defer(show_window));
    cx.on_action(|_: &OpenHelp, cx| cx.open_url(&format!("{REPOSITORY}#using-it")));
    cx.on_action(|_: &ReportIssue, cx| cx.open_url(&format!("{REPOSITORY}/issues")));
    cx.on_action(|_: &OpenDataFolder, cx| {
        if let Some(WindowPath(path)) = cx.try_global()
            && let Some(folder) = path.parent()
        {
            cx.open_with_system(folder);
        }
    });
    cx.set_menus(menus());
}

/// Closing the window keeps Tablar running, so there may be none.
pub fn show_window(cx: &mut App) {
    if let Some(window) = cx.windows().first() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    } else if let Some(MainModel(model)) = cx.try_global::<MainModel>().cloned() {
        open_main_window(model, cx);
    }
}
