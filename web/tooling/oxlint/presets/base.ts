import { defineConfig } from "oxlint"
import ultracite from "ultracite/oxlint/core"

const baseConfig = defineConfig({
  extends: [ultracite],
  // Rooted at each consumer's config directory and read by the editor too.
  // App-specific paths belong in that app's config, anchored with `/`. Match
  // generated code by suffix or folder. Presets and apps must spread these,
  // since `extends` drops them.
  ignorePatterns: [
    ...(ultracite.ignorePatterns ?? []),
    "**/.cache/",
    "**/.nitro/",
    "**/.output/",
    "**/.tanstack/",
    "**/.turbo/",
    "**/dist/",
    "**/generated/**",
    "**/*.gen.*",
    "**/*.generated.*",
  ],
  options: {
    // A suppression nothing needs anymore hides the next real problem.
    reportUnusedDisableDirectives: "error",
    // Rules that read types, such as no-floating-promises, run only through
    // oxlint-tsgolint, a root devDependency; without it oxlint skips them
    // without a word.
    typeAware: true,
  },
  rules: {
    // A const and type may share a name; TypeScript rejects real redeclarations.
    "eslint/no-redeclare": "off",
    // TSDoc's @remarks carries a declaration's longer explanation.
    "jsdoc/check-tag-names": ["error", { definedTags: ["remarks"] }],
    "typescript/consistent-type-imports": "error",
    "typescript/no-import-type-side-effects": "error",
    "eslint/max-depth": ["error", { max: 3 }],
    "eslint/no-var": "error",
    "eslint/prefer-const": "error",
    "eslint/prefer-template": "error",
    "import/no-default-export": "error",
    "unicorn/no-nested-ternary": "error",
  },
  overrides: [
    {
      // Tools load their config files by default export.
      files: ["**/*.config.ts"],
      rules: { "import/no-default-export": "off" },
    },
  ],
})

export default baseConfig
