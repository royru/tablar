//! Wire format shared with the browser extension.
//!
//! Every message is a JSON object with a `type`. Keep this in sync with
//! `extension/protocol.d.ts`. The extension only reports what is there; everything
//! that needs memory (visits, focus times, navigation trails) lives in the app, because
//! the browser may stop and restart the extension's background script at any time.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Tab {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub active: bool,
    /// ms since epoch; Chrome sends a float
    pub last_accessed: Option<f64>,
    pub fav_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    pub id: i64,
    pub focused: bool,
    pub tabs: Vec<Tab>,
}

/// Messages sent by the extension.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Inbound {
    /// Everything that is open. Sent on connect and after every change.
    Browser { name: String, windows: Vec<Window> },
    /// A tab went to another page.
    Navigation {
        tab_id: i64,
        /// the tab from which this one was opened
        opener_tab_id: Option<i64>,
        url: String,
        /// false if the user typed an address or searched: that starts a new trail
        follows_link: bool,
    },
    /// Put each page on the shelf.
    Shelve { urls: Vec<String> },
    /// Bring up Tablar with the pages selected, so that the user can group them.
    Select { urls: Vec<String> },
    /// The answer to `OpenTabs` with a `request`: the pages that the browser could open.
    Opened { request: u64, urls: Vec<String> },
    /// Keeps the extension's background script alive.
    Ping,
}

impl Inbound {
    /// Whether the message shows that the user is working in this browser right now.
    pub fn is_user_activity(&self) -> bool {
        match self {
            Inbound::Browser { windows, .. } => windows.iter().any(|w| w.focused),
            Inbound::Shelve { .. } | Inbound::Select { .. } => true,
            Inbound::Navigation { .. } | Inbound::Opened { .. } | Inbound::Ping => false,
        }
    }
}

/// The URL guards against closing a tab that has moved on to another page.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TabRef {
    pub id: i64,
    pub url: String,
}

/// Messages sent to the extension.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Outbound {
    OpenTabs {
        urls: Vec<String>,
        /// name of the browser's tab group to put the tabs in
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        new_window: bool,
        /// asks for an `Opened` message with the same number
        #[serde(skip_serializing_if = "Option::is_none")]
        request: Option<u64>,
    },
    CloseTabs {
        tabs: Vec<TabRef>,
    },
    /// Switch to a tab and put its window on top.
    ShowTab {
        id: i64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: serde_json::Value) -> serde_json::Result<Inbound> {
        serde_json::from_str(&value.to_string())
    }

    #[test]
    fn parses_browser_snapshots() {
        let msg = parse(json!({
            "type": "browser",
            "name": "Google Chrome",
            "windows": [{
                "id": 1, "focused": true,
                "tabs": [{"id": 7, "url": "https://a.com/", "title": "A", "active": true,
                          "lastAccessed": 1700000000000.5, "favIconUrl": "https://a.com/i.png"},
                         {"id": 8, "url": "https://b.com/", "title": "B", "active": false}]
            }]
        }))
        .unwrap();
        assert!(msg.is_user_activity());
        let Inbound::Browser { name, windows } = msg else {
            panic!()
        };
        assert_eq!(name, "Google Chrome");
        assert_eq!(windows[0].tabs[0].last_accessed, Some(1700000000000.5));
        assert_eq!(windows[0].tabs[1].fav_icon_url, None);
    }

    #[test]
    fn parses_the_other_messages() {
        assert_eq!(
            parse(json!({"type": "navigation", "tabId": 2, "openerTabId": 1, "url": "u", "followsLink": true}))
                .unwrap(),
            Inbound::Navigation {
                tab_id: 2,
                opener_tab_id: Some(1),
                url: "u".into(),
                follows_link: true
            }
        );
        assert_eq!(
            parse(json!({"type": "shelve", "urls": ["u"]})).unwrap(),
            Inbound::Shelve {
                urls: vec!["u".into()]
            }
        );
        assert_eq!(
            parse(json!({"type": "select", "urls": []})).unwrap(),
            Inbound::Select { urls: vec![] }
        );
        assert_eq!(
            parse(json!({"type": "opened", "request": 1, "urls": ["u"]})).unwrap(),
            Inbound::Opened {
                request: 1,
                urls: vec!["u".into()]
            }
        );
        assert_eq!(parse(json!({"type": "ping"})).unwrap(), Inbound::Ping);
        assert!(parse(json!({"endpoint": "event", "data": {}})).is_err());
    }

    #[test]
    fn serializes_outbound_messages() {
        assert_eq!(
            serde_json::to_value(Outbound::OpenTabs {
                urls: vec!["https://a.com".into()],
                label: Some("trip".into()),
                new_window: true,
                request: Some(1),
            })
            .unwrap(),
            json!({"type": "open-tabs", "urls": ["https://a.com"], "label": "trip",
                   "newWindow": true, "request": 1})
        );
        assert_eq!(
            serde_json::to_value(Outbound::CloseTabs {
                tabs: vec![TabRef {
                    id: 3,
                    url: "u".into()
                }]
            })
            .unwrap(),
            json!({"type": "close-tabs", "tabs": [{"id": 3, "url": "u"}]})
        );
        assert_eq!(
            serde_json::to_value(Outbound::ShowTab { id: 3 }).unwrap(),
            json!({"type": "show-tab", "id": 3})
        );
    }
}
