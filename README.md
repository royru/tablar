<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="crates/tablar/assets/icon-dark.svg">
    <img src="crates/tablar/assets/icon.svg" width="128" alt="Tablar icon">
  </picture>
</p>

<h1 align="center">tablar</h1>

<p align="center">
  <b>One shelf for all your browsers.</b><br>
  Collect web pages as you work, group them as topics emerge, and let go of the tab clutter.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
    <img src="docs/screenshot.png" width="600" alt="The Tablar window: browser windows as cards on top, one of them open with a list of its tabs, then search, the shelf with single pages, and the recent groups of pages">
  </picture>
</p>

> [!WARNING]
> This is an experimental Rust rewrite of the project published in
> [this paper](https://dl.acm.org/doi/10.1145/3772318.3791979). It is not the original
> implementation and may not match its behavior.

Tablar (Swiss German for a shelf board) consists of a native Mac app and a small extension for
Chrome and other Chromium browsers (version 121 or newer) and for Firefox (140 or newer). The
app is written in Rust with [gpui](https://gpui.rs) and
[gpui-component](https://github.com/longbridge/gpui-kit).

* **Work across browsers**: shelve a page in Chrome, pick it up in Firefox, or move a whole
  window from one to the other.
* **Shelve** tabs you want to keep but don't need open, and close them.
* **Group** pages that belong together, name the group, and reopen it as a whole.
* **Search** everything you kept, and sort groups by when you last changed or used them.
* **Undo** any change to your groups and shelf.
* **Use the keyboard** for all of this, or drag and drop.

**Privacy:** your data stays on your Mac, and there is no account or tracking. The app itself
only goes online to download the icons of the websites you keep or have open.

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

Install it in every browser that you want to use with Tablar.

**Chrome and other Chromium browsers:** open `chrome://extensions`, turn on **Developer mode**
(top right), click **Load unpacked** and choose the folder `extension/src`. Keep that folder:
the browser loads the extension from there.

**Firefox:** open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on…** and
choose the file `extension/src/manifest.json`. Firefox removes it again when you quit, because
the extension is not signed by Mozilla yet. Firefox Developer Edition can keep it:

1. Pack the extension: `(cd extension/src && zip -r ../tablar.xpi .)`
2. In `about:config`, set `xpinstall.signatures.required` to `false`.
3. In `about:addons`, click the gear, then **Install Add-on From File…**, and choose
   `extension/tablar.xpi`.

The extension finds the app by itself, within 30 seconds after either of them starts. While
they are connected, the context menu of web pages and links has a Tablar entry. If you select
several tabs (`⌘`-click them), **Shelve** and **Group** take all of them.

`⇧⌘S` (in Firefox `⌃⇧S`) shelves the current page or the selected tabs, and `⇧⌘K` groups all
pages of the window. You can change these shortcuts, and add ones for the other actions, at
`chrome://extensions/shortcuts`, or in Firefox at `about:addons` with the gear and **Manage
Extension Shortcuts**.

The extension can read the addresses and titles of your tabs, but not the content of pages.
It only talks to the Tablar app on the same Mac.

## Using it

* **Browser windows** are the cards at the top, with an icon for each tab. The tabs are sorted by
  group, and within a group the rightmost comes first. The active tab has a white box (black in
  light mode). The window that you used last comes first; scroll sideways for more. Click an icon
  to jump to that tab in its browser.
* Every group with open tabs has a color, the same one on the cards, in the list of tabs and
  further down where the group is kept. The pages that are open have a mark on the left.
* Click a card to see its tabs in a list below, sorted by group. **Close group** closes the
  tabs of a group in this window; the group keeps the pages. **Shelve all** shelves the tabs
  that are in no group. Click tabs to select them, or hover over one to jump to it, shelve it
  or close it. **Move to…** reopens a group, or the whole window, in a new window of another
  browser and then closes it in the first one. With three or more browsers, hover over the button
  to choose another one.
* **Shelf**: pages captured on their own (unlabeled single-page groups), from the browser
  section or with the extension's context menu.
* **Recent**, **Last used** and **Starred** list your groups: by when you last changed them, by
  when you last visited their pages, or only the starred ones. Hover over a group to see its
  buttons, such as **star** and **unstar** (also the icon next to its title). Click the title to
  rename it. Drag pages to reorder them or to move them to another group. Opening several
  pages of a labelled group puts them into a tab group of the same name.
* Select pages anywhere, with `⇧`-click for a range, then **group** them, **add selected** to
  an existing group, open, copy or remove them.
* **Open tab**, **open group** and `↩` use the default browser of your Mac or, if Tablar is not
  connected to it, the one that you used last. With several browsers connected, hover over the
  button to choose another one.
* The app is light or dark like your Mac. For the Dock icon, macOS has its own setting: **Icon &
  widget style** in System Settings under **Appearance**.
* Drag the window by its top edge. Closing it keeps Tablar running for the extension; click the
  Dock icon or press `⌘0` to reopen it. `⌘Q` quits.

| Shortcut | |
| --- | --- |
| `⌘F` | search; `↓` or `↩` goes to the results |
| `↑` `↓` | move through the pages |
| `Space`, `⇧↑` `⇧↓` | select a page, or several |
| `↩`, `⌘↩` | open the page, or its whole group |
| `⌘G`, `⌘C` | group the selected pages, or copy their addresses |
| `⌘1` `⌘2` `⌘3` | show recent, last used or starred groups |
| `⌘Z`, `⇧⌘Z` | undo or redo changes to groups and the shelf, until you quit |
| `Esc` | cancel naming, clear the selection, then the search |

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

## Development

```sh
cargo dev               # run the app on target/dev-data (empty at first)
cargo test --workspace
```

See [docs/development.md](docs/development.md) for the code layout, the architecture, working on
the extension, and signing the app.

## License

[MIT](LICENSE)
