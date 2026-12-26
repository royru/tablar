//! Tablar core: everything that is not UI.
//!
//! Data flow is one-directional. The browser extension talks to the
//! [`server`], whose messages are handed to [`Tablar::handle_message`]. UI
//! commands call methods on [`Tablar`] directly. Every call mutates the
//! in-memory model, writes through to the SQLite [`store`], and returns
//! [`Effects`] (messages to the extension, favicons to fetch, ...) that the
//! caller executes. There is no global pub/sub.

pub mod browser;
pub mod config;
pub mod favicon;
pub mod model;
pub mod protocol;
pub mod search;
pub mod server;
pub mod shelf;
pub mod store;
pub mod tablar;
pub mod timefmt;
mod undo;
pub mod urls;
pub mod window_place;

pub use model::{Favicon, Group, Millis, PageMeta};
pub use server::{ClientId, Target};
pub use tablar::{Effects, FaviconRequest, Tablar};
