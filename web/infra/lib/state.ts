import { localState } from "alchemy"

/**
 * Alchemy's state lives on the operator's machine, in `web/infra/.alchemy/`
 * (gitignored). FTLL has no AWS account for Crabstock's S3 store, and the
 * Cloudflare store needs Workers and Secrets Store rights the DNS token
 * deliberately lacks. Losing it is recoverable: every resource here is found
 * again by name and adopted with `--adopt` (docs/web/DEPLOY.md, "State").
 */
export const state = localState()
