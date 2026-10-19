import { Stack } from "alchemy"

/** A dataset's name and its OTLP/HTTP endpoint. */
interface Dataset {
  dataset: string
  endpoint: string
}

/** The backend stack's name, which keys its state and persisted outputs. */
export const name = "ftll-backend"

/**
 * Persisted outputs the frontend reads at the same stage: Argo's API URL, and
 * the traces and logs datasets Web exports to with a token of its own.
 */
export class Backend extends Stack<
  Backend,
  { api: string; traces: Dataset; logs: Dataset }
>()(name) {}

/**
 * The local port Argo answers on under `alchemy dev` at this stage.
 *
 * @remarks
 * Each stage hashes to its own port from 9000 to 9499, below the Routers'
 * 9500 upward, so worktrees run side by side. The same stage always gets the
 * same port, so its persisted `api` output stays valid across dev runs.
 */
export const port = (stage: string) =>
  9000 +
  [...stage].reduce(
    (hash, char) => (hash * 31 + (char.codePointAt(0) ?? 0)) % 500,
    0,
  )
