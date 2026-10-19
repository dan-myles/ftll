import { defineConfig } from "oxlint"

import baseConfig from "#oxlint/base.ts"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: baseConfig.ignorePatterns,
  overrides: [
    {
      files: ["**/errors.ts"],
      rules: {
        // Related Data.TaggedError classes belong to the same domain module.
        "eslint/max-classes-per-file": "off",
      },
    },
  ],
  rules: {
    // Adapter instance methods can satisfy a contract without reading this.
    "eslint/class-methods-use-this": "off",
    // Effect names operations through Effect.fn, not its generator callback.
    "eslint/func-names": ["error", "as-needed", { generators: "never" }],
    // Pure helpers use declarations; Effect operations use expressions.
    "eslint/func-style": "off",
    // Service declarations precede their deferred implementations.
    "eslint/no-use-before-define": [
      "error",
      { functions: false, variables: false },
    ],
    // Keep related fields together; Effect inference can depend on order.
    "eslint/sort-keys": "off",
    "jsdoc/check-tag-names": ["error", { definedTags: ["remarks", "service"] }],
    // Effect handlers named callback are not Promise-style callbacks.
    "promise/prefer-await-to-callbacks": "off",
    // Keep service operations together inside make, even without captured dependencies.
    "unicorn/consistent-function-scoping": "off",
    // Effect.flatMap and Option.filter accept two arguments without a thisArg.
    "unicorn/no-array-method-this-argument": "off",
    // Schema.Error("Tag")(...) builds a class to extend; adding `new` breaks it.
    "unicorn/throw-new-error": "off",
  },
})
