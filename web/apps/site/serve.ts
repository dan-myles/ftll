/*
 * Serves a production build with Bun: files from `dist/client`, held in
 * memory with gzip and Brotli copies made once at start, and every other
 * request through TanStack Start's handler in `dist/server/server.js`.
 * Hashed files under /assets/ cache for a year; the rest revalidate. Pages
 * the handler renders stream out gzipped when the browser accepts it.
 */
import { readdir } from "node:fs/promises"
import path from "node:path"
import { brotliCompressSync, gzipSync } from "node:zlib"

const root = new URL("dist/", import.meta.url).pathname
const client = path.join(root, "client")
const port = Number(process.env.PORT ?? 3400)

interface Asset {
  body: Uint8Array<ArrayBuffer>
  br?: Uint8Array<ArrayBuffer>
  gzip?: Uint8Array<ArrayBuffer>
  type: string
  immutable: boolean
}

interface Handler {
  fetch: (request: Request) => Promise<Response> | Response
}

const COMPRESSIBLE =
  /^(?:text\/|application\/(?:javascript|json|manifest\+json|xml)|image\/svg)/u

const read = async (file: string): Promise<[string, Asset]> => {
  const blob = Bun.file(file)
  const body = new Uint8Array(await blob.arrayBuffer())
  const asset: Asset = {
    body,
    immutable: file.startsWith(path.join(client, "assets")),
    type: blob.type,
  }
  if (COMPRESSIBLE.test(blob.type) && body.byteLength > 1024) {
    asset.br = brotliCompressSync(body)
    asset.gzip = gzipSync(body)
  }
  return [`/${path.relative(client, file)}`, asset]
}

const load = async () => {
  const entries = await readdir(client, {
    recursive: true,
    withFileTypes: true,
  })
  const files = entries
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
  return new Map(await Promise.all(files.map(read)))
}

const respond = (asset: Asset, accept: string) => {
  const headers = new Headers({
    "Cache-Control": asset.immutable
      ? "public, max-age=31536000, immutable"
      : "public, max-age=0, must-revalidate",
    "Content-Type": asset.type,
    Vary: "Accept-Encoding",
  })
  if (asset.br && accept.includes("br")) {
    headers.set("Content-Encoding", "br")
    return new Response(asset.br, { headers })
  }
  if (asset.gzip && accept.includes("gzip")) {
    headers.set("Content-Encoding", "gzip")
    return new Response(asset.gzip, { headers })
  }
  return new Response(asset.body, { headers })
}

/** The handler's response, gzipped on the way out when it is a page. */
const compress = (response: Response, accept: string) => {
  const type = response.headers.get("content-type") ?? ""
  if (!(
    response.body &&
    type.startsWith("text/html") &&
    accept.includes("gzip")
  )) {
    return response
  }
  const headers = new Headers(response.headers)
  headers.set("Content-Encoding", "gzip")
  headers.delete("Content-Length")
  headers.append("Vary", "Accept-Encoding")
  return new Response(
    response.body.pipeThrough(new CompressionStream("gzip")),
    {
      headers,
      status: response.status,
      statusText: response.statusText,
    },
  )
}

const isHandler = (value: unknown): value is Handler =>
  typeof value === "object" &&
  value !== null &&
  "fetch" in value &&
  typeof value.fetch === "function"

const assets = await load()
const entry: unknown = await import(path.join(root, "server/server.js"))
const handler =
  typeof entry === "object" && entry !== null && "default" in entry
    ? entry.default
    : undefined
if (!isHandler(handler)) {
  throw new Error("dist/server/server.js has no default fetch handler")
}

const server = Bun.serve({
  port,
  fetch: async (request) => {
    const accept = request.headers.get("accept-encoding") ?? ""
    const asset = assets.get(new URL(request.url).pathname)
    return asset
      ? respond(asset, accept)
      : compress(await handler.fetch(request), accept)
  },
})

console.log(`FTLL site on ${server.url}`)
