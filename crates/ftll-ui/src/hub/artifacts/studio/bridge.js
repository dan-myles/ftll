// The Artifact Studio's bridge, version 1 (H1): `window.ftll` in an interactive HTML artifact.
// It runs before the page's own scripts. The page talks to FTLL only through these messages; the
// app checks each one, and answers with `window.__ftll.receive`. See docs/VISUALS.md.
(() => {
  "use strict";
  if (window.ftll) return;
  const ipc = window.ipc;
  const send = (message) => {
    try {
      ipc.postMessage(JSON.stringify(Object.assign({ v: 1 }, message)));
    } catch (_) {}
  };
  const data = Object.create(null);
  const listeners = Object.create(null);
  const waiting = new Map();
  let calls = 0;
  const call = (op, args) =>
    new Promise((resolve, reject) => {
      const id = ++calls;
      waiting.set(id, { resolve, reject });
      send(Object.assign({ id, op }, args));
    });
  const emit = (topic, value) => {
    for (const fn of listeners[topic] || []) {
      try {
        fn(value);
      } catch (error) {
        setTimeout(() => {
          throw error;
        });
      }
    }
    try {
      window.dispatchEvent(new CustomEvent("ftll:" + topic, { detail: value }));
    } catch (_) {}
  };
  const clone = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
  const api = {
    version: 1,
    get theme() {
      return data.theme || "dark";
    },
    /** The latest value of a declared topic: "swarm", "threads", "store" or "theme". */
    get(topic) {
      return clone(data[topic]);
    },
    /** Calls `fn` with each value of `topic`, now if one is here. Returns a function that stops. */
    on(topic, fn) {
      (listeners[topic] = listeners[topic] || []).push(fn);
      if (topic in data) {
        const now = clone(data[topic]);
        queueMicrotask(() => fn(now));
      }
      return () => {
        listeners[topic] = (listeners[topic] || []).filter((f) => f !== fn);
      };
    },
    /** The artifact's own key-value store, kept by FTLL and shared with every viewer. */
    store: Object.freeze({
      get: (key) => clone((data.store || {})[key]),
      all: () => clone(data.store || {}),
      set: (key, value) => call("store.set", { key: String(key), value: value === undefined ? null : value }),
      delete: (key) => call("store.set", { key: String(key), value: null }),
    }),
  };
  Object.defineProperty(window, "ftll", { value: Object.freeze(api), enumerable: true });
  Object.defineProperty(window, "__ftll", {
    value: Object.freeze({
      receive(message) {
        if (!message || message.v !== 1) return;
        if (message.re !== undefined) {
          const pending = waiting.get(message.re);
          waiting.delete(message.re);
          if (pending) {
            if (message.error) pending.reject(new Error(message.error));
            else pending.resolve(clone(message.value));
          }
          return;
        }
        if (typeof message.topic !== "string") return;
        data[message.topic] = message.data;
        if (message.topic === "theme") {
          document.documentElement.setAttribute("data-theme", message.data);
          document.documentElement.style.colorScheme = message.data;
        }
        emit(message.topic, clone(message.data));
      },
    }),
  });
  // Inline, the page is as tall as its content; FTLL sizes its frame to it.
  let sized = 0;
  const size = () => {
    const height = Math.ceil(
      Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0),
    );
    if (height !== sized) {
      sized = height;
      send({ op: "size", height });
    }
  };
  const start = () => {
    send({ op: "ready" });
    size();
    try {
      new ResizeObserver(size).observe(document.documentElement);
    } catch (_) {}
  };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start, { once: true });
  else start();
})();
