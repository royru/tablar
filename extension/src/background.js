// Service worker: reports the open windows and tabs to Tablar, and opens and closes tabs for it.
//
// Chrome may stop and restart this script at any time, so it keeps no state that matters.
// All listeners must be registered synchronously, or Chrome will not wake the script for them.

/** @import { FromApp, Tab } from "../protocol" */

import { connect, send, sendWhenOpen, setHandlers } from "./connection.js"

setHandlers({ onOpen, onClose, onMessage })
connect()

// If Tablar is not running yet, keep trying (30s is the shortest period Chrome allows).
chrome.alarms.create("connect", { periodInMinutes: 0.5 })
chrome.alarms.onAlarm.addListener(connect)
chrome.runtime.onStartup.addListener(connect)
chrome.runtime.onInstalled.addListener(connect)

function onOpen() {
  report()
  createMenu()
}

function onClose() {
  chrome.contextMenus.removeAll()
}

/** @param {FromApp} message */
function onMessage(message) {
  switch (message.type) {
    case "open-tabs":
      return openTabs(message)
    case "close-tabs":
      return closeTabs(message.tabs)
  }
}

// ---- reporting windows and tabs --------------------------------------------

/** Chrome can still list a tab for a moment after it was closed. @type {Set<number>} */
const closed = new Set()

/** @type {ReturnType<typeof setTimeout> | undefined} */
let pendingReport

/** Changes come in bursts (switching a window is up to 3 events), so wait for them to settle. */
function report() {
  pendingReport ??= setTimeout(async () => {
    pendingReport = undefined
    const windows = await chrome.windows.getAll({ populate: true })
    send({
      type: "browser",
      name: browserName(),
      windows: windows.map(w => ({
        id: w.id ?? -1,
        focused: w.focused,
        tabs: (w.tabs ?? []).filter(t => !closed.has(t.id ?? -1)).map(toTab),
      })),
    })
  }, 50)
}

/** @param {chrome.tabs.Tab} tab @returns {Tab} */
function toTab(tab) {
  return {
    id: tab.id ?? -1,
    url: urlOf(tab),
    title: tab.title ?? "",
    active: tab.active,
    lastAccessed: tab.lastAccessed,
    favIconUrl: tab.favIconUrl,
  }
}

/** @param {chrome.tabs.Tab} tab */
function urlOf(tab) {
  return tab.url || tab.pendingUrl || ""
}

/** For example "Google Chrome", "Microsoft Edge" or "Brave". */
function browserName() {
  /** @type {{ brand: string }[]} */
  // @ts-ignore: not in TypeScript's types yet
  const brands = navigator.userAgentData?.brands ?? []
  // the list also has a random, made-up entry such as "Not;A=Brand"
  const names = brands.map(b => b.brand).filter(b => !/not.*brand/i.test(b))
  return names.find(b => b !== "Chromium") ?? "Chromium"
}

chrome.tabs.onCreated.addListener(report)
chrome.tabs.onActivated.addListener(report)
chrome.tabs.onMoved.addListener(report)
chrome.tabs.onAttached.addListener(report)
chrome.tabs.onDetached.addListener(report)
chrome.tabs.onReplaced.addListener(report)
chrome.tabs.onUpdated.addListener((_tabId, change) => {
  if (change.url || change.title || change.favIconUrl) report()
})
chrome.tabs.onRemoved.addListener(tabId => {
  closed.add(tabId)
  setTimeout(() => closed.delete(tabId), 1000)
  report()
})
chrome.windows.onCreated.addListener(report)
chrome.windows.onRemoved.addListener(report)
chrome.windows.onFocusChanged.addListener(report)

// ---- reporting navigation --------------------------------------------------

/** @param {chrome.webNavigation.WebNavigationTransitionCallbackDetails} details */
async function onNavigation({ frameId, tabId, url, transitionType }) {
  if (frameId !== 0) return // iframes
  const tab = await chrome.tabs.get(tabId).catch(() => undefined) // may be closed already
  send({
    type: "navigation",
    tabId,
    openerTabId: tab?.openerTabId,
    url,
    followsLink: ["link", "form_submit", "reload"].includes(transitionType),
  })
}

chrome.webNavigation.onCommitted.addListener(onNavigation)
chrome.webNavigation.onHistoryStateUpdated.addListener(onNavigation) // single-page apps

// ---- context menu and keyboard shortcuts -----------------------------------

/**
 * Except for links, the ids are also the names of the commands in manifest.json.
 * @type {chrome.contextMenus.CreateProperties[]}
 */
const MENU = [
  { id: "shelve", title: "Shelve" },
  { id: "shelve-window", title: "Shelve Window" },
  { id: "group", title: "Group" },
  { id: "group-window", title: "Group Window" },
  { id: "shelve-link", title: "Shelve Link", contexts: ["link"], targetUrlPatterns: ["*://*/*"] },
  { id: "group-link", title: "Group Link", contexts: ["link"], targetUrlPatterns: ["*://*/*"] },
]

function createMenu() {
  // Chrome keeps the menu across restarts of this script, and ids must be unique
  chrome.contextMenus.removeAll(() => MENU.forEach(item => chrome.contextMenus.create(item)))
}

/** @param {string} action @param {string[]} urls */
function capture(action, urls) {
  sendWhenOpen({ type: action.startsWith("shelve") ? "shelve" : "select", urls })
}

/** @param {string} action @param {chrome.tabs.Tab} [tab] */
async function captureTabs(action, tab) {
  tab ??= (await chrome.tabs.query({ active: true, lastFocusedWindow: true }))[0]
  if (!tab) return
  // the active tab is always one of the highlighted (selected) ones
  const tabs = await chrome.tabs.query(
    action.endsWith("-window")
      ? { windowId: tab.windowId }
      : { windowId: tab.windowId, highlighted: true },
  )
  capture(action, tabs.map(urlOf).filter(url => url))
}

chrome.contextMenus.onClicked.addListener((info, tab) => {
  const action = String(info.menuItemId)
  if (info.linkUrl && action.endsWith("-link")) capture(action, [info.linkUrl])
  else captureTabs(action, tab)
})
chrome.commands.onCommand.addListener(captureTabs)

// ---- requests from the app -------------------------------------------------

/** @param {Extract<FromApp, { type: "open-tabs" }>} request */
async function openTabs({ urls, label, newWindow }) {
  const window = newWindow
    ? undefined
    : await chrome.windows.getLastFocused({ windowTypes: ["normal"] }).catch(() => undefined)
  if (!window) {
    const created = await chrome.windows.create({ url: urls })
    if (label) await groupTabs(created?.tabs ?? [], label)
    return
  }

  // reuse tabs that are open already, and put all of them at the end in the requested order
  const open = await chrome.tabs.query({ windowId: window.id })
  const tabs = []
  for (const url of urls) {
    tabs.push(
      open.find(t => urlOf(t) === url) ??
        (await chrome.tabs.create({ url, windowId: window.id, active: false })),
    )
  }
  const last = tabs.at(-1)?.id
  if (last === undefined) return
  await chrome.tabs.move(idsOf(tabs), { index: -1 })
  if (label) await groupTabs(tabs, label)
  await chrome.tabs.update(last, { active: true })
}

/**
 * Puts tabs of one window into its tab group named `label`, which is created if needed.
 * @param {chrome.tabs.Tab[]} tabs @param {string} label
 */
async function groupTabs(tabs, label) {
  const [first, ...rest] = idsOf(tabs)
  if (first === undefined) return
  const windowId = tabs[0].windowId
  const groups = await chrome.tabGroups.query({ windowId })
  const existing = groups.find(g => g.title === label)?.id // `query({ title })` matches patterns
  const groupId = await chrome.tabs.group({
    tabIds: [first, ...rest],
    ...(existing === undefined ? { createProperties: { windowId } } : { groupId: existing }),
  })
  await chrome.tabGroups.update(groupId, { title: label })
}

/** @param {chrome.tabs.Tab[]} tabs */
function idsOf(tabs) {
  return tabs.flatMap(t => t.id ?? [])
}

/** @param {{ id: number, url: string }[]} tabs */
async function closeTabs(tabs) {
  for (const { id, url } of tabs) {
    const tab = await chrome.tabs.get(id).catch(() => undefined)
    if (tab && urlOf(tab) === url) await chrome.tabs.remove(id)
  }
}
