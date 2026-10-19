import babel from "@rolldown/plugin-babel"
import { sentryTanstackStart } from "@sentry/tanstackstart-react/vite"
import tailwindcss from "@tailwindcss/vite"
import { devtools } from "@tanstack/devtools-vite"
import { tanstackStart } from "@tanstack/react-start/plugin/vite"
import viteReact, { reactCompilerPreset } from "@vitejs/plugin-react"
import { defineConfig } from "vite"

/*
 * The Router, emulated locally under `alchemy dev`, sits in front of the dev
 * server exactly as it does in production: it forwards /api to Argo and owns
 * the forwarded host and scheme, so Vite needs no proxy or port of its own.
 *
 * Sentry's plugin comes last. A deploy's build uploads its source maps, then
 * deletes them, to the project the frontend stack declares: the stack names it
 * in SENTRY_PROJECT, and the deploy supplies SENTRY_ORG and SENTRY_AUTH_TOKEN.
 * Any other build uploads nothing.
 * Sentry reports errors only, so it does not instrument middleware for spans.
 */
const config = defineConfig({
  resolve: { tsconfigPaths: true },
  optimizeDeps: {
    include: ["recharts > eventemitter3"],
    needsInterop: ["eventemitter3"],
  },
  plugins: [
    devtools(),
    tailwindcss(),
    tanstackStart(),
    viteReact(),
    babel({ presets: [reactCompilerPreset()] }),
    sentryTanstackStart({
      autoInstrumentMiddleware: false,
      telemetry: false,
    }),
  ],
})

export default config
