//! WebSocket server for the browser extension.
//!
//! One thread accepts connections; each connection gets a thread that
//! alternates between reading (with a short timeout) and flushing its outbox.
//! Parsed messages are delivered on a single channel, so the consumer handles
//! all extension traffic sequentially in one place.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

pub use async_channel::Receiver as EventReceiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use log::{debug, info, warn};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::{StatusCode, header::ORIGIN};
use tungstenite::{Message, WebSocket};

use crate::protocol::{Inbound, Outbound, parse_inbound};

pub type ClientId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// the browser the user interacted with most recently, else everyone
    LastUsed,
    All,
    Client(ClientId),
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // one message at a time; boxing buys nothing
pub enum ServerEvent {
    Connected(ClientId),
    Message(ClientId, Inbound),
    Disconnected(ClientId),
}

#[derive(Default)]
struct Registry {
    clients: HashMap<ClientId, Sender<String>>,
    last_used: Option<ClientId>,
}

/// Cheap to clone; sends messages to connected extensions.
#[derive(Clone)]
pub struct ServerHandle {
    registry: Arc<Mutex<Registry>>,
}

impl ServerHandle {
    pub fn send(&self, target: Target, msg: &Outbound) {
        let text = match serde_json::to_string(msg) {
            Ok(t) => t,
            Err(e) => return warn!("[server] could not serialize {msg:?}: {e}"),
        };
        let reg = self.registry.lock().unwrap();
        let recipients: Vec<&Sender<String>> = match target {
            Target::Client(id) => reg.clients.get(&id).into_iter().collect(),
            Target::LastUsed => match reg.last_used.and_then(|id| reg.clients.get(&id)) {
                Some(s) => vec![s],
                None => reg.clients.values().collect(),
            },
            Target::All => reg.clients.values().collect(),
        };
        for s in recipients {
            let _ = s.send(text.clone());
        }
    }

    pub fn client_count(&self) -> usize {
        self.registry.lock().unwrap().clients.len()
    }
}

/// Binds synchronously (so "port in use" surfaces immediately), then serves
/// in the background.
pub fn spawn(port: u16) -> Result<(ServerHandle, EventReceiver<ServerEvent>)> {
    let listener = TcpListener::bind(("127.0.0.1", port)).with_context(|| {
        format!("could not listen on port {port}. Is another tablar instance running?")
    })?;
    info!("[server] listening on 127.0.0.1:{port}");

    let handle = ServerHandle {
        registry: Arc::default(),
    };
    let (events_tx, events_rx) = async_channel::unbounded();
    let accept_handle = handle.clone();
    std::thread::Builder::new()
        .name("tablar-ws-accept".into())
        .spawn(move || {
            static NEXT_ID: AtomicU64 = AtomicU64::new(1);
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                let handle = accept_handle.clone();
                let events = events_tx.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("tablar-ws-{id}"))
                    .spawn(move || serve(id, stream, handle, events));
            }
        })?;
    Ok((handle, events_rx))
}

/// Browsers let any website open a WebSocket to localhost, but always send the page's
/// origin along. Only browser extensions may connect; clients without an origin are
/// not browsers (local scripts, tests).
fn origin_allowed(origin: Option<&[u8]>) -> bool {
    const EXTENSIONS: [&[u8]; 3] = [
        b"chrome-extension://",
        b"moz-extension://",
        b"safari-web-extension://",
    ];
    origin.is_none_or(|o| EXTENSIONS.iter().any(|scheme| o.starts_with(scheme)))
}

#[allow(clippy::result_large_err)] // the signature is given by tungstenite
fn check_origin(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
    let origin = request.headers().get(ORIGIN);
    if origin_allowed(origin.map(|o| o.as_bytes())) {
        debug!("[server] accepted origin {origin:?}");
        return Ok(response);
    }
    warn!("[server] rejected connection from origin {origin:?}");
    let mut rejection = ErrorResponse::new(None);
    *rejection.status_mut() = StatusCode::FORBIDDEN;
    Err(rejection)
}

fn serve(
    id: ClientId,
    stream: TcpStream,
    handle: ServerHandle,
    events: async_channel::Sender<ServerEvent>,
) {
    let mut ws = match tungstenite::accept_hdr(stream, check_origin) {
        Ok(ws) => ws,
        Err(e) => return debug!("[server] handshake failed: {e}"),
    };
    if ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(50)))
        .is_err()
    {
        return;
    }

    let (out_tx, out_rx) = mpsc::channel();
    handle.registry.lock().unwrap().clients.insert(id, out_tx);
    info!("[server] client {id} connected");
    let _ = events.send_blocking(ServerEvent::Connected(id));

    let result = run(id, &mut ws, &out_rx, &handle, &events);
    if let Err(e) = result {
        debug!("[server] client {id}: {e}");
    }

    let mut reg = handle.registry.lock().unwrap();
    reg.clients.remove(&id);
    if reg.last_used == Some(id) {
        reg.last_used = None;
    }
    drop(reg);
    info!("[server] client {id} disconnected");
    let _ = events.send_blocking(ServerEvent::Disconnected(id));
}

fn run(
    id: ClientId,
    ws: &mut WebSocket<TcpStream>,
    outbox: &Receiver<String>,
    handle: &ServerHandle,
    events: &async_channel::Sender<ServerEvent>,
) -> Result<()> {
    loop {
        loop {
            match outbox.try_recv() {
                Ok(text) => ws.send(Message::text(text))?,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }

        match ws.read() {
            Ok(Message::Text(text)) => {
                handle.registry.lock().unwrap().last_used = Some(id);
                match parse_inbound(text.as_str()) {
                    Ok(Inbound::Ignored(_)) => {}
                    Ok(msg) => {
                        if events.send_blocking(ServerEvent::Message(id, msg)).is_err() {
                            return Ok(()); // app shut down
                        }
                    }
                    Err(e) => warn!("[server] unparseable message from client {id}: {e}"),
                }
            }
            Ok(Message::Close(_)) => return Ok(()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::OpenTabsRequest;

    fn next(events: &EventReceiver<ServerEvent>) -> ServerEvent {
        for _ in 0..500 {
            if let Ok(ev) = events.try_recv() {
                return ev;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no server event within 5s")
    }

    /// port 0 is not supported by `spawn`'s contract of a fixed port, so pick a free one
    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn only_extensions_may_connect_from_a_browser() {
        use tungstenite::client::IntoClientRequest;

        let port = free_port();
        let (_handle, _events) = spawn(port).unwrap();
        let connect = |origin: &str| {
            let mut request = format!("ws://127.0.0.1:{port}")
                .into_client_request()
                .unwrap();
            request
                .headers_mut()
                .insert(ORIGIN, origin.parse().unwrap());
            tungstenite::connect(request)
        };

        assert!(connect("chrome-extension://abcdef").is_ok());
        assert!(connect("moz-extension://0b1c-2d3e").is_ok());
        for origin in ["https://example.com", "http://localhost:3000", "null"] {
            match connect(origin) {
                Err(tungstenite::Error::Http(r)) => assert_eq!(r.status(), StatusCode::FORBIDDEN),
                other => panic!("{origin} was not rejected: {other:?}"),
            }
        }
    }

    #[test]
    fn round_trip_with_a_client() {
        let port = free_port();
        let (handle, events) = spawn(port).unwrap();

        let (mut client, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}")).unwrap();
        let ServerEvent::Connected(id) = next(&events) else {
            panic!()
        };

        client
            .send(Message::text(
                r#"{"endpoint":"curation","data":{"location":"shelf","tabs":[]}}"#,
            ))
            .unwrap();
        let ServerEvent::Message(from, Inbound::Curation(_)) = next(&events) else {
            panic!()
        };
        assert_eq!(from, id);

        handle.send(
            Target::LastUsed,
            &Outbound::OpenTabs(OpenTabsRequest {
                urls: vec!["u".into()],
                label: None,
            }),
        );
        let reply = client.read().unwrap();
        assert_eq!(
            reply.into_text().unwrap().as_str(),
            r#"{"endpoint":"open-tabs","data":{"urls":["u"]}}"#
        );

        client.close(None).unwrap();
        let _ = client.flush();
        loop {
            match next(&events) {
                ServerEvent::Disconnected(d) => break assert_eq!(d, id),
                _ => continue,
            }
        }
        assert_eq!(handle.client_count(), 0);
    }
}
