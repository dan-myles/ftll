import { defineConfig } from "oxlint"

import baseConfig from "@ftll/oxlint-config/react"

export default defineConfig({
  extends: [baseConfig],
  ignorePatterns: [
    ...(baseConfig.ignorePatterns ?? []),
    "/.expo/",
    "/android/",
    "/ios/",
    "/expo-env.d.ts",
    "/src/types/uniwind-types.d.ts",
  ],
  overrides: [
    {
      // Read configuration through the schema's `ENV`, whose static reads
      // Metro inlines; `process.env` is empty in the app.
      files: ["src/**/*.{ts,tsx}"],
      rules: {
        "node/no-process-env": "error",
      },
    },
    {
      // Expo Router loads each route and the app config by its default export.
      files: ["src/app/**/*.tsx", "app.config.ts"],
      rules: {
        "import/no-default-export": "off",
      },
    },
  ],
})
