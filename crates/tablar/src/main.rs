//! tablar: capture and curate web pages, together with the
//! browser extension in `extension/`.

mod favicons;
mod logging;
mod menu;
mod model;
mod platform;
mod theme;
mod view;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui_kit::component::input::{Copy, Redo, Undo};
use gpui_kit::component::{ActiveTheme, v_flex};
use gpui_kit::*;
use log::{error, info, warn};
use tablar_core::config::{Config, PORT, db_path, default_data_dir};
use tablar_core::store::{Store, backup_daily};
use tablar_core::window_place::{WindowPlace, window_path};
use tablar_core::{Tablar, server};

use crate::model::{AppModel, ModelEvent};
use crate::view::TablarView;

/// gpui-kit's bundled icons, but the ones that Tablar uses are its own, with square corners.
struct AppAssets;

macro_rules! icons {
    ($($name:literal),*) => {
        [$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../assets/icons/", $name, ".svg")).as_slice(),
        )),*]
    };
}

const ICONS: [(&str, &[u8]); 8] = icons![
    "chevron-down",
    "chevron-up",
    "close",
    "copy",
    "plus",
    "puzzle",
    "search",
    "star"
];

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match ICONS.iter().find(|(name, _)| *name == path) {
            Some((_, icon)) => Ok(Some((*icon).into())),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

actions!(
    tablar,
    [
        Quit,
        CloseWindow,
        FocusSearch,
        GoToResults,
        Escape,
        CursorDown,
        CursorUp,
        ExtendDown,
        ExtendUp,
        TogglePage,
        OpenPage,
        OpenGroup,
        GroupSelection,
        SortByModification,
        SortByUsage,
        StarredOnly,
        ToggleBrowser,
        ToggleShelf,
    ]
);

/// See [`TablarView`] for the contexts. Must be bound after `gpui_kit::init`, whose text
/// fields also use the arrow keys.
fn shortcuts() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-f", FocusSearch, Some("Tablar")),
        KeyBinding::new("down", GoToResults, Some("Search > Input")),
        KeyBinding::new("escape", Escape, Some("Tablar")),
        // text fields handle these themselves
        KeyBinding::new("cmd-z", Undo, Some("Tablar")),
        KeyBinding::new("cmd-shift-z", Redo, Some("Tablar")),
        KeyBinding::new("cmd-c", Copy, Some("Tablar")),
        KeyBinding::new("cmd-1", SortByModification, Some("Tablar")),
        KeyBinding::new("cmd-2", SortByUsage, Some("Tablar")),
        KeyBinding::new("cmd-3", StarredOnly, Some("Tablar")),
        KeyBinding::new("cmd-g", GroupSelection, Some("Tablar")),
        KeyBinding::new("down", CursorDown, Some("List")),
        KeyBinding::new("up", CursorUp, Some("List")),
        KeyBinding::new("shift-down", ExtendDown, Some("List")),
        KeyBinding::new("shift-up", ExtendUp, Some("List")),
        KeyBinding::new("space", TogglePage, Some("List")),
        KeyBinding::new("enter", OpenPage, Some("List")),
        KeyBinding::new("cmd-enter", OpenGroup, Some("List")),
    ]
}

const USAGE: &str = "usage: tablar [--data-dir <folder>] [--port <websocket port>]

  --data-dir  folder holding tablar.sqlite, config.yaml, tablar.log and backups/
              (default: ~/Library/Application Support/tablar)
  --port      for tests; the browser extension always connects to 8083 (the default)";

struct Args {
    data_dir: PathBuf,
    port: u16,
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        data_dir: default_data_dir(),
        port: PORT,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--data-dir" => args.data_dir = it.next().context(USAGE)?.into(),
            "--port" => args.port = it.next().context(USAGE)?.parse().context(USAGE)?,
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            // macOS passes e.g. -psn_... when launched from Finder
            other if other.starts_with("-psn") => {}
            other => anyhow::bail!("unknown argument {other}\n{USAGE}"),
        }
    }
    Ok(args)
}

/// Everything that can fail before there is a UI.
fn start(
    args: &Args,
) -> Result<(
    Tablar,
    server::ServerHandle,
    server::EventReceiver<server::ServerEvent>,
)> {
    let config_path = args.data_dir.join("config.yaml");
    let config =
        Config::load(&config_path).with_context(|| format!("reading {}", config_path.display()))?;
    let db = db_path(&args.data_dir);
    info!("[main] database {}, config {:?}", db.display(), config);

    let store = Store::open(&db)?;
    let backups = args.data_dir.join("backups");
    std::thread::spawn(move || match backup_daily(&db, &backups, 3) {
        Ok(Some(path)) => info!("[main] wrote backup {}", path.display()),
        Ok(None) => {}
        Err(e) => warn!("[main] backup failed: {e:#}"),
    });

    let tablar = Tablar::open(store, config)?;
    let (handle, events) = server::spawn(args.port)?;
    Ok((tablar, handle, events))
}

fn main() {
    let args = parse_args();
    logging::init(args.as_ref().ok().map(|args| args.data_dir.as_path()));
    let started = args.and_then(|args| Ok((start(&args)?, window_path(&args.data_dir))));

    let app = gpui_kit::application().with_assets(AppAssets);
    // closing the window keeps Tablar running for the extension; the Dock icon reopens it
    app.on_reopen(menu::show_window);
    app.run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx);
        cx.bind_keys(shortcuts());
        cx.bind_keys(menu::shortcuts());
        menu::init(cx);

        match started {
            Ok(((tablar, server, events), window_path)) => {
                let model = cx.new(|cx| AppModel::new(tablar, server, events, cx));
                // the extension can ask for curation while no window is open
                cx.subscribe(&model, |model, event, cx| {
                    if matches!(event, ModelEvent::SelectPages) && cx.windows().is_empty() {
                        open_main_window(model, cx);
                    }
                })
                .detach();
                cx.set_global(MainModel(model.clone()));
                cx.set_global(WindowPath(window_path));
                open_main_window(model, cx);
            }
            Err(e) => {
                error!("[main] {e:#}");
                open_error_window(format!("{e:#}"), cx);
            }
        }
        cx.activate(true);
    });
}

fn window_options(width: f32, height: f32, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            // only its buttons are visible, in the margin above the browser cards
            appears_transparent: true,
            traffic_light_position: Some(view::WINDOW_BUTTONS),
            ..Default::default()
        }),
        // the view has its own area to move the window
        app_owns_titlebar_drag: true,
        window_min_size: Some(size(px(480.), px(400.))),
        ..Default::default()
    }
}

/// The window opens where it was, as long as that is on a display that is still there.
fn restored_options(path: &Path, cx: &App) -> WindowOptions {
    let Some(place) = WindowPlace::load(path) else {
        return window_options(760., 860., cx);
    };
    let display = cx
        .displays()
        .into_iter()
        .find(|display| display_key(&**display).as_ref() == Some(&place.display));
    let mut options = window_options(place.width, place.height, cx);
    if let Some(display) = display {
        // the display may have another resolution now
        let visible = display.visible_bounds();
        let size = size(px(place.width), px(place.height)).min(&visible.size);
        let origin = point(px(place.x), px(place.y))
            .max(&visible.origin)
            .min(&(visible.bottom_right() - point(size.width, size.height)));
        options.window_bounds = Some(WindowBounds::Windowed(Bounds { origin, size }));
        options.display_id = Some(display.id());
    }
    options
}

fn display_key(display: &dyn PlatformDisplay) -> Option<String> {
    display.uuid().ok().map(|id| id.to_string())
}

/// Saves the place of the window a moment after the user has moved or resized it.
fn remember_place(path: PathBuf, window: &mut Window, cx: &mut Context<TablarView>) {
    let mut _save = Task::ready(());
    cx.observe_window_bounds(window, move |_, window, cx| {
        let WindowBounds::Windowed(bounds) = window.window_bounds() else {
            return;
        };
        let Some(display) = window.display(cx).and_then(|d| display_key(&*d)) else {
            return;
        };
        let place = WindowPlace {
            display,
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        };
        let path = path.clone();
        _save = cx.background_spawn({
            let timer = cx.background_executor().timer(Duration::from_millis(300));
            async move {
                timer.await;
                if let Err(e) = place.save(&path) {
                    warn!("[main] saving the window place: {e:#}");
                }
            }
        });
    })
    .detach();
}

fn open_main_window(model: Entity<AppModel>, cx: &mut App) {
    let path = cx.global::<WindowPath>().0.clone();
    let options = restored_options(&path, cx);
    gpui_kit::open_window(options, cx, move |window, cx| {
        theme::follow_system(window, cx);
        let view = cx.new(|cx| {
            remember_place(path, window, cx);
            TablarView::new(model, window, cx)
        });
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
        view
    })
    .detach_and_log_err(cx);
}

struct WindowPath(PathBuf);

impl Global for WindowPath {}

#[derive(Clone)]
struct MainModel(Entity<AppModel>);

impl Global for MainModel {}

struct ErrorView(SharedString);

impl Render for ErrorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .p_6()
            .gap_3()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .child("Tablar could not start"),
            )
            .child(div().text_color(theme.danger).child(self.0.clone()))
    }
}

fn open_error_window(message: String, cx: &mut App) {
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    gpui_kit::open_window(window_options(520., 220., cx), cx, |window, cx| {
        theme::follow_system(window, cx);
        cx.new(|_| ErrorView(message.into()))
    })
    .detach_and_log_err(cx);
}
