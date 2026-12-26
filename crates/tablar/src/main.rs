//! tablar: capture and curate web pages, together with the
//! `context-browser-extension`.

mod favicons;
mod logging;
mod model;
mod view;

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use gpui_kit::component::{ActiveTheme, Theme, ThemeMode, v_flex};
use gpui_kit::*;
use log::{error, info, warn};
use tablar_core::config::{Config, db_path, default_data_dir};
use tablar_core::store::{Store, backup_daily};
use tablar_core::{Tablar, server};

use crate::model::{AppModel, ModelEvent};
use crate::view::TablarView;

/// gpui-kit's bundled icons plus the few Lucide icons tablar adds.
struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match path {
            "icons/puzzle.svg" => Ok(Some(
                include_bytes!("../assets/icons/puzzle.svg")
                    .as_slice()
                    .into(),
            )),
            _ => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

actions!(tablar, [Quit, FocusSearch, ClearSelection, CloseWindow]);

const USAGE: &str = "usage: tablar [--data-dir <folder>] [--port <websocket port>]

  --data-dir  folder holding tablar.sqlite, config.yaml, tablar.log and backups/
              (default: ~/Library/Application Support/tablar)
  --port      overrides the port from config.yaml (default 8083)";

struct Args {
    data_dir: PathBuf,
    port: Option<u16>,
}

fn parse_args() -> Result<Args> {
    let mut args = Args {
        data_dir: default_data_dir(),
        port: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--data-dir" => args.data_dir = it.next().context(USAGE)?.into(),
            "--port" => args.port = Some(it.next().context(USAGE)?.parse().context(USAGE)?),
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
    let mut config =
        Config::load(&config_path).with_context(|| format!("reading {}", config_path.display()))?;
    if let Some(port) = args.port {
        config.port = port;
    }
    let db = db_path(&args.data_dir);
    info!("[main] database {}, config {:?}", db.display(), config);

    let store = Store::open(&db)?;
    let backups = args.data_dir.join("backups");
    std::thread::spawn(move || match backup_daily(&db, &backups, 3) {
        Ok(Some(path)) => info!("[main] wrote backup {}", path.display()),
        Ok(None) => {}
        Err(e) => warn!("[main] backup failed: {e:#}"),
    });

    let tablar = Tablar::open(store, config.clone())?;
    let (handle, events) = server::spawn(config.port)?;
    Ok((tablar, handle, events))
}

fn main() {
    let args = parse_args();
    logging::init(args.as_ref().ok().map(|args| args.data_dir.as_path()));
    let started = args.and_then(|args| start(&args));

    let app = gpui_kit::application().with_assets(AppAssets);
    // closing the window keeps tablar running for the extension; the Dock icon reopens it
    app.on_reopen(|cx| {
        if cx.windows().is_empty()
            && let Some(MainModel(model)) = cx.try_global::<MainModel>().cloned()
        {
            open_main_window(model, cx);
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-f", FocusSearch, Some("Tablar")),
            KeyBinding::new("escape", ClearSelection, Some("Tablar")),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![Menu {
            name: "tablar".into(),
            items: vec![MenuItem::action("Quit tablar", Quit)],
            disabled: false,
        }]);

        match started {
            Ok((tablar, server, events)) => {
                let model = cx.new(|cx| AppModel::new(tablar, server, events, cx));
                // the extension can ask for curation while no window is open
                cx.subscribe(&model, |model, event, cx| {
                    if matches!(event, ModelEvent::SelectPages) && cx.windows().is_empty() {
                        open_main_window(model, cx);
                    }
                })
                .detach();
                cx.set_global(MainModel(model.clone()));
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
            title: Some("tablar".into()),
            ..Default::default()
        }),
        window_min_size: Some(size(px(480.), px(400.))),
        ..Default::default()
    }
}

fn open_main_window(model: Entity<AppModel>, cx: &mut App) {
    let options = window_options(760., 860., cx);
    gpui_kit::open_window(options, cx, move |window, cx| {
        let view = cx.new(|cx| TablarView::new(model, window, cx));
        let focus = view.read(cx).focus_handle();
        window.focus(&focus, cx);
        view
    })
    .detach_and_log_err(cx);
}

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
                    .child("tablar could not start"),
            )
            .child(div().text_color(theme.danger).child(self.0.clone()))
    }
}

fn open_error_window(message: String, cx: &mut App) {
    cx.on_window_closed(|cx, _| cx.quit()).detach();
    gpui_kit::open_window(window_options(520., 220., cx), cx, |_, cx| {
        cx.new(|_| ErrorView(message.into()))
    })
    .detach_and_log_err(cx);
}
