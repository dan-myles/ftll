import { defineConfig } from "oxlint"

import baseConfig from "@ftll/oxlint-config/base"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: baseConfig.ignorePatterns,
  overrides: [
    {
      // oxlint loads presets through `extends`, by their default export.
      files: ["presets/*.ts"],
      rules: { "import/no-default-export": "off" },
    },
    {
      // A config reads in the order oxlint applies it, not alphabetically.
      files: ["presets/*.ts", "**/oxlint.config.ts"],
      rules: { "eslint/sort-keys": "off" },
    },
  ],
})
