import { defineConfig } from "oxlint"

import baseConfig from "@ftll/oxlint-config/effect"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: [...(baseConfig.ignorePatterns ?? []), "/.alchemy/"],
  overrides: [
    {
      // Alchemy's CLI loads a stack from its config file's default export.
      files: ["site/index.ts", "release/index.ts", "domain/index.ts"],
      rules: { "import/no-default-export": "off" },
    },
  ],
})
