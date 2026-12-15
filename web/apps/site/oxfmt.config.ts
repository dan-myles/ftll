import { defineConfig } from "oxfmt"

import baseConfig from "@ftll/oxfmt-config/base"

export default defineConfig({
  ...baseConfig,
  sortTailwindcss: {
    functions: ["cn"],
    preserveWhitespace: true,
    stylesheet: "./src/styles/globals.css",
  },
})
