import { isResolved, Resource } from "alchemy"
import * as Provider from "alchemy/Provider"
import { Effect, Layer, Option, Redacted, Schema } from "effect"

import { generated } from "#infra/env.generated.ts"

/*
 * Alchemy has no Expo provider, so this one declares EAS environment
 * variables through Expo's GraphQL API, the one `eas env:*` uses. EAS builds
 * read them from the environment their build profile names, so an account's
 * values reach the native app without anyone copying them. Each variable
 * here belongs to exactly one environment; one that EAS shares across several
 * was made by hand, and is refused rather than overwritten. Every stage of an
 * account writes the same values, so removing a stage retains them.
 */
const api = "https://api.expo.dev/graphql"

/** The EAS environments a build profile can name. */
export type Environment = "development" | "preview" | "production"

/**
 * Who may read a value: `PUBLIC` shows it anywhere, `SENSITIVE` masks it in
 * logs, and `SECRET` is readable only by builds, never by people or updates.
 */
export type Visibility = "PUBLIC" | "SENSITIVE" | "SECRET"

/** Any GraphQL answer: its errors, when it has some. */
const Answer = Schema.Struct({
  errors: Schema.optional(
    Schema.Array(Schema.Struct({ message: Schema.String })),
  ),
})

const Listed = Schema.Struct({
  data: Schema.Struct({
    app: Schema.Struct({
      byId: Schema.Struct({
        environmentVariables: Schema.Array(
          Schema.Struct({
            id: Schema.String,
            name: Schema.String,
            scope: Schema.String,
            environments: Schema.NullOr(Schema.Array(Schema.String)),
          }),
        ),
      }),
    }),
  }),
})

const Created = Schema.Struct({
  data: Schema.Struct({
    environmentVariable: Schema.Struct({
      createEnvironmentVariableForApp: Schema.Struct({ id: Schema.String }),
    }),
  }),
})

const list = `
  query List($appId: String!, $name: String!, $environment: EnvironmentVariableEnvironment) {
    app {
      byId(appId: $appId) {
        environmentVariables(filterNames: [$name], environment: $environment) {
          id
          name
          scope
          environments
        }
      }
    }
  }`

const create = `
  mutation Create($input: CreateEnvironmentVariableInput!, $appId: ID!) {
    environmentVariable {
      createEnvironmentVariableForApp(environmentVariableData: $input, appId: $appId) {
        id
      }
    }
  }`

const update = `
  mutation Update($input: UpdateEnvironmentVariableInput!) {
    environmentVariable {
      updateEnvironmentVariable(environmentVariableData: $input) {
        id
      }
    }
  }`

const remove = `
  mutation Delete($id: ID!) {
    environmentVariable {
      deleteEnvironmentVariable(id: $id) {
        id
      }
    }
  }`

export interface EnvironmentVariableProps {
  /** The EAS project, by its ID from `eas init`. */
  projectId: string
  /** The environment builds read it from. */
  environment: Environment
  name: string
  value: string | Redacted.Redacted<string>
  visibility: Visibility
}

export type EnvironmentVariable = Resource<
  "EAS.EnvironmentVariable",
  EnvironmentVariableProps,
  { id: string },
  never,
  Providers
>

/**
 * An EAS environment variable of one project and environment.
 *
 * @remarks
 * Retained by default, since every stage of an account writes the same one.
 */
export const EnvironmentVariable = Resource<EnvironmentVariable>(
  "EAS.EnvironmentVariable",
  { defaultRemovalPolicy: "retain" },
)

export class Providers extends Provider.ProviderCollection<Providers>()(
  "EAS",
) {}

const EnvironmentVariableProvider = () =>
  Provider.effect(
    EnvironmentVariable,
    Effect.gen(function* () {
      const env = yield* generated

      /** Run one GraphQL document; failures keep the token and values out. */
      const request = Effect.fn("eas.request")(function* (
        query: string,
        variables: Record<string, unknown>,
      ) {
        const token = yield* Option.match(env.EXPO_TOKEN, {
          onNone: () =>
            Effect.fail(new Error("EXPO_TOKEN is not set; EAS needs it.")),
          onSome: Effect.succeed,
        })
        const response = yield* Effect.tryPromise({
          try: (signal) =>
            fetch(api, {
              method: "POST",
              headers: {
                Authorization: `Bearer ${Redacted.value(token)}`,
                "Content-Type": "application/json",
              },
              body: JSON.stringify({ query, variables }),
              signal,
            }),
          catch: () => new Error("EAS API request failed; token withheld."),
        })
        const body = yield* Effect.tryPromise({
          try: (): Promise<unknown> => response.json(),
          catch: () => new Error("EAS returned invalid JSON."),
        })
        const { errors } = yield* Schema.decodeUnknownEffect(Answer)(body)
        if (!response.ok || errors?.length) {
          const messages = errors?.map((error) => error.message)
          return yield* Effect.fail(
            new Error(
              `EAS answered ${response.status}: ${messages?.join("; ") ?? "no details"}`,
            ),
          )
        }
        return body
      })

      /** The project's own variable with this name in this environment. */
      const find = Effect.fn("eas.variable.find")(function* (
        props: Pick<
          EnvironmentVariableProps,
          "projectId" | "name" | "environment"
        >,
      ) {
        const body = yield* Schema.decodeUnknownEffect(Listed)(
          yield* request(list, {
            appId: props.projectId,
            name: props.name,
            environment: props.environment,
          }),
        )
        const found = body.data.app.byId.environmentVariables.find(
          (variable) =>
            variable.name === props.name && variable.scope === "PROJECT",
        )
        if (found && found.environments?.length !== 1) {
          return yield* Effect.fail(
            new Error(
              `EAS variable ${props.name} belongs to several environments; give ${props.environment} its own.`,
            ),
          )
        }
        return found
      })

      return {
        stables: ["id"],
        diff: ({ news, output, olds }) =>
          Effect.succeed(
            isResolved(news) &&
              output &&
              (news.projectId !== olds?.projectId ||
                news.environment !== olds?.environment ||
                news.name !== olds?.name)
              ? ({ action: "replace" } as const)
              : undefined,
          ),
        read: Effect.fn(function* ({ olds }) {
          if (!olds) {
            return
          }
          const found = yield* find(olds)
          return found && { id: found.id }
        }),
        reconcile: Effect.fn(function* ({ news }) {
          const value = Redacted.isRedacted(news.value)
            ? Redacted.value(news.value)
            : news.value

          // Another stage of the account may already have created it.
          const existing = yield* find(news)
          if (existing) {
            yield* request(update, {
              input: { id: existing.id, value, visibility: news.visibility },
            })
            return { id: existing.id }
          }

          const body = yield* Schema.decodeUnknownEffect(Created)(
            yield* request(create, {
              appId: news.projectId,
              input: {
                name: news.name,
                value,
                visibility: news.visibility,
                environments: [news.environment],
                type: "STRING",
              },
            }),
          )
          return {
            id: body.data.environmentVariable.createEnvironmentVariableForApp
              .id,
          }
        }),
        delete: Effect.fn(function* ({ output }) {
          yield* request(remove, { id: output.id })
        }),
      }
    }),
  )

/** The EAS provider, authenticated with the deploy's `EXPO_TOKEN`. */
export const providers = () =>
  Layer.effect(Providers, Provider.collection([EnvironmentVariable])).pipe(
    Layer.provide(EnvironmentVariableProvider()),
  )
