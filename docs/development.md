# Development

All paths and commands are relative to the root of the repository.

## Running and testing

Requires the toolchain pinned in `rust-toolchain.toml` (installed automatically by rustup).

```sh
cargo dev               # run the app on data/ (empty at first)
cargo test --workspace
```

`cargo dev` is an alias in `.cargo/config.toml`. The browser extension only connects to port
8083, so quit an installed Tablar first.

`data/` is ignored by Git. To work on a copy of your real data, quit the dev app and run this
(it replaces the dev data):

```sh
rm -rf data && mkdir -m 700 data
sqlite3 -readonly ~/Library/Application\ Support/tablar/tablar.sqlite ".backup data/tablar.sqlite"
```

A plain `cargo run` uses the real data folder.

Dependencies are optimized even in dev builds (see `Cargo.toml`), so the debug app is
responsive, and only our own crates are rebuilt after a change (about a second).

After changing the extension, click its reload button on `chrome://extensions`, or in Firefox on
`about:debugging#/runtime/this-firefox`. All browsers use the same files. There is no build
step; Node.js is only used to check the types:

```sh
cd extension && npm install && npm run check
```

## Layout

```
crates/
  tablar-core/    no UI: model, SQLite store, search, browser state, extension protocol + WebSocket server
  tablar/         the gpui app: model entity, menu bar, and the window (view.rs, with its parts in view/)
extension/
  src/            the browser extension: plain JavaScript, loaded by the browser as it is
  protocol.d.ts   the messages between extension and app (Rust side: tablar-core/src/protocol.rs)
scripts/bundle-macos.sh   builds and signs target/release/Tablar.app
```

The colors of light and dark mode are in `crates/tablar/src/theme.rs`, those of open groups in
`crates/tablar/src/view/group_colors.rs`. The app icon is
`crates/tablar/assets/Tablar.icon`, which opens in Icon Composer (part of Xcode). `icon.svg`,
`icon-dark.svg` and `icon-small.svg` (up to 48 pixels) are the same drawing for the README, for
`icon.icns` and for the extension; change them together.

## Architecture

Data flows in one direction:

```
 browser extension ──ws──▶ server thread ──channel──▶ AppModel ──▶ Tablar (core)
                                                       ▲   │          │  mutate model, write through to SQLite
 TablarView (UI state) ── commands ────────────────────┘   │          ▼
        ▲                                                  │       Effects { messages to the extension,
        └──────────── cx.notify() / ModelEvent ◀───────────┘                 favicons to fetch, pages to select }
```

* `tablar_core::Tablar` owns all data: the shelf (groups + URL index), page titles and
  visits, favicons, and the state of the connected browsers. Every command and every
  extension message is a method call that returns `Effects` instead of calling out.
  This makes the whole behaviour unit-testable without gpui or a browser.
* `AppModel` (a gpui entity) is the only owner of `Tablar`. It runs the effects
  (sending messages, fetching favicons in the background) and notifies the views.
* `TablarView` keeps only UI state: selection, filter, what is expanded, which title is
  being edited.
* The extension keeps no state that matters, because browsers may stop its background script
  at any time. It sends a snapshot of all windows and tabs after every change; the app works out
  visits, focus times and which search led to a page.

## Signing

`./scripts/bundle-macos.sh` signs the app ad hoc, which is enough on the Mac that built it.
To sign with a "Developer ID Application" certificate, install it in your keychain and pass
its name:

```sh
security find-identity -v -p codesigning   # lists the names
CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" ./scripts/bundle-macos.sh
```

To let others open a downloaded copy without warnings, also notarize the signed app:

```sh
xcrun notarytool store-credentials tablar   # once; asks for your Apple ID and team
ditto -c -k --keepParent target/release/Tablar.app target/release/tablar.zip
xcrun notarytool submit target/release/tablar.zip --keychain-profile tablar --wait
xcrun stapler staple target/release/Tablar.app
```

Then zip the app again, so that the download contains the stapled ticket.
