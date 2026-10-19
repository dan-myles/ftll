import { defineConfig } from "oxlint"
import react from "ultracite/oxlint/react"

import baseConfig from "#oxlint/base.ts"

export default defineConfig({
  extends: [baseConfig, react],
  ignorePatterns: baseConfig.ignorePatterns,
  rules: {
    // Component declarations and hook expressions are both idiomatic here.
    "eslint/func-style": "off",
    // Parent components can call function declarations defined below them.
    "eslint/no-use-before-define": ["error", { functions: false }],
    // Match the repository's named component declarations.
    "react/function-component-definition": [
      "error",
      { namedComponents: "function-declaration" },
    ],
  },
})
