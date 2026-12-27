//! The application model entity: owns [`Tablar`], pumps extension messages
//! into it, and executes the [`Effects`] that commands produce.

use gpui_kit::*;
use log::{error, warn};
use tablar_core::server::{EventReceiver, ServerEvent, ServerHandle};
use tablar_core::{Effects, Tablar, favicon};

use crate::platform;

/// Things views need to react to beyond "the model changed" (which is `cx.notify()`).
#[derive(Clone, Debug)]
pub enum ModelEvent {
    /// The extension asked to curate these pages: pre-select them.
    SelectPages,
    /// A command failed; tell the user.
    Error(String),
}

pub struct AppModel {
    tablar: Tablar,
    server: ServerHandle,
    /// pages the extension asked to curate, until a window picks them up
    pending_selection: Vec<String>,
    _quit: Subscription,
}

impl EventEmitter<ModelEvent> for AppModel {}

impl AppModel {
    pub fn new(
        tablar: Tablar,
        server: ServerHandle,
        events: EventReceiver<ServerEvent>,
        cx: &mut Context<Self>,
    ) -> Self {
        // all extension traffic is handled here, sequentially, on the UI thread
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |this, cx| this.on_server_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let quit = cx.on_app_quit(|this, _| {
            if let Err(e) = this.tablar.shutdown() {
                error!("[model] saving open visits on quit: {e:#}");
            }
            async {}
        });

        AppModel {
            tablar,
            server,
            pending_selection: Vec::new(),
            _quit: quit,
        }
    }

    pub fn take_pending_selection(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_selection)
    }

    pub fn tablar(&self) -> &Tablar {
        &self.tablar
    }

    /// Runs a command against the core, executes its effects and notifies
    /// observers. Errors are reported via [`ModelEvent::Error`].
    pub fn apply<R>(
        &mut self,
        cx: &mut Context<Self>,
        command: impl FnOnce(&mut Tablar) -> anyhow::Result<(R, Effects)>,
    ) -> Option<R> {
        let result = command(&mut self.tablar);
        self.tablar.finish_change();
        match result {
            Ok((result, effects)) => {
                self.run(effects, cx);
                cx.notify();
                Some(result)
            }
            Err(e) => {
                error!("[model] {e:#}");
                cx.emit(ModelEvent::Error(format!("{e:#}")));
                cx.notify();
                None
            }
        }
    }

    fn on_server_event(&mut self, event: ServerEvent, cx: &mut Context<Self>) {
        match event {
            ServerEvent::Connected(_) => {}
            ServerEvent::Message(client, msg) => {
                self.apply(cx, |tablar| Ok(((), tablar.handle_message(client, msg)?)));
            }
            ServerEvent::Disconnected(client) => {
                self.apply(cx, |tablar| {
                    Ok(((), {
                        tablar.handle_disconnected(client)?;
                        Effects::default()
                    }))
                });
            }
        }
    }

    fn run(&mut self, effects: Effects, cx: &mut Context<Self>) {
        let Effects {
            send,
            fetch_favicons,
            select_pages,
            show_browser,
        } = effects;
        for (target, msg) in send {
            self.server.send(target, &msg);
        }
        if let Some(name) = show_browser {
            platform::bring_to_front(&name);
        }
        for req in fetch_favicons {
            let url = req.favicon_url.clone();
            let task = cx.background_spawn(async move { favicon::fetch(&url) });
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |this, cx| {
                    if let Err(e) = this.tablar.favicon_fetched(&req, result) {
                        warn!("[model] storing favicon: {e:#}");
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        if !select_pages.is_empty() {
            self.pending_selection.extend(select_pages);
            cx.emit(ModelEvent::SelectPages);
        }
    }
}
