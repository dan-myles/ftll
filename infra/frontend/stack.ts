/** The frontend stack's name, which keys its state and persisted outputs. */
export const name = "ftll-frontend"

/** The persisted outputs scripts read; `tailnet` exists under `alchemy dev` on a tailnet. */
export interface Outputs {
  url: string
  tailnet?: string
  callback: string
  logout: string
  /** What the native app reports to: its Sentry DSN and the trace viewer. */
  native: { dsn: string; traceView: string }
}
