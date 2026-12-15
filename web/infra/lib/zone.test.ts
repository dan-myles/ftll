import type { ZoneRecord } from "#infra/lib/zone.ts"

import { expect, test } from "bun:test"

import { foreignAddresses } from "#infra/lib/zone.ts"

const record = (name: string, type: string, comment?: string): ZoneRecord => ({
  id: `${type}-${name}`,
  name,
  type,
  content: "203.0.113.7",
  ttl: 1,
  comment: comment ?? null,
})

test("the domain stack's guard stops only on address records at the two names it manages", () => {
  const zone = [
    // The old hosting's apex record: blocks the cutover until released.
    record("ftll.io", "A"),
    record("www.ftll.io", "CNAME", "pointed at the old CDN"),
    // Records the stack created itself carry Alchemy's comment.
    record("ftll.io", "AAAA", "Managed by Alchemy (ftll-domain/ApexA)"),
    // Never the stack's business: mail, verification, other names.
    record("ftll.io", "MX"),
    record("ftll.io", "TXT"),
    record("docs.ftll.io", "CNAME"),
  ]
  expect(foreignAddresses(zone).map(({ id }) => id)).toEqual([
    "A-ftll.io",
    "CNAME-www.ftll.io",
  ])
})
