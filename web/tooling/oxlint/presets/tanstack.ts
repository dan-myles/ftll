import { defineConfig } from "oxlint"
import tanstack from "ultracite/oxlint/tanstack"

import baseConfig from "#oxlint/react.ts"

/** The React preset plus TanStack Router and Start's rules. */
export default defineConfig({
  extends: [baseConfig, tanstack],
  ignorePatterns: baseConfig.ignorePatterns,
  rules: {
    // The router catches `throw redirect()` and `throw notFound()`, which
    // aren't errors, and only a throw narrows the code after it.
    "typescript/only-throw-error": [
      "error",
      {
        allow: [
          {
            from: "package",
            name: ["Redirect", "NotFoundError"],
            package: "@tanstack/router-core",
          },
        ],
      },
    ],
  },
})
