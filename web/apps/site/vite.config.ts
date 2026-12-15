import tailwindcss from "@tailwindcss/vite"
import { tanstackStart } from "@tanstack/react-start/plugin/vite"
import viteReact from "@vitejs/plugin-react"
import { defineConfig } from "vite"

/*
 * The site bakes no environment into its bundles (`envPrefix: []`), and the
 * browser's build drops every `console` call. `serve.ts` serves the build
 * with Bun.
 */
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
  plugins: [tailwindcss(), tanstackStart(), viteReact()],
})

export default config
