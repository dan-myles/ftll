import { defineConfig } from "@hey-api/openapi-ts"
import { fileURLToPath } from "node:url"

/*
 * hey-api turns Argo's OpenAPI document into this package's SDK: one typed
 * function per operation over a bundled fetch client, with no runtime
 * dependency. Argo generates the document from its routes and commits it;
 * Turborepo runs `argo#generate` before this. It is read by path because Argo
 * is a Cargo crate, not a package this one can depend on. Browser redirects
 * (`auth`) and provider deliveries (`webhooks`) are served by Argo but never
 * called from a client, so they are left out.
 */
export default defineConfig({
  input: fileURLToPath(
    new URL("../../services/argo/openapi.json", import.meta.url),
  ),
  output: { path: "src/generated", importFileExtension: ".ts" },
  parser: { filters: { tags: { exclude: ["auth", "webhooks"] } } },
  plugins: [
    { name: "@hey-api/typescript", enums: "javascript" },
    "@hey-api/sdk",
    { name: "@hey-api/client-fetch", throwOnError: true },
  ],
})
