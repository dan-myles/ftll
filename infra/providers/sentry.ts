import { isResolved, Resource } from "alchemy"
import * as Provider from "alchemy/Provider"
import { Effect, Layer, Redacted, Schema } from "effect"

import { generated } from "#infra/env.generated.ts"

/*
 * Alchemy has no Sentry provider, so this one declares Sentry projects through
 * Sentry's REST API. Only projects are managed: alert rules belong to Sentry
 * and Polylane, which adds its action to every issue alert, so Alchemy would
 * overwrite them. Every stage shares one project per service and separates its
 * issues by environment, so a project is found by slug before one is created,
 * and removing a stage retains it.
 */
const api = "https://sentry.io/api/0"

const Found = Schema.Struct({
  id: Schema.String,
  slug: Schema.String,
  platform: Schema.NullOr(Schema.String),
})

const Keys = Schema.Array(
  Schema.Struct({
    isActive: Schema.Boolean,
    dsn: Schema.Struct({ public: Schema.String }),
  }),
)

export interface ProjectProps {
  /** The project's slug, also its name. Changing it creates a new project. */
  slug: string
  /** Sentry's platform identifier, such as `rust` or `javascript-react`. */
  platform: string
}

export type Project = Resource<
  "Sentry.Project",
  ProjectProps,
  {
    id: string
    slug: string
    /** The public DSN SDKs report to. It is not a secret. */
    dsn: string
  },
  never,
  Providers
>

/**
 * A Sentry project in `SENTRY_ORG`, owned by `SENTRY_TEAM`, with its DSN.
 *
 * @remarks
 * Projects are retained by default: an issue history outlives any one stage.
 * Pipe `RemovalPolicy.destroy()` onto a declaration to delete its project
 * with it.
 */
export const Project = Resource<Project>("Sentry.Project", {
  defaultRemovalPolicy: "retain",
})

export class Providers extends Provider.ProviderCollection<Providers>()(
  "Sentry",
) {}

const ProjectProvider = () =>
  Provider.effect(
    Project,
    Effect.gen(function* () {
      const env = yield* generated
      const org = encodeURIComponent(env.SENTRY_ORG)

      /** Call Sentry's API; failures keep the token and response bodies out. */
      const request = Effect.fn("sentry.request")(function* (
        path: string,
        init?: RequestInit,
      ) {
        const response = yield* Effect.tryPromise({
          try: (signal) =>
            fetch(`${api}${path}`, {
              ...init,
              headers: {
                ...init?.headers,
                Authorization: `Bearer ${Redacted.value(env.SENTRY_AUTH_TOKEN)}`,
                "Content-Type": "application/json",
              },
              redirect: "manual",
              signal,
            }),
          catch: () => new Error("Sentry API request failed; token withheld."),
        })

        // A renamed project leaves a redirect behind its old slug; that slug
        // no longer names a project, and a new one may claim it.
        if (
          response.status === 404 ||
          (response.status >= 300 && response.status < 400)
        ) {
          return
        }
        if (!response.ok) {
          return yield* Effect.fail(
            new Error(
              `Sentry ${init?.method ?? "GET"} ${path} failed with status ${response.status}.`,
            ),
          )
        }
        if (response.status === 204) {
          return null
        }
        return yield* Effect.tryPromise({
          try: (): Promise<unknown> => response.json(),
          catch: () => new Error(`Sentry returned invalid JSON for ${path}.`),
        })
      })

      /** The project and its DSN, or `undefined` when no such project exists. */
      const find = Effect.fn("sentry.project.find")(function* (slug: string) {
        const path = `/projects/${org}/${encodeURIComponent(slug)}/`
        const body = yield* request(path)
        if (body === undefined) {
          return
        }
        const found = yield* Schema.decodeUnknownEffect(Found)(body)

        const keys = yield* Schema.decodeUnknownEffect(Keys)(
          yield* request(`${path}keys/`),
        )
        const key = keys.find((candidate) => candidate.isActive)
        if (!key) {
          return yield* Effect.fail(
            new Error(`Sentry project "${slug}" has no active client key.`),
          )
        }
        return {
          id: found.id,
          slug: found.slug,
          platform: found.platform,
          dsn: key.dsn.public,
        }
      })

      return {
        stables: ["id", "slug"],
        diff: ({ news, output }) =>
          Effect.succeed(
            isResolved(news) && output && news.slug !== output.slug
              ? ({ action: "replace" } as const)
              : undefined,
          ),
        read: Effect.fn(function* ({ olds, output }) {
          const slug = output?.slug ?? olds?.slug
          if (!slug) {
            return
          }
          const found = yield* find(slug)
          return found && { id: found.id, slug: found.slug, dsn: found.dsn }
        }),
        reconcile: Effect.fn(function* ({ news }) {
          const path = `/projects/${org}/${encodeURIComponent(news.slug)}/`

          // Another stage may already have created the shared project.
          const existing = yield* find(news.slug)
          if (!existing) {
            const team = encodeURIComponent(env.SENTRY_TEAM)
            yield* request(`/teams/${org}/${team}/projects/`, {
              method: "POST",
              body: JSON.stringify({
                name: news.slug,
                slug: news.slug,
                platform: news.platform,
              }),
            })
          }
          if (existing && existing.platform !== news.platform) {
            yield* request(path, {
              method: "PUT",
              body: JSON.stringify({ platform: news.platform }),
            })
          }

          const project = yield* find(news.slug)
          if (!project) {
            return yield* Effect.fail(
              new Error(`Sentry did not create project "${news.slug}".`),
            )
          }
          return { id: project.id, slug: project.slug, dsn: project.dsn }
        }),
        delete: Effect.fn(function* ({ output }) {
          yield* request(
            `/projects/${org}/${encodeURIComponent(output.slug)}/`,
            {
              method: "DELETE",
            },
          )
        }),
      }
    }),
  )

/** The Sentry provider, authenticated with the deploy's `SENTRY_*` inputs. */
export const providers = () =>
  Layer.effect(Providers, Provider.collection([Project])).pipe(
    Layer.provide(ProjectProvider()),
  )
