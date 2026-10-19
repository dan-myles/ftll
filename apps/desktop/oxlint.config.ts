import { defineConfig } from "oxlint"

import baseConfig from "@ftll/oxlint-config/tanstack"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: [...(baseConfig.ignorePatterns ?? []), "/out/"],
})
