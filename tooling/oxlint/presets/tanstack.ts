import { defineConfig } from "oxlint"
import tanstack from "ultracite/oxlint/tanstack"

import baseConfig from "#oxlint/react.ts"

export default defineConfig({
  extends: [baseConfig, tanstack],
  ignorePatterns: baseConfig.ignorePatterns,
})
