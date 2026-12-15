import * as Cloudflare from "@alchemy.run/cloudflare"
import { Secrets, Stack } from "alchemy"
import { map } from "alchemy/Output"
import { Config, Effect, Layer } from "effect"

import { name } from "#infra/domain/stack.ts"
import { APEX, PROJECT, WWW } from "#infra/lib/config.ts"
import { deployment } from "#infra/lib/stage.ts"
import { state } from "#infra/lib/state.ts"
import { foreignAddresses, listRecords } from "#infra/lib/zone.ts"
import * as Vercel from "#infra/providers/vercel.ts"

/*
 * The cutover: adds ftll.io (canonical) and www.ftll.io (308 to the apex)
 * to the production project, and points the zone's apex A record and www
 * CNAME at the values Vercel recommends for that project, DNS only (not
 * proxied). Run it only after `deploy:prod` succeeded (Vercel refuses a
 * domain on a project without a production deployment) and the cutover was
 * approved (docs/web/DEPLOY.md, "Cutover").
 *
 * It creates two records and touches no other: before planning it lists the
 * zone and stops if ftll.io or www.ftll.io has an A, AAAA or CNAME that
 * Alchemy didn't create. Removing such a record is the cutover's one manual,
 * recorded step (`bun run dns:release`).
 */

const required = (what: string) => (value: string | undefined) => {
  if (value === undefined || value === "") {
    throw new Error(
      `Vercel recommended no ${what}; check the project's domains.`,
    )
  }
  return value
}

export default Stack(
  name,
  {
    providers: Layer.mergeAll(Vercel.providers(), Cloudflare.providers()),
    state,
    secrets: Secrets.DotEnv(),
  },
  Effect.gen(function* () {
    const { stage, kind } = yield* deployment()
    if (kind !== "prod") {
      return yield* Effect.die(
        new Error(
          `The domain stack is production's alone; ${stage} can't deploy it.`,
        ),
      )
    }

    const foreign = foreignAddresses(yield* listRecords().pipe(Effect.orDie))
    if (foreign.length > 0) {
      const found = foreign
        .map(
          (record) =>
            `  ${record.id}  ${record.type} ${record.name} -> ${record.content}`,
        )
        .join("\n")
      return yield* Effect.die(
        new Error(
          `These records would conflict with the site's and Alchemy didn't create them:\n${found}\nFollow docs/web/DEPLOY.md, "Cutover": export the zone, then release each one.`,
        ),
      )
    }

    const zoneId = yield* Config.String("CLOUDFLARE_ZONE_ID")

    const apex = yield* Vercel.ProjectDomain("Apex", {
      projectId: PROJECT,
      name: APEX,
    })
    const www = yield* Vercel.ProjectDomain("Www", {
      projectId: PROJECT,
      name: WWW,
      // The apex's output, not the constant: Vercel needs the apex on the
      // project before a domain may redirect to it.
      redirect: apex.name,
    })

    yield* Cloudflare.DNS.Record("ApexA", {
      zoneId,
      name: APEX,
      type: "A",
      content: map(apex.recommendedA, required(`A record for ${APEX}`)),
      proxied: false,
    })
    yield* Cloudflare.DNS.Record("WwwCname", {
      zoneId,
      name: WWW,
      type: "CNAME",
      content: map(www.recommendedCname, required(`CNAME for ${WWW}`)),
      proxied: false,
    })

    return {
      url: `https://${APEX}`,
      verified: { apex: apex.verified, www: www.verified },
      verification: { apex: apex.verification, www: www.verification },
    }
  }),
)
