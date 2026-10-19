/*
 * The main process: it owns the window, the app's lifecycle, and everything
 * the renderer cannot do itself. The renderer runs sandboxed with context
 * isolation and no Node.js, and reaches main only through the channels in
 * `src/shared/ipc.ts`.
 *
 * Only one instance runs: opening the app again focuses the existing window.
 * Links never navigate the window; web links open in the default browser.
 */
import { BrowserWindow, app, shell } from "electron"
import path from "node:path"

import { serve } from "#desktop/main/ipc.ts"
import {
  account,
  connect,
  disconnect,
  sample,
  send,
  update,
} from "#desktop/main/mail.ts"
import { get, list } from "#desktop/main/store.ts"
import { state, sync, watch } from "#desktop/main/sync.ts"

/** How often sync checks the server while the app is open, besides the push IDLE gives. */
const interval = 5 * 60_000

/** The grid's ground, so the window never flashes white; the renderer repaints it if the scheme is light. */
const background = "#121211"

function open() {
  const window = new BrowserWindow({
    width: 1280,
    height: 820,
    minWidth: 720,
    minHeight: 480,
    show: false,
    autoHideMenuBar: true,
    backgroundColor: background,
    titleBarStyle: process.platform === "darwin" ? "hiddenInset" : "default",
    webPreferences: {
      preload: path.join(import.meta.dirname, "../preload/index.cjs"),
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
    },
  })

  window.once("ready-to-show", () => window.show())
  window.webContents.setWindowOpenHandler(({ url }) => {
    external(url)
    return { action: "deny" }
  })
  // Covers the frames messages render in as well as the window. A frame
  // loading its message (`about:srcdoc`) is the only navigation allowed.
  window.webContents.on("will-frame-navigate", (event) => {
    if (event.url.startsWith("about:")) {
      return
    }
    event.preventDefault()
    external(event.url)
  })

  // electron-vite's dev server announces its URL here; a built app has none
  // and loads its bundled renderer.
  const dev = process.env["ELECTRON_RENDERER_URL"]
  if (dev) {
    return window.loadURL(dev)
  }
  return window.loadFile(
    path.join(import.meta.dirname, "../renderer/index.html"),
  )
}

/** Opens a web link in the default browser and ignores every other scheme. */
function external(url: string) {
  const { protocol } = new URL(url)
  if (protocol !== "https:" && protocol !== "http:") {
    return
  }
  void shell.openExternal(url)
}

if (!app.requestSingleInstanceLock()) {
  app.quit()
}

app.on("second-instance", () => {
  const [window] = BrowserWindow.getAllWindows()
  if (!window) {
    return
  }
  if (window.isMinimized()) {
    window.restore()
  }
  window.focus()
})

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") {
    app.quit()
  }
})

app.on("activate", () => {
  if (BrowserWindow.getAllWindows().length === 0) {
    void open()
  }
})

/*
 * Electron fires `ready` only after this module has finished evaluating, so
 * startup listens for it: a top-level `await app.whenReady()` never resolves.
 * Quitting only schedules the exit, so a second instance never registers a
 * listener and opens no window.
 */
if (app.hasSingleInstanceLock()) {
  app.on("ready", () => {
    serve({
      "app.info": () => ({
        name: app.getName(),
        version: app.getVersion(),
        platform: process.platform,
        electron: process.versions.electron,
      }),
      "account.get": account,
      "account.connect": connect,
      "account.sample": sample,
      "account.disconnect": disconnect,
      "sync.status": state,
      "sync.now": sync,
      "threads.list": list,
      "threads.get": get,
      "threads.update": update,
      "messages.send": send,
    })

    void open()
    void sync()
    void watch()
    setInterval(() => {
      void sync()
    }, interval)
    app.on("browser-window-focus", () => {
      void sync()
    })
  })
}
