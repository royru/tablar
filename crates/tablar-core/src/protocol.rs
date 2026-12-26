//! Wire format shared with `context-browser-extension`.
//!
//! Every message is `{"endpoint": "...", "data": {...}}`. Only the fields tablar
//! uses are modelled; everything else the extension sends is ignored. The
//! extension is unchanged, so these types mirror
//! `context-browser-extension-types/types.ts`.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Tab {
    pub id: Option<i64>,
    pub window_id: Option<i64>,
    pub url: Option<String>,
    pub title: Option<String>,
    pub active: bool,
    /// ms since epoch; Chrome sends a float
    pub last_accessed: Option<f64>,
    pub fav_icon_url: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    pub id: Option<i64>,
    pub focused: bool,
    pub tabs: Vec<Tab>,
    pub left: Option<i64>,
    pub top: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowserInfo {
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct RuntimeInfo {
    pub browser_info: BrowserInfo,
    pub installation_id: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserEventType {
    TabSwitched,
    TabRemoved,
    WindowUnfocus,
    WindowFocus,
    WindowResized,
    WsConnected,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEvent {
    #[serde(rename = "type")]
    pub kind: BrowserEventType,
    #[serde(default)]
    pub windows: Vec<Window>,
    #[serde(default)]
    pub runtime_info: RuntimeInfo,
    #[serde(default)]
    pub removed_tab: Option<Tab>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CurationLocation {
    /// put each tab on the shelf as its own unlabeled group
    Shelf,
    /// open tablar with the tabs pre-selected so the user can group them
    History,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ManualCuration {
    #[serde(default)]
    pub runtime_info: RuntimeInfo,
    #[serde(default)]
    pub tabs: Vec<Tab>,
    pub location: CurationLocation,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct NavigationDetail {
    #[serde(default)]
    pub tab: Tab,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SequenceUpdate {
    #[serde(default)]
    pub sequence: Vec<NavigationDetail>,
}

/// Messages sent by the extension.
#[derive(Clone, Debug, PartialEq)]
pub enum Inbound {
    Event(BrowserEvent),
    Curation(ManualCuration),
    Sequence(SequenceUpdate),
    /// `capture` and `navigation` were only used by SALI and the studies.
    Ignored(String),
}

#[derive(Deserialize)]
struct Envelope {
    endpoint: String,
    #[serde(default)]
    data: serde_json::Value,
}

pub fn parse_inbound(text: &str) -> anyhow::Result<Inbound> {
    let Envelope { endpoint, data } = serde_json::from_str(text)?;
    Ok(match endpoint.as_str() {
        "event" => Inbound::Event(serde_json::from_value(data)?),
        "curation" => Inbound::Curation(serde_json::from_value(data)?),
        "sequence" => Inbound::Sequence(serde_json::from_value(data)?),
        _ => Inbound::Ignored(endpoint),
    })
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenTabsRequest {
    pub urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Without `window_id`/`tab_id`/`browser_name`, every tab with the URL is closed.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CloseTabRequest {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConfigRequest {
    /// The extension only enables its context menus for `gstell` or `all`.
    pub app_mode: &'static str,
    pub open_tabs_in_new_window: bool,
}

/// Messages sent to the extension.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "endpoint", content = "data", rename_all = "kebab-case")]
pub enum Outbound {
    OpenTabs(OpenTabsRequest),
    CloseTabs(Vec<CloseTabRequest>),
    Config(ConfigRequest),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_browser_event() {
        let msg = json!({
            "endpoint": "event",
            "data": {
                "type": "tab-switched",
                "windows": [{
                    "id": 1, "focused": true, "left": 0, "top": 0, "width": 800, "height": 600,
                    "alwaysOnTop": false,
                    "tabs": [{"id": 7, "windowId": 1, "url": "https://a.com/", "title": "A",
                              "active": true, "lastAccessed": 1700000000000.5, "index": 0}]
                }],
                "runtimeInfo": {"browserInfo": {"name": "Chrome", "vendor": "Google"},
                                "extensionId": "x", "installationId": "inst"}
            }
        });
        let Inbound::Event(ev) = parse_inbound(&msg.to_string()).unwrap() else {
            panic!()
        };
        assert_eq!(ev.kind, BrowserEventType::TabSwitched);
        assert_eq!(ev.runtime_info.installation_id, "inst");
        assert_eq!(ev.windows[0].tabs[0].url.as_deref(), Some("https://a.com/"));
    }

    #[test]
    fn unknown_event_types_and_endpoints_do_not_fail() {
        let ev = json!({"endpoint": "event", "data": {"type": "something-new"}});
        assert!(
            matches!(parse_inbound(&ev.to_string()).unwrap(), Inbound::Event(e) if e.kind == BrowserEventType::Unknown)
        );
        let cap = json!({"endpoint": "capture", "data": {"capture": "..."}});
        assert_eq!(
            parse_inbound(&cap.to_string()).unwrap(),
            Inbound::Ignored("capture".into())
        );
    }

    #[test]
    fn parses_manual_curation() {
        let msg = json!({"endpoint": "curation", "data": {"location": "history", "tabs": [{"url": "https://a.com"}]}});
        let Inbound::Curation(c) = parse_inbound(&msg.to_string()).unwrap() else {
            panic!()
        };
        assert_eq!(c.location, CurationLocation::History);
        assert_eq!(c.tabs.len(), 1);
    }

    #[test]
    fn serializes_outbound_envelopes() {
        let open = Outbound::OpenTabs(OpenTabsRequest {
            urls: vec!["https://a.com".into()],
            label: None,
        });
        assert_eq!(
            serde_json::to_value(&open).unwrap(),
            json!({"endpoint": "open-tabs", "data": {"urls": ["https://a.com"]}})
        );
        let config = Outbound::Config(ConfigRequest {
            app_mode: "gstell",
            open_tabs_in_new_window: true,
        });
        assert_eq!(
            serde_json::to_value(&config).unwrap(),
            json!({"endpoint": "config", "data": {"appMode": "gstell", "openTabsInNewWindow": true}})
        );
        let close = Outbound::CloseTabs(vec![CloseTabRequest {
            url: "u".into(),
            tab_id: Some(3),
            ..Default::default()
        }]);
        assert_eq!(
            serde_json::to_value(&close).unwrap(),
            json!({"endpoint": "close-tabs", "data": [{"url": "u", "tabId": 3}]})
        );
    }
}
