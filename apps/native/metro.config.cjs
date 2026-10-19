const { getSentryExpoConfig } = require("@sentry/react-native/metro")
const {
  withVarlockMetroConfig,
} = require("@varlock/expo-integration/metro-config")
const { withUniwindConfig } = require("uniwind/metro")

/*
 * Sentry's Expo config is Expo's default plus debug ids, which match each
 * bundle to the source map its build uploads. Varlock loads `.env.schema` and
 * inlines its public values; Uniwind compiles the Tailwind entry, and must
 * wrap outermost. Expo works out a monorepo's watch folders and module paths
 * itself.
 */
module.exports = withUniwindConfig(
  withVarlockMetroConfig(getSentryExpoConfig(__dirname)),
  {
    cssEntryFile: "./src/styles/globals.css",
    dtsFile: "./src/types/uniwind-types.d.ts",
  },
)
