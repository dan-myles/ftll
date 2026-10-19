import { defineConfig } from "oxlint"

import tanstack from "@ftll/oxlint-config/tanstack"

export default defineConfig({
  extends: [tanstack],
  ignorePatterns: tanstack.ignorePatterns,
})
