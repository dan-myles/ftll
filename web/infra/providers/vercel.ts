import { AdoptPolicy, isResolved, Resource } from "alchemy"
import * as Provider from "alchemy/Provider"
import { Config, Data, Effect, Layer, Option, Redacted, Schema } from "effect"

/*
 * Vercel for Alchemy v2, which ships no Vercel provider (only Alchemy 0.x
 * had `alchemy/vercel`). Two resources over Vercel's REST API
 * (https://vercel.com/docs/rest-api): a Project and a Project Domain. Both
 * act on the account `VERCEL_TOKEN` belongs to, with no team id, so they
 * reach the personal (Hobby) account only. A project or domain that already
 * exists and isn't in this stage's state reads as Unowned, so Alchemy leaves
 * it alone unless the operator passes `--adopt`.
 */

const TIMEOUT_MS = 30_000

const Unexpected = Data.TaggedError("Vercel.Unexpected")<{
  message: string
}>

/**
 * One authenticated call: `None` for a 404, the parsed body otherwise
 * (`null` for an empty one).
 */
const request = Effect.fn("vercel.request")(function* (
  path: string,
  init?: RequestInit,
) {
  const token = yield* Config.Redacted("VERCEL_TOKEN").pipe(
    Effect.mapError(
      () => new Unexpected({ message: "VERCEL_TOKEN is not set." }),
    ),
  )
  const headers = new Headers(init?.headers)
  headers.set("Authorization", `Bearer ${Redacted.value(token)}`)
  headers.set("Content-Type", "application/json")
  const method = init?.method ?? "GET"
  // Tests point this at a local stand-in; nothing else sets it.
  const api = yield* Config.String("VERCEL_API_URL").pipe(
    Config.withDefault("https://api.vercel.com"),
  )
  const response = yield* Effect.tryPromise({
    try: async (signal) =>
      await fetch(`${api}${path}`, {
        ...init,
        headers,
        redirect: "manual",
        signal: AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT_MS)]),
      }),
    catch: () =>
      new Unexpected({
        message: `Vercel ${method} ${path} failed to send; token withheld.`,
      }),
  })
  if (response.status === 404) {
    return Option.none<unknown>()
  }
  if (!response.ok) {
    // Vercel's error bodies carry a code and a message, never the token.
    const detail = yield* Effect.tryPromise({
      try: async () => await response.text(),
      catch: () => new Unexpected({ message: "unreadable body" }),
    }).pipe(Effect.orElseSucceed(() => ""))
    return yield* Effect.fail(
      new Unexpected({
        message: `Vercel ${method} ${path} failed with ${response.status}: ${detail.slice(0, 500)}`,
      }),
    )
  }
  if (response.status === 204) {
    return Option.some<unknown>(null)
  }
  const body = yield* Effect.tryPromise({
    try: async (): Promise<unknown> => await response.json(),
    catch: () =>
      new Unexpected({ message: `Vercel returned invalid JSON for ${path}.` }),
  })
  return Option.some(body)
})

/** Decodes a found body, keeping `None` for a 404. */
const found = <A, I>(schema: Schema.Codec<A, I>) =>
  Effect.fn("vercel.decode")(function* (body: Option.Option<unknown>) {
    if (Option.isNone(body)) {
      return Option.none<A>()
    }
    return Option.some(yield* Schema.decodeUnknownEffect(schema)(body.value))
  })

export class Providers extends Provider.ProviderCollection<Providers>()(
  "Vercel",
) {}

// ── Project ────────────────────────────────────────────────────────────────

const FoundProject = Schema.Struct({
  id: Schema.String,
  name: Schema.String,
  accountId: Schema.String,
})

interface ProjectProps {
  /** The project's name; changing it replaces the project. */
  name: string
}

export type Project = Resource<
  "Vercel.Project",
  ProjectProps,
  {
    /** `prj_…`, what `VERCEL_PROJECT_ID` names. */
    id: string
    name: string
    /** The owning account, what `VERCEL_ORG_ID` names. */
    accountId: string
  },
  never,
  Providers
>

export const Project = Resource<Project>("Vercel.Project")

const findProject = Effect.fn("vercel.project.find")(function* (
  idOrName: string,
) {
  const body = yield* request(`/v9/projects/${encodeURIComponent(idOrName)}`)
  return yield* found(FoundProject)(body)
})

const projectAttrs = ({ id, name, accountId }: typeof FoundProject.Type) => ({
  id,
  name,
  accountId,
})

const ProjectProvider = () =>
  Provider.succeed(Project, {
    stables: ["id", "accountId"],
    diff: ({ news, olds }) =>
      Effect.succeed(
        isResolved(news) && news.name !== olds.name
          ? ({ action: "replace" } as const)
          : undefined,
      ),
    read: Effect.fn(function* ({ olds, output }) {
      const project = yield* findProject(output?.id ?? olds.name)
      // Without state, a project of this name is someone else's until adopted.
      return Option.getOrUndefined(
        Option.map(project, (live) =>
          output ? projectAttrs(live) : AdoptPolicy.Unowned(projectAttrs(live)),
        ),
      )
    }),
    reconcile: Effect.fn(function* ({ news, output }) {
      const existing = yield* findProject(output?.id ?? news.name)
      if (Option.isSome(existing)) {
        return projectAttrs(existing.value)
      }
      // `framework: null`: the deploy uploads a prebuilt Build Output, so
      // Vercel never runs a framework build for this project.
      const created = yield* found(FoundProject)(
        yield* request("/v11/projects", {
          method: "POST",
          body: JSON.stringify({ name: news.name, framework: null }),
        }),
      )
      if (Option.isNone(created)) {
        return yield* Effect.fail(
          new Unexpected({ message: `Vercel did not create ${news.name}.` }),
        )
      }
      return projectAttrs(created.value)
    }),
    delete: Effect.fn(function* ({ output }) {
      yield* request(`/v9/projects/${encodeURIComponent(output.id)}`, {
        method: "DELETE",
      })
    }),
  })

// ── Project domain ─────────────────────────────────────────────────────────

const FoundDomain = Schema.Struct({
  name: Schema.String,
  projectId: Schema.String,
  verified: Schema.Boolean,
  redirect: Schema.optional(Schema.NullOr(Schema.String)),
  verification: Schema.optional(
    Schema.Array(
      Schema.Struct({
        type: Schema.String,
        domain: Schema.String,
        value: Schema.String,
      }),
    ),
  ),
})

const DomainConfig = Schema.Struct({
  misconfigured: Schema.Boolean,
  recommendedIPv4: Schema.Array(
    Schema.Struct({ rank: Schema.Number, value: Schema.Array(Schema.String) }),
  ),
  recommendedCNAME: Schema.Array(
    Schema.Struct({ rank: Schema.Number, value: Schema.String }),
  ),
})

interface ProjectDomainProps {
  /** The project's id or name. Changing it replaces the domain. */
  projectId: string
  /** The hostname. Changing it replaces the domain. */
  name: string
  /** Redirect every request to this hostname (308) instead of serving the site. */
  redirect?: string
}

interface Challenge {
  type: string
  domain: string
  value: string
}

export type ProjectDomain = Resource<
  "Vercel.ProjectDomain",
  ProjectDomainProps,
  {
    name: string
    projectId: string
    verified: boolean
    /** TXT challenges Vercel wants before it serves an unverified domain. */
    verification: Challenge[]
    /** Whether DNS doesn't reach Vercel yet, so no certificate can issue. */
    misconfigured: boolean
    /** The project's own A record value for an apex, rank 1. */
    recommendedA: string | undefined
    /** The project's own CNAME target for a subdomain, rank 1, no trailing dot. */
    recommendedCname: string | undefined
  },
  never,
  Providers
>

export const ProjectDomain = Resource<ProjectDomain>("Vercel.ProjectDomain")

const domainPath = (projectId: string, name: string) =>
  `/projects/${encodeURIComponent(projectId)}/domains/${encodeURIComponent(name)}`

const preferred = <T extends { rank: number }>(list: readonly T[]) =>
  list.find((entry) => entry.rank === 1) ?? list[0]

const describe = Effect.fn("vercel.domain.describe")(function* (
  projectId: string,
  name: string,
) {
  const domain = yield* found(FoundDomain)(
    yield* request(`/v9${domainPath(projectId, name)}`),
  )
  if (Option.isNone(domain)) {
    return Option.none()
  }
  const config = yield* found(DomainConfig)(
    yield* request(
      `/v6/domains/${encodeURIComponent(name)}/config?projectIdOrName=${encodeURIComponent(projectId)}`,
    ),
  )
  const live = domain.value
  return Option.some({
    redirect: live.redirect ?? null,
    attrs: {
      name: live.name,
      projectId: live.projectId,
      verified: live.verified,
      verification: (live.verification ?? []).map(
        ({ type, domain: host, value }) => ({ type, domain: host, value }),
      ),
      misconfigured: Option.match(config, {
        onNone: () => true,
        onSome: (known) => known.misconfigured,
      }),
      recommendedA: Option.getOrUndefined(
        Option.flatMap(config, (known) =>
          Option.fromNullishOr(preferred(known.recommendedIPv4)?.value[0]),
        ),
      ),
      recommendedCname: Option.getOrUndefined(
        Option.flatMap(config, (known) =>
          Option.fromNullishOr(
            preferred(known.recommendedCNAME)?.value.replace(/\.$/u, ""),
          ),
        ),
      ),
    },
  })
})

const ProjectDomainProvider = () =>
  Provider.succeed(ProjectDomain, {
    stables: ["name", "projectId"],
    diff: ({ news, olds }) =>
      Effect.succeed(
        isResolved(news) &&
          (news.name !== olds.name || news.projectId !== olds.projectId)
          ? ({ action: "replace" } as const)
          : undefined,
      ),
    read: Effect.fn(function* ({ olds, output }) {
      const described = yield* describe(
        output?.projectId ?? olds.projectId,
        output?.name ?? olds.name,
      )
      return Option.getOrUndefined(
        Option.map(described, ({ attrs }) =>
          output ? attrs : AdoptPolicy.Unowned(attrs),
        ),
      )
    }),
    reconcile: Effect.fn(function* ({ news }) {
      const redirect = news.redirect ?? null
      const existing = yield* describe(news.projectId, news.name)
      if (Option.isNone(existing)) {
        yield* request(
          `/v10/projects/${encodeURIComponent(news.projectId)}/domains`,
          {
            method: "POST",
            body: JSON.stringify({
              name: news.name,
              ...(redirect !== null && { redirect, redirectStatusCode: 308 }),
            }),
          },
        )
      } else if (existing.value.redirect !== redirect) {
        yield* request(`/v9${domainPath(news.projectId, news.name)}`, {
          method: "PATCH",
          body: JSON.stringify({
            redirect,
            redirectStatusCode: redirect === null ? null : 308,
          }),
        })
      }
      const now = yield* describe(news.projectId, news.name)
      if (Option.isNone(now)) {
        return yield* Effect.fail(
          new Unexpected({
            message: `Vercel did not add ${news.name} to project ${news.projectId}.`,
          }),
        )
      }
      return now.value.attrs
    }),
    delete: Effect.fn(function* ({ output }) {
      yield* request(`/v9${domainPath(output.projectId, output.name)}`, {
        method: "DELETE",
      })
    }),
  })

export const providers = () =>
  Layer.effect(Providers, Provider.collection([Project, ProjectDomain])).pipe(
    Layer.provide(Layer.mergeAll(ProjectProvider(), ProjectDomainProvider())),
  )
