/*
 * What this infrastructure deploys, in one place. Nothing here is secret:
 * tokens arrive through Alchemy's secrets (`web/infra/.env`, never
 * committed) or the environment.
 */

/** The landing page's Vercel project on the production stage. */
export const PROJECT = "ftll-site"

/** The canonical origin's host; www redirects here. */
export const APEX = "ftll.io"

/** The second name, redirected to {@link APEX} with a permanent 308. */
export const WWW = `www.${APEX}`

/**
 * The site's folder, relative to `web/infra`, where Alchemy runs. The deploy
 * builds it there and uploads its `.vercel/output`.
 */
export const SITE_DIR = "../apps/site"

/** The Nitro preset that writes Vercel's Build Output API. */
export const PRESET = "vercel"
