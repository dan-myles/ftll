import { defineConfig } from "oxlint"

import effect from "@ftll/oxlint-config/effect"

export default defineConfig({
  extends: [effect],
  ignorePatterns: effect.ignorePatterns,
})
