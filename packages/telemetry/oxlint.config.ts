import { defineConfig } from "oxlint"

import baseConfig from "@ftll/oxlint-config/base"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: baseConfig.ignorePatterns,
})
