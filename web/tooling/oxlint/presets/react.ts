import { defineConfig } from "oxlint"
import react from "ultracite/oxlint/react"

import baseConfig from "#oxlint/base.ts"

const EFFECTS =
  "Derive during render, act in the event handler, subscribe with useSyncExternalStore, or start and stop an external system from a ref callback that returns its cleanup."

/**
 * Restricted React imports.
 *
 * @remarks
 * A config that sets its own `eslint/no-restricted-imports` replaces these
 * options rather than merging with them, so it spreads `restricted` into its
 * paths.
 */
export const restricted = [
  {
    importNames: ["useEffect", "useLayoutEffect", "useInsertionEffect"],
    message: EFFECTS,
    name: "react",
  },
]

/** The same hooks read through React's namespace, as in `React.useEffect`. */
const namespaced = ["useEffect", "useLayoutEffect", "useInsertionEffect"].map(
  (property) => ({ message: EFFECTS, object: "React", property }),
)

export default defineConfig({
  extends: [baseConfig, react],
  ignorePatterns: baseConfig.ignorePatterns,
  rules: {
    "react/no-array-index-key": "error",
    "eslint/no-restricted-imports": ["error", { paths: restricted }],
    "eslint/no-restricted-properties": ["error", ...namespaced],
    // Component declarations and hook expressions are both idiomatic here.
    "eslint/func-style": "off",
    // Parent components can call function declarations defined below them.
    "eslint/no-use-before-define": ["error", { functions: false }],
    "react/function-component-definition": [
      "error",
      { namedComponents: "function-declaration" },
    ],
  },
})
