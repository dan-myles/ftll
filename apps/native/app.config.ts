import type { ExpoConfig } from "expo/config"

import "varlock/auto-load"

import { ENV } from "./src/env.generated.ts"

/*
 * One config, three apps. APP_VARIANT picks which, so a development build, a
 * pull request's preview and the store app install side by side, each with
 * its own name, bundle ID and URL scheme. WorkOS allows each scheme's
 * `auth/callback` and `auth/signed-out` in the environment that variant
 * signs in to.
 */
const variants = {
  development: {
    id: "com.ftll.native.dev",
    name: "FTLL Dev",
    scheme: "ftll-dev",
  },
  preview: {
    id: "com.ftll.native.preview",
    name: "FTLL Preview",
    scheme: "ftll-preview",
  },
  production: { id: "com.ftll.native", name: "FTLL", scheme: "ftll" },
}
const { name, id, scheme } = variants[ENV.APP_VARIANT]

export default function config(): ExpoConfig {
  return {
    android: {
      adaptiveIcon: {
        backgroundColor: "#F4F7F6",
        foregroundImage: "./assets/adaptive-icon.png",
      },
      package: id,
    },
    experiments: {
      reactCompiler: true,
      typedRoutes: true,
    },
    extra: ENV.EAS_PROJECT_ID ? { eas: { projectId: ENV.EAS_PROJECT_ID } } : {},
    icon: "./assets/icon.png",
    ios: {
      bundleIdentifier: id,
      supportsTablet: false,
    },
    name,
    orientation: "portrait",
    plugins: [
      // Uploads source maps from release builds. Sentry's tools read
      // SENTRY_ORG, SENTRY_PROJECT, and SENTRY_AUTH_TOKEN from the build's
      // environment, which the frontend stack writes to EAS.
      "@sentry/react-native/expo",
      "expo-router",
      "expo-secure-store",
      "expo-web-browser",
      [
        "expo-splash-screen",
        {
          backgroundColor: "#F4F7F6",
          image: "./assets/splash-icon.png",
          imageWidth: 160,
        },
      ],
    ],
    // Builds whose native code matches share a runtime, so EAS reuses them.
    runtimeVersion: { policy: "fingerprint" },
    scheme,
    slug: "ftll-native",
    userInterfaceStyle: "automatic",
    version: "1.0.0",
  }
}
