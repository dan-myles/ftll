# Web App

`apps/web` is the TanStack Start web application.
Stack: TanStack Start + TanStack Router + TanStack Query + WorkOS AuthKit + Polar + Tailwind CSS + Motion.

This file extends the root `AGENTS.md`.

## Available Commands

- `bun run dev`
- `bun run build`
- `bun run preview`
- `bun run typecheck`
- `bun run format`
- `bun run format:fix`
- `bun run lint`
- `bun run lint:fix`
- `bun run env:generate`
- `bun run clean`

## Scope

- This app consumes `@ftll/ui` for shared components and `@ftll/client` for the React SDK.
- Keep app-specific components in `src/components/`. If a component becomes reusable, move it to `@ftll/ui`.
- Do not add `"use client"` directives. TanStack Start does not need Next.js client/server component markers.

## Imports

- Use the `#web/*` alias for any import that traverses upward (parent directory or higher).
- Never use relative imports that traverse upward (`../` or `../../`). Use the `#web/*` alias instead.
- Prefer relative imports for siblings in the same directory and for a route's own `-components/` folder. A route file importing from its co-located `-components/` should use `./-components/X.tsx`; a `-components/` file importing a sibling in the same `-components/` folder should use `./X.tsx`. Do not write `#web/routes/.../foo.tsx` from inside that same folder.
- Use `.ts`/`.tsx` file extensions in all imports, alias or relative.
- Import shared UI from `@ftll/ui/components/*`, `@ftll/ui/hooks/*`, or `@ftll/ui/lib/*`.
- Import lucide icons from `@ftll/ui/components/icons`; do not import `lucide-react` directly in this app.
- Add custom app-used icons to `packages/ui/src/components/icons.tsx` as named exports.
- This app serves no HTTP endpoints. Every endpoint belongs in `services/argo`, which documents it in the OpenAPI document `@ftll/client` is generated from.
- Use `api` from `@ftll/client` with `useSuspenseQuery` and `useMutation` for application data: `useSuspenseQuery(api.billing.get())`. Do not hand-write query keys or query functions in the app, access raw clients, or call application APIs directly from components. A missing endpoint is added to the table in `packages/client/src/api.ts`. Import wire types and values such as `Tier` from `@ftll/client`, which generates them from the contract; never redeclare a contract type in the app.

## Environment Variables

- Follow `docs/ENVIRONMENT.md` for Varlock schemas, AWS Parameter Store ownership, stage rollout, deployment delivery, and removal.
- Keep all Web declarations, defaults and AWS sources in `apps/web/.env.schema`, without root or package imports or separate `.env.shared` / `.env.secrets` files. It generates Varlock's TypeScript types for `process.env` in `src/env.generated.d.ts`; never edit the generated file by hand.
- Regenerate with `bun run env:generate` after changing the schema, then read server values from `env` in `node:process`, inside server-only code such as a `createIsomorphicFn().server()` branch. Never read `import.meta.env`, which Vite fills at build time.
- Web reads its environment exactly as injected: schema defaults and derivations never reach it at runtime. The frontend stack delivers every value, fetching `@tag(aws)` keys from Parameter Store and binding the rest, so a new key needs one or the other.
- Mark client-safe values `@public` and secrets `@sensitive`; canonical public names do not need a Vite prefix.
- Keep schema descriptions and all related env documentation current.
- Tag every `awsParam()` key `@tag(aws)`; the frontend stack delivers those values and binds Web's public origin. Web's build and runtime never fetch secrets. The server entry configures AuthKit explicitly before handling requests. Use the canonical WorkOS web keys without SDK env aliases.
- Declare `APP_ORIGIN` in this app’s `.env.schema` as required, public, and dynamic. Infra supplies the Router's URL in cloud and under `alchemy dev`; there is no independent localhost fallback, and Vite has no proxy. The frontend stack binds the WorkOS callback from the same URL. Keep origin-dependent values `@dynamic` and browser API calls same-origin.
- Tracing is OpenTelemetry's: `src/lib/telemetry.ts` owns the server's SDK, which reads the standard `OTEL_*` variables itself, and `src/lib/browser.ts` the browser's, which exports through Argo's relay. Sentry reports errors only; keep its outgoing-request integrations and browser tracing off so OpenTelemetry alone propagates trace context, and link issues through `link` from `@ftll/telemetry/errors`. See [telemetry](../../docs/TELEMETRY.md).
- The browser reads its telemetry settings from the meta tags `src/lib/page.ts` renders, never from the build. Report errors through the router's `defaultOnCatch`; do not call Sentry from components. Give an important control `data-action="<name>"` so its clicks are traced by name; never record text a visitor typed.
- Do not reintroduce Varlock's Vite `resolved-env` injection. Web builds must succeed without runtime configuration; no credentials or deployed origins belong in the artifact.

## Structure

- `src/routes/` — TanStack Router file-based routes. Only `__root.tsx` and route groups sit at its root: `(marketing)/` holds the public pages and `(app)/` holds everything behind sign-in, gated by its `route.tsx` layout. Groups are pathless, so they organize files without changing URLs. Every route is a folder with an `index.tsx`, such as `(app)/dashboard/index.tsx`; do not add flat `name.tsx` route files.
- `-components/` (per-route) — Route-private components live in a `-components/` folder co-located with the route file that owns them. The folder must not be sub-grouped by route name (no `home/` or `dashboard/` subfolder, since the path already implies it). Sub-folders inside `-components/` are reserved for parent components that have private children — see the Components section for the tree-shaped layout rules. The two exceptions are `-components/hooks/` for hooks that are not data fetching and `-components/lib/` for plain helpers that only this route uses; keep them out of the route file, and hoist them to `src/hooks/` or `src/lib/` when a second route needs them.
- `src/components/providers/` — Third-party provider wrappers.
- `src/components/` — App-specific components.
- `src/hooks/` — App-specific hooks.
- `src/styles/` — `globals.css`, the app's Tailwind entry. Its `@source` globs are relative to the file.
- `src/lib/` — App-specific helpers that are shared across domains, as flat files: `api.ts` configures the client, `redirect.ts` holds the shared redirect-mutation callbacks, `plans.ts` holds each tier's name, display copy, and support level; prices come from `api.products.list()`. `motion.ts` holds the landing page's animation variants. Application data access belongs in `@ftll/client`, not here. Do not add sub-folders or `index.ts` barrels.

## Routes

Every route file has the same shape, so a reader knows where to look before opening it.

- Declare `Route = createFileRoute(...)({ ... })` first, with its options in this order and nothing else between them: `validateSearch` → `loaderDeps` → `loader` → `component`. Layout routes use `beforeLoad` and `head` in place of the loader; the root additionally declares `shellComponent`. Omit an option rather than writing an empty one.
- `validateSearch` is a `zod` object declared inline. Every search param is optional unless the page cannot render without it, as with `/checkout?tier=`.
- `loaderDeps` exists only when the loader reads a search param; it selects exactly the params the loader uses.
- `loader` awaits every entry the page renders from, through `context.queryClient.query({ ...entry, staleTime: "static" })`, and returns nothing the component reads; components read the same entries with `useSuspenseQuery`. A loader never calls a mutation.
- `component` is the page function, named for the page (`Dashboard`, `Billing`, `Checkout`) and defined directly below the route. It reads search params and queries, decides which `-components/` to compose, and returns one `<main>`. Anything longer than that composition is a `-components/` child.
- Pending, error, and not-found rendering come from the router defaults in `src/router.tsx` (`components/pending.tsx`, `components/error-screen.tsx`, `components/not-found.tsx`). Routes do not declare their own.
- No `useEffect`, no `useQuery`, no custom data hooks: see Data loading below.

## Components

The component tree always branches downward. An import is a parent-to-child edge. There are no upward edges (a child never imports its parent), no sideways edges (siblings in the same folder never import each other), and no cycles. This shape makes deletion safe — removing a component's folder removes its entire subtree, and nothing outside the subtree referenced it. It also makes ownership obvious — if you can see the folder, you can see everything that component is built from.

### Two component shapes

Every component is either a **leaf** or a **subtree root**.

- **Leaf** — a single `.tsx` file. No private child files. Trivially small private helper functions or components inside the same file are allowed only when they are not exported and are used solely by the file's main component (a Suspense fallback skeleton is the canonical case).
- **Subtree root** — a folder named in kebab-case after the exported component, containing `index.tsx` (the parent component implementation) plus its children. The folder name corresponds to the export: `tasks-section/index.tsx` exports `TasksSection`. Children are siblings of `index.tsx` — leaf children are `.tsx` files, children with their own children are sub-folders.

A leaf becomes a subtree root the moment it has multiple components — i.e. the parent plus one or more children that warrant their own files. Examples:

- `task-row.tsx` is a leaf with no private child files. It stays a single file.
- If `TaskRow` grows several sub-components (priority badge, subline, due-date pill, etc.), promote it to `task-row/index.tsx` plus the sub-components as siblings.
- A subtree-root child that itself acquires children becomes its own sub-folder inside the parent's folder. Nesting is unbounded — apply the same rule recursively.
- Once children disappear, collapse back to a leaf.

### Layout rules

- The page-level composition lives in the route's `index.tsx` itself, not in a separate `*-page.tsx` component. The route file declares `Route = createFileRoute(...)({ component: Page })` and the `Page` function (named simply `Home`, `Dashboard`, etc.) is defined right below. Sub-pieces of the page get extracted into `-components/`.
- Put route-private components in a `-components/` folder near the routes that own them.
- Put shared route-agnostic components in `src/components/`.
- One exported component per file. Private in-file helpers are limited to the narrow exception above.
- `index.tsx` IS the parent component implementation. It is not a barrel. Barrel files (any `index.ts` or `index.tsx` whose only purpose is to re-export from siblings) are forbidden everywhere.
- **No peer imports.** Child components in the same folder must not import each other. A subtree root's `index.tsx` may import its direct child files in that folder; other same-folder imports mean the dependency is in the wrong place and belongs inside the importing component's folder or hoisted up to a shared ancestor.
- **Imports follow the tree.** Parents import their direct children with relative paths (`./child.tsx` for a leaf child, `./child/index.tsx` for a subtree-root child). Cross-tree dependencies (api modules, hooks, ui primitives, types) use the `#web/*` or `@ftll/*` aliases.
- **No upward imports from a child.** A child never imports anything in its parent's folder or higher in the tree. Shared values are passed in as props or hoisted to a higher ancestor.

### Data loading

The root route's `beforeLoad` reads `api.account.get()` once and puts it in router context as `me`, which is `null` when nobody is signed in. Authenticated layouts and other server-owned route gates belong in `beforeLoad` and read `context.me`; do not fetch the account again. Argo owns provisioning and flag evaluation; WorkOS middleware supplies the token during SSR.

A route's `loader` awaits the data its page needs with `context.queryClient.query({ ...api.billing.get(), staleTime: "static" })`, and components read the same entry with `useSuspenseQuery(api.billing.get())`, so the data is in the server HTML and is never pending or undefined in a component. A load failure throws to the route's `errorComponent`, and a slow load shows the router's `defaultPendingComponent` (`components/pending.tsx`) with the router's default timing; do not declare per-route pending components or timing; do not write pending, error, or retry branches in pages or components. An expected absence, such as signed out or no purchase yet, is `null` from the client, not a failure. Reserve `useQuery` with `enabled` for data that is not needed to render the page.

`src/router.tsx` calls `configure(apiOptions())`, creates one `createApi()` query cache per router, puts its `queryClient` in router context and `QueryClientProvider`, and owns SSR hydration and cleanup. The client package owns request execution. Components pass entries such as `api.billing.get()`, `api.checkout.sessions.create()`, and `api.billingPortal.sessions.create()` to `useSuspenseQuery` and `useMutation`. Show failures with `messageOf(error)`, or branch on one with `isFailure(error, "<code>")`; never show `error.message`. Keep UI error messages and navigation in mutation callbacks. Do not recreate clients or endpoint schemas in routes.

### Hoisting (when reuse appears)

- When a private child gains a second consumer, move it up to the lowest folder that owns both consumers — this is the lowest common ancestor in the tree.
- If consumers cross routes, hoist out of `-components/` to `src/components/`.
- If consumers cross apps, hoist further to `@ftll/ui`.
- Hoist eagerly when reuse is real, but not speculatively — keep components private until a second consumer actually exists.

### Behavior and data

- Components own their queries and mutations instead of receiving callback props that only bridge to one the component could call itself. Pass data down and keep generic primitives as plain event emitters.
- Route-private components that need data read it with `useSuspenseQuery` on an entry the route's loader already awaited, or receive it as props.
- Do not write custom data-fetching hooks that wrap queries, such as a `useBilling` or `useConfirmation`. Call `useSuspenseQuery` and `useMutation` with `api` entries directly in the component that needs the data; per-use options such as `refetchInterval` are spread at the call site. Several components reading the same entry share one cached request.

## Styling

- Always use `cn` from `@ftll/ui/lib/utils` to combine class names — including conditional classes, ternaries, or any base + variant composition. Never build classNames with template literals (`` `... ${cond ? "a" : "b"}` ``), string concatenation, or bare ternaries that return full class strings.
- Pass shared base classes as the first argument and conditional/variant classes as later arguments so `tailwind-merge` (inside `cn`) can deduplicate conflicts deterministically.
- A static, unconditional className stays a plain string literal — `cn` is for combination, not decoration.
- Use Tailwind tokens (`text-sm`, `leading-6`, `tracking-tight`, `max-w-2xl`, `size-5`) instead of arbitrary pixel values. Arbitrary values are reserved for things without a token, such as a specific shadow.
- Write mobile-first: base classes describe the smallest viewport, and `sm:`, `md:`, `lg:` layer changes on top for larger ones. Never use `max-*:` variants to strip desktop styles back down.
- Reusable components expose variants through `cva` from `class-variance-authority`, exported alongside the component as `<name>Variants` with `VariantProps`, the way shadcn primitives in `@ftll/ui` do.

## Motion

- Animate with `motion` from `motion/react`, using the variants in `src/lib/motion.ts` instead of inline `initial`/`animate` values.
- A parent decides when its subtree plays by setting `initial="hidden"` and `animate="visible"` (or `whileInView="visible"` for content below the fold) with `variants={cascade}`; children only name a variant such as `rise` and inherit the label. Without such a parent the variants never apply, so shared components can carry them and still render still on signed-in pages.
- The landing page wraps itself in `MotionConfig reducedMotion="user"`, so visitors who ask for reduced motion get fades without movement.

## Forms

- Every form uses `react-hook-form` with `zodResolver` and the `Form*` primitives from `@ftll/ui/components/form`. No handwritten `useState` forms, even for a single field.
- Validation lives in a `zod` schema next to the form; reusable predicates come from `@ftll/lib`.
