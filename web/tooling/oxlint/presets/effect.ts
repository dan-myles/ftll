import { defineConfig } from "oxlint"

import baseConfig from "#oxlint/base.ts"

/*
 * For Effect code (web/infra): generators are Effect programs, named by the
 * `Effect.fn` span they run in rather than a function name, and Effect's
 * own idioms (services, `Effect.fn` helpers beside their use) replace the
 * rules written for plain functions. Crabstock's preset, as is.
 */
export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: baseConfig.ignorePatterns,
  rules: {
    "eslint/class-methods-use-this": "off",
    "eslint/func-names": ["error", "as-needed", { generators: "never" }],
    "eslint/func-style": "off",
    "eslint/no-use-before-define": [
      "error",
      { functions: false, variables: false },
    ],
    "eslint/sort-keys": "off",
    "promise/prefer-await-to-callbacks": "off",
    "unicorn/consistent-function-scoping": "off",
    "unicorn/no-array-method-this-argument": "off",
    "unicorn/throw-new-error": "off",
  },
})
