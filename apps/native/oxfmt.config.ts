import { defineConfig } from "oxfmt"

import baseConfig from "@ftll/oxfmt-config/base"

export default defineConfig({
  ...baseConfig,
  // Expo and Uniwind write these; Uniwind rewrites its types on every Metro run.
  ignorePatterns: [
    ...(baseConfig.ignorePatterns ?? []),
    "/.expo/",
    "/android/",
    "/ios/",
    "/src/types/uniwind-types.d.ts",
  ],
  sortTailwindcss: {
    functions: ["cn", "tv"],
    preserveWhitespace: true,
    stylesheet: "./src/styles/globals.css",
  },
})
