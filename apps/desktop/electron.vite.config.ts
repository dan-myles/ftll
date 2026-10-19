import type { Plugin } from "vite"

import babel from "@rolldown/plugin-babel"
import tailwindcss from "@tailwindcss/vite"
import { tanstackRouter } from "@tanstack/router-plugin/vite"
import viteReact, { reactCompilerPreset } from "@vitejs/plugin-react"
import { defineConfig } from "electron-vite"
import path from "node:path"

/*
 * electron-vite builds the app's three bundles from one config: the main
 * process (`src/main`), the preload script that bridges it to the window
 * (`src/preload`), and the React renderer (`src/renderer`).
 *
 * Main and preload bundle every dependency instead of loading them from
 * node_modules, so the packaged app ships no node_modules at all. That is why
 * every package is a devDependency: electron-builder copies dependencies into
 * the app, and Bun's isolated layout is not one it can walk.
 *
 * The preload script is CommonJS because Electron only runs CommonJS preloads
 * in a sandboxed renderer.
 */
const root = import.meta.dirname

/*
 * The built renderer runs only its own scripts and connects nowhere: mail
 * reaches it through main, never over the network. Development skips the
 * policy, since Vite's dev server injects inline scripts and a websocket.
 */
const csp = {
  name: "ftll:csp",
  apply: "build",
  transformIndexHtml: () => [
    {
      tag: "meta",
      attrs: {
        "http-equiv": "Content-Security-Policy",
        content:
          "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'",
      },
      injectTo: "head-prepend",
    },
  ],
} satisfies Plugin

const config = defineConfig({
  main: {
    build: { externalizeDeps: false },
  },
  preload: {
    build: {
      externalizeDeps: false,
      rolldownOptions: { output: { format: "cjs" } },
    },
  },
  renderer: {
    resolve: { tsconfigPaths: true },
    plugins: [
      tanstackRouter({
        target: "react",
        autoCodeSplitting: true,
        routesDirectory: path.resolve(root, "src/renderer/routes"),
        generatedRouteTree: path.resolve(root, "src/renderer/routeTree.gen.ts"),
      }),
      tailwindcss(),
      viteReact(),
      babel({ presets: [reactCompilerPreset()] }),
      csp,
    ],
  },
})

export default config
