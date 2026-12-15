/*
 * The cover's ledger: what FTLL is, in three ruled lines, the way the app's
 * own instrument panels set a label beside its value.
 */

const SOURCE = "https://github.com/dan-myles/ftll"

export function Ledger() {
  return (
    <dl className="grid w-full grid-cols-[5.5rem_1fr] border-t border-line text-sm sm:max-w-sm">
      <dt className="caption border-b border-line py-2.5 text-ink-3">Client</dt>
      <dd className="border-b border-line py-2 text-ink-2">
        Native, in Rust on Rune
      </dd>
      <dt className="caption border-b border-line py-2.5 text-ink-3">Agents</dt>
      <dd className="border-b border-line py-2 text-ink-2">
        One commander, every machine
      </dd>
      <dt className="caption border-b border-line py-2.5 text-ink-3">Source</dt>
      <dd className="border-b border-line py-2">
        <a
          className="text-ink underline decoration-line-strong underline-offset-4 transition-colors hover:decoration-ink"
          href={SOURCE}
          rel="noopener"
        >
          github.com/dan-myles/ftll
        </a>
      </dd>
    </dl>
  )
}
