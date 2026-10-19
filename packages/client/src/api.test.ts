import { describe, expect, test } from "bun:test"

import { api } from "./api.ts"

/*
 * Keys are inlined in `api.ts`, so nothing stops a mutation from invalidating
 * a key that no query uses. That typo fails silently: the cache just never
 * refreshes. Walk the table and require every invalidated key to be a prefix of
 * some query's key.
 */

interface Options {
  readonly queryKey?: readonly unknown[]
  readonly meta?: { readonly invalidates?: readonly (readonly unknown[])[] }
}

const entries = (node: unknown, path: string): [string, Options][] => {
  if (typeof node === "function") {
    // Entries that take an id are called with a placeholder; only the key shape matters.
    return [[path, (node as (id: string) => Options)("id")]]
  }

  return Object.entries(node as Record<string, unknown>).flatMap(
    ([name, child]) => entries(child, path ? `${path}.${name}` : name),
  )
}

const table = entries(api, "")
const queries = table.flatMap(([, options]) =>
  options.queryKey ? [options.queryKey] : [],
)

describe("api", () => {
  test("every query key is unique", () => {
    const seen = queries.map((key) => JSON.stringify(key))
    expect(new Set(seen).size).toBe(seen.length)
  })

  test("every invalidated key matches a query", () => {
    const stale = table.flatMap(([path, options]) =>
      (options.meta?.invalidates ?? []).map((key) => ({ path, key })),
    )
    for (const { path, key } of stale) {
      const matched = queries.some((query) =>
        key.every((segment, index) => query[index] === segment),
      )
      expect({ path, key, matched }).toEqual({ path, key, matched: true })
    }
  })
})
