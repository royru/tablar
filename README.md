<p align="center">
  <img src="crates/tablar/assets/icon.svg" width="128" alt="tablar icon">
</p>

<h1 align="center">tablar</h1>

> [!WARNING]
> This is an experimental Rust rewrite of the project published in
> [this paper](https://dl.acm.org/doi/10.1145/3772318.3791979). It is not the original
> implementation and may not match its behavior.

Capture and curate the web pages of your work, together with the
[context-browser-extension](https://github.com/HASEL-UZH/context-browser-extension).

tablar (Swiss German for a shelf board, and a home for your tabs) is a native macOS app written in Rust with [gpui](https://gpui.rs) and
[gpui-component](https://github.com/longbridge/gpui-kit).

## Install

There are no downloads yet, so you build the app yourself. You need:

* a Mac with Apple Silicon and macOS 26 or newer
* Xcode (open it once after installing, so it can finish its setup)
* [rustup](https://rustup.rs); it installs the right Rust version on the first build

```sh
./scripts/bundle-macos.sh
```

Then:

1. Quit tablar if it is running, and the legacy Gstell app: both listen on port 8083.
2. Drag `target/release/tablar.app` into your Applications folder, replacing an older version.
   Your data is stored elsewhere and is kept.
3. Open tablar. The browser extension connects the next time you open or switch a tab.

## Layout

```
crates/
  tablar-core/    no UI: model, SQLite store, search, browser state, extension protocol + WebSocket server
  tablar/         the gpui app (model entity + window)
scripts/bundle-macos.sh   builds and signs target/release/tablar.app
```

### Architecture

The legacy app wired ~20 global event emitters between modules. That is replaced by a
one-directional flow:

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

## Development

Requires the toolchain pinned in `rust-toolchain.toml` (installed automatically by rustup).

```sh
cargo dev               # run the app on target/dev-data (empty at first), port 8084
cargo test --workspace
```

`cargo dev` is an alias in `.cargo/config.toml`. The browser extension connects to ports
8083, 8084 and 8085 and sends every event to all of them, so a running extension talks to
the dev app and an installed tablar or legacy Gstell (8083) at the same time.

The dev data folder is never the real one, and `cargo clean` deletes it.

Dependencies are optimized even in dev builds (see `Cargo.toml`), so the debug app is
responsive, and only our own crates are rebuilt after a change (about a second).

### Signing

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
ditto -c -k --keepParent target/release/tablar.app target/release/tablar.zip
xcrun notarytool submit target/release/tablar.zip --keychain-profile tablar --wait
xcrun stapler staple target/release/tablar.app
```

Then zip the app again, so that the download contains the stapled ticket.

## Data and configuration

Everything lives in one data folder, by default `~/Library/Application Support/tablar/`
(pass `--data-dir <folder>` to use another one):

* `tablar.sqlite` is the database: groups, page titles, visits, favicons.
* `backups/` holds a daily copy of the database; copies older than 3 days are deleted.
* `tablar.log` is the log; above 5 MB it is moved to `tablar.log.old` at the next start.
* `config.yaml` is optional; only these keys are read:

```yaml
openTabsInNewWindow: false   # the extension opens tabs in a new window
port: 8083                   # WebSocket port the extension connects to (--port overrides it)
```

## Using it

* **Browser**: the windows and tabs of connected browsers. Click tabs to select them.
* **Shelf**: pages captured on their own (unlabeled single-page groups), for example via
  the extension's context menu.
* **History**: curated groups, sorted by modification or by last use, or only starred
  groups. Click a title to rename it. Unlike the legacy app, tablar does not sync starred
  groups to the browser's bookmarks.
* Select pages anywhere, then **group** them, **add selected** to an existing group, open,
  copy or remove them. `⌘F` focuses search, `Esc` clears the selection.
* Closing the window keeps tablar running for the extension; click the Dock icon to
  reopen it. `⌘Q` quits.

## License

[MIT](LICENSE)
