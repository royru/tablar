// Messages between the extension and the app, as JSON over a WebSocket.
// Keep in sync with crates/tablar-core/src/protocol.rs.

export interface Tab {
  id: number
  url: string
  title: string
  active: boolean
  /** ms since epoch */
  lastAccessed?: number
  favIconUrl?: string
}

export interface Window {
  id: number
  focused: boolean
  tabs: Tab[]
}

export type ToApp =
  /** Everything that is open. Sent on connect and after every change. */
  | { type: "browser"; name: string; windows: Window[] }
  /** A tab went to another page. `followsLink` is false for typed addresses and searches. */
  | { type: "navigation"; tabId: number; openerTabId?: number; url: string; followsLink: boolean }
  /** Put each page on the shelf. */
  | { type: "shelve"; urls: string[] }
  /** Bring up Tablar with the pages selected, so that the user can group them. */
  | { type: "select"; urls: string[] }
  /** The answer to `open-tabs` with a `request`: the pages that could be opened. */
  | { type: "opened"; request: number; urls: string[] }
  /** Keeps the background script alive. */
  | { type: "ping" }

export type FromApp =
  /** With a label, the tabs go into a tab group of that name. */
  | { type: "open-tabs"; urls: string[]; label?: string; newWindow: boolean; request?: number }
  /** Tabs that no longer show `url` are left open. */
  | { type: "close-tabs"; tabs: { id: number; url: string }[] }
  /** Switch to a tab and put its window on top. */
  | { type: "show-tab"; id: number }
