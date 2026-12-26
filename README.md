<p align="center">
  <img src="crates/tablar/assets/icon.svg" width="128" alt="Tablar icon">
</p>

<h1 align="center">Tablar</h1>

> [!WARNING]
> This is an experimental Rust rewrite of the project published in
> [this paper](https://dl.acm.org/doi/10.1145/3772318.3791979). It is not the original
> implementation and may not match its behavior.

Capture and curate the web pages of your work. Tablar consists of a Mac app and a small
extension for Chrome and other Chromium browsers (version 121 or newer).

Tablar (Swiss German for a shelf board, and a home for your tabs) is a native macOS app written in Rust with [gpui](https://gpui.rs) and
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

1. Quit Tablar if it is running.
2. Drag `target/release/Tablar.app` into your Applications folder, replacing an older version.
   Your data is stored elsewhere and is kept.
3. Open Tablar.

### Browser extension

Open `chrome://extensions`, turn on **Developer mode** (top right), click **Load unpacked**
and choose the folder `extension/src`. Keep that folder: the browser loads the extension from
there.

The extension finds the app by itself, within 30 seconds after either of them starts. While
they are connected, the context menu of web pages and links has a Tablar entry. If you select
several tabs (`⌘`-click them), **Shelve** and **Group** take all of them.

`⇧⌘S` shelves the current page or the selected tabs, and `⇧⌘K` groups all pages of the window.
You can change these shortcuts, and add ones for the other actions, at
`chrome://extensions/shortcuts`.

The extension can read the addresses and titles of your tabs, but not the content of pages.
It only talks to the Tablar app on the same Mac.

## Layout

```
crates/
  tablar-core/    no UI: model, SQLite store, search, browser state, extension protocol + WebSocket server
  tablar/         the gpui app (model entity + window)
extension/
  src/            the browser extension: plain JavaScript, loaded by the browser as it is
  protocol.d.ts   the messages between extension and app (Rust side: tablar-core/src/protocol.rs)
scripts/bundle-macos.sh   builds and signs target/release/Tablar.app
```

### Architecture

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

* The extension keeps no state that matters, because Chrome may stop its service worker at any
  time. It sends a snapshot of all windows and tabs after every change; the app works out
  visits, focus times and which search led to a page.

## Development

Requires the toolchain pinned in `rust-toolchain.toml` (installed automatically by rustup).

```sh
cargo dev               # run the app on target/dev-data (empty at first)
cargo test --workspace
```

`cargo dev` is an alias in `.cargo/config.toml`. The browser extension only connects to port
8083, so quit an installed Tablar first.

The dev data folder is never the real one, and `cargo clean` deletes it.

Dependencies are optimized even in dev builds (see `Cargo.toml`), so the debug app is
responsive, and only our own crates are rebuilt after a change (about a second).

After changing the extension, click its reload button on `chrome://extensions`. It needs no
build step; Node.js is only used to check the types:

```sh
cd extension && npm install && npm run check
```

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
ditto -c -k --keepParent target/release/Tablar.app target/release/tablar.zip
xcrun notarytool submit target/release/tablar.zip --keychain-profile tablar --wait
xcrun stapler staple target/release/Tablar.app
```

Then zip the app again, so that the download contains the stapled ticket.

## Data and configuration

Everything lives in one data folder, by default `~/Library/Application Support/tablar/`
(pass `--data-dir <folder>` to use another one):

* `tablar.sqlite` is the database: groups, page titles, visits, favicons.
* `backups/` holds a daily copy of the database; copies older than 3 days are deleted.
* `tablar.log` is the log; above 5 MB it is moved to `tablar.log.old` at the next start.
* `window.yaml` remembers where the window was.
* `config.yaml` is optional; only this key is read:

```yaml
openTabsInNewWindow: false   # open pages in a new browser window
```

## Using it

* **Browser**: the windows and tabs of connected browsers. Click tabs to select them, or
  hover over one to shelve or close it.
* **Shelf**: pages captured on their own (unlabeled single-page groups), from the browser
  section or with the extension's context menu.
* **History**: curated groups, sorted by modification or by last use, or only starred
  groups. Hover over a group to see its buttons, click its icon to star it and its title to
  rename it. Drag pages to reorder them or to move them to another group. Opening several pages of a labelled group puts
  them into a tab group of the same name.
* Select pages anywhere, with `⇧`-click for a range, then **group** them, **add selected** to
  an existing group, open, copy or remove them.
* Closing the window keeps Tablar running for the extension; click the Dock icon or press
  `⌘0` to reopen it. `⌘Q` quits.

| Shortcut | |
| --- | --- |
| `⌘F` | search; `↓` or `↩` goes to the results |
| `↑` `↓` | move through the pages |
| `Space`, `⇧↑` `⇧↓` | select a page, or several |
| `↩`, `⌘↩` | open the page, or its whole group |
| `⌘G`, `⌘C` | group the selected pages, or copy their addresses |
| `⌘1` `⌘2` `⌘3` | sort by modification or by usage, or show only starred groups |
| `⌘Z`, `⇧⌘Z` | undo or redo changes to groups and the shelf, until you quit |
| `Esc` | cancel naming, clear the selection, then the search |

## License

[MIT](LICENSE)
