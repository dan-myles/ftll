import type { Configuration } from "electron-builder"

/*
 * Packages the built app (`out/`) for the current platform into `dist/`.
 * The bundles already contain every dependency, so no node_modules ship.
 * Builds are unsigned until the app has signing identities.
 */
const config: Configuration = {
  appId: "dev.ftll.desktop",
  productName: "FTLL",
  executableName: "ftll",
  directories: { output: "dist" },
  files: ["out/**", "package.json"],
  // Nothing native ships, so there is nothing to rebuild for Electron.
  npmRebuild: false,
  mac: { category: "public.app-category.productivity", target: "dmg" },
  linux: { category: "Network;Email", target: "AppImage" },
  win: { target: "nsis" },
}

export default config
