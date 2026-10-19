import { defineConfig } from "oxfmt"

import baseConfig from "@ftll/oxfmt-config/base"

export default defineConfig({
  ...baseConfig,
  sortTailwindcss: {
    functions: ["cn", "cva"],
    preserveWhitespace: true,
    stylesheet: "../../tooling/tailwind/globals.css",
  },
})
