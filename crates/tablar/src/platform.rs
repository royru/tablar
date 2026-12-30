//! What gpui has no function for.

use log::warn;
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSURL, ns_string};

/// Brings a running browser to the front. Browsers can choose which of their windows is on
/// top, but macOS does not let them get in front of the app that the user is working in.
pub fn bring_to_front(browser: &str) {
    let workspace = NSWorkspace::sharedWorkspace();
    let apps = workspace.runningApplications();
    let find = |matches: &dyn Fn(&str) -> bool| {
        apps.iter().find(|app| {
            app.activationPolicy() == NSApplicationActivationPolicy::Regular
                && app.localizedName().is_some_and(|n| matches(&n.to_string()))
        })
    };
    // like "Firefox Developer Edition" or "Brave Browser"
    let app = find(&|name| name == browser).or_else(|| find(&|name| name.starts_with(browser)));
    let Some(url) = app.and_then(|app| app.bundleURL()) else {
        return warn!("[platform] no running app is called {browser}");
    };
    // Like a click in the Dock. macOS often ignores `NSRunningApplication::activate`, even if
    // this app yields to the other one.
    workspace.openApplicationAtURL_configuration_completionHandler(
        &url,
        &NSWorkspaceOpenConfiguration::configuration(),
        None,
    );
}

/// The name of the app that macOS opens web pages with, like "Google Chrome".
pub fn default_browser() -> Option<String> {
    let page = NSURL::URLWithString(ns_string!("https://example.com"))?;
    let app = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&page)?;
    let file = app.lastPathComponent()?.to_string();
    Some(file.trim_end_matches(".app").to_owned())
}
