/*
 * The cover's ledger: two ruled lines, set the way the app's own
 * instrument panels set a label beside its value.
 */

const SOURCE = "https://github.com/dan-myles/ftll"

export function Ledger() {
  return (
    <dl className="border-line grid w-full grid-cols-[5.5rem_1fr] border-t text-sm sm:max-w-sm">
      <dt className="caption border-line text-ink-3 border-b py-2.5">Status</dt>
      <dd className="border-line text-ink-2 border-b py-2">In development</dd>
      <dt className="caption border-line text-ink-3 border-b py-2.5">Source</dt>
      <dd className="border-line border-b py-2">
        <a
          className="text-ink decoration-line-strong hover:decoration-ink underline underline-offset-4 transition-colors"
          href={SOURCE}
          rel="noopener"
        >
          github.com/dan-myles/ftll
        </a>
      </dd>
    </dl>
  )
}
