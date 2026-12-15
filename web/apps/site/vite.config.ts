import tailwindcss from "@tailwindcss/vite"
import { tanstackStart } from "@tanstack/react-start/plugin/vite"
import viteReact from "@vitejs/plugin-react"
import { nitro } from "nitro/vite"
import { defineConfig } from "vite"

/*
 * The site bakes no environment into its bundles (`envPrefix: []`), and the
 * browser's build drops every `console` call. `serve.ts` serves the build
 * with Bun. A hosting build names its Nitro preset in `NITRO_PRESET` (the
 * deploy in `web/infra` sets `vercel`), and only then does Nitro wrap the
 * server for that host.
 */
const preset = process.env.NITRO_PRESET

const config = defineConfig({
  envPrefix: [],
  environments: {
    client: {
      build: {
        rolldownOptions: {
          output: { minify: { compress: { dropConsole: true } } },
        },
      },
    },
  },
  resolve: { tsconfigPaths: true },
  plugins: [
    tailwindcss(),
    tanstackStart(),
    ...(preset === undefined || preset === "" ? [] : [nitro({ preset })]),
    viteReact(),
  ],
})

export default config
