// The WebSocket connection to the Tablar app.

/** @import { FromApp, ToApp } from "../protocol" */

const APP = "ws://127.0.0.1:8083"

// Browsers stop the background script after 30s without activity.
const PING_MS = 20_000

/** @type {WebSocket | undefined} */
let socket

/** Messages that must not get lost while the connection is being opened. @type {ToApp[]} */
let waiting = []

/** @type {{ onOpen: () => void, onClose: () => void, onMessage: (message: FromApp) => void }} */
let handlers

/** @param {typeof handlers} h */
export function setHandlers(h) {
  handlers = h
}

/** Does nothing if there already is a connection. */
export function connect() {
  if (socket) return
  const ws = new WebSocket(APP)
  socket = ws
  /** @type {ReturnType<typeof setInterval> | undefined} */
  let ping

  ws.onopen = () => {
    ping = setInterval(() => {
      send({ type: "ping" }) // counts as activity in Chrome
      chrome.runtime.getPlatformInfo() // Firefox only counts calls of its API
    }, PING_MS)
    handlers.onOpen()
    waiting.forEach(send)
    waiting = []
  }
  ws.onmessage = event => handlers.onMessage(JSON.parse(event.data))
  // also called when the app is not running
  ws.onclose = () => {
    clearInterval(ping)
    socket = undefined
    waiting = []
    handlers.onClose()
  }
}

/** Sends a message if there is a connection, and otherwise tries to connect. @param {ToApp} message */
export function send(message) {
  if (socket?.readyState === WebSocket.OPEN) {
    socket.send(JSON.stringify(message))
    return true
  }
  connect()
  return false
}

/** Like `send`, but waits for a connection that is being opened. @param {ToApp} message */
export function sendWhenOpen(message) {
  if (!send(message)) waiting.push(message)
}
