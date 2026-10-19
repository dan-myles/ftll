import type { Input as Element } from "#desktop/renderer/components/field.tsx"
import type { Bindings } from "#desktop/renderer/hooks/use-keys.ts"
import type { Account, Input } from "#desktop/shared/ipc.ts"
import type { KeyboardEvent } from "react"

import {
  useMutation,
  useQueryClient,
  useSuspenseQuery,
} from "@tanstack/react-query"
import { createFileRoute } from "@tanstack/react-router"
import { useRef, useState } from "react"

import { Field } from "#desktop/renderer/components/field.tsx"
import {
  Blank,
  Cell,
  Fill,
  Hints,
  Row,
} from "#desktop/renderer/components/row.tsx"
import { Screen } from "#desktop/renderer/components/screen.tsx"
import { bridge, query } from "#desktop/renderer/lib/bridge.ts"
import { cx } from "#desktop/renderer/lib/cx.ts"
import { say } from "#desktop/renderer/lib/undo.ts"
import { login } from "#desktop/shared/ipc.ts"
import { implicit, providers } from "#desktop/shared/providers.ts"

export const Route = createFileRoute("/connect/")({
  component: Connect,
})

type Choice = Input<"account.connect">["provider"]

/** The providers in the order `h` and `l` walk them. */
const choices: { id: Choice; name: string }[] = [
  ...providers.map((each) => ({ id: each.id, name: each.name })),
  { id: "other", name: "Other" },
]

/** The rows the cursor can rest on, in the order Tab walks them. */
type Name =
  | "provider"
  | "name"
  | "email"
  | "password"
  | "imap"
  | "imapPort"
  | "imapTls"
  | "smtp"
  | "smtpPort"
  | "smtpTls"

/** The column the block starts at, and the width of its labels. */
const left = 30
const label = 12

/**
 * Signing in with an email address and an app password, over IMAP and SMTP.
 * Known providers fill in their servers; any other takes them typed in. The
 * block is insert mode from the start; Escape goes to normal mode, where
 * `j` and `k` walk the fields and `h` and `l` change the provider.
 */
function Connect() {
  const navigate = Route.useNavigate()
  const client = useQueryClient()
  const { data: account } = useSuspenseQuery(query("account.get"))
  const [choice, setChoice] = useState<Choice>("gmail")
  const [named, setNamed] = useState("")
  const [email, setEmail] = useState("")
  const [password, setPassword] = useState("")
  const [imap, setImap] = useState({ host: "", port: "993", tls: true })
  const [smtp, setSmtp] = useState({ host: "", port: "587", tls: false })
  const [field, setField] = useState<Name>("name")
  const refs = useRef<Partial<Record<Name, HTMLElement | Element | null>>>({})

  const provider = providers.find((each) => each.id === choice)
  const order: Name[] = [
    "provider",
    "name",
    "email",
    "password",
    ...(provider
      ? []
      : ([
          "imap",
          "imapPort",
          "imapTls",
          "smtp",
          "smtpPort",
          "smtpTls",
        ] as const)),
  ]

  const connect = useMutation({
    mutationFn: (input: Input<"account.connect">) =>
      bridge.invoke("account.connect", input),
    onSuccess: (next) => enter(next),
    onError: (error) => say({ verb: error.message, error: true }),
  })
  const sample = useMutation({
    mutationFn: () => bridge.invoke("account.sample"),
    onSuccess: (next) => enter(next),
  })

  /**
   * Opens the inbox for an account just signed in to. Main's reply can
   * arrive before its account-changed report, so the cache learns the
   * account here, or the inbox's guard would send the person straight back.
   */
  async function enter(next: Account) {
    client.setQueryData(query("account.get").queryKey, next)
    await navigate({ to: "/" })
  }

  function submit() {
    const result = login.safeParse({
      provider: choice,
      name: named,
      email,
      password,
      imap: provider ? undefined : { ...imap, port: Number(imap.port) },
      smtp: provider ? undefined : { ...smtp, port: Number(smtp.port) },
    })
    if (!result.success) {
      say({
        verb: result.error.issues[0]?.message ?? "check the form",
        error: true,
      })
      return
    }
    connect.mutate(result.data)
  }

  function focus(name: Name) {
    setField(name)
    refs.current[name]?.focus()
  }

  function step(by: number) {
    const at = order.indexOf(field)
    focus(order[(at + by + order.length) % order.length] ?? field)
  }

  function pick(by: number) {
    const at = choices.findIndex((each) => each.id === choice)
    const next = choices[(at + by + choices.length) % choices.length]
    if (next) {
      setChoice(next.id)
    }
  }

  /** `h` and `l`: the security on a server row, the provider anywhere else. */
  function side(by: number) {
    if (field === "imapTls") {
      setImap({ ...imap, tls: !imap.tls })
      return
    }
    if (field === "smtpTls") {
      setSmtp({ ...smtp, tls: !smtp.tls })
      return
    }
    pick(by)
  }

  function typed(event: KeyboardEvent) {
    if (event.key === "Tab") {
      event.preventDefault()
      step(event.shiftKey ? -1 : 1)
      return
    }
    if (event.key === "Enter") {
      event.preventDefault()
      submit()
    }
  }

  const keys: Bindings = {
    j: () => step(1),
    k: () => step(-1),
    Tab: () => step(1),
    "S-Tab": () => step(-1),
    h: () => side(-1),
    l: () => side(1),
    Enter: submit,
    t: () => sample.mutate(),
    i: () => focus(field),
    ...(account && {
      q: () => {
        void navigate({ to: "/" })
      },
    }),
  }

  /** A field's row: its label, then the field at column 42. */
  function entry(
    name: Name,
    value: string,
    onChange: (value: string) => void,
    options?: { secret?: boolean; note?: React.ReactNode },
  ) {
    return (
      <Row>
        <Cell w={left} />
        <Cell w={label} className="text-dim">
          {name}
        </Cell>
        <Fill className="flex">
          <Field
            label={name}
            value={value}
            onChange={onChange}
            onKeyDown={typed}
            ref={(node) => {
              refs.current[name] = node
            }}
            current={field === name}
            autoFocus={name === "name"}
            secret={options?.secret}
          />
          {options?.note}
        </Fill>
      </Row>
    )
  }

  /** A server's row: host, port, and TLS or STARTTLS. */
  function server(
    name: "imap" | "smtp",
    value: { host: string; port: string; tls: boolean },
    onChange: (next: { host: string; port: string; tls: boolean }) => void,
  ) {
    const tls: Name = `${name}Tls`
    const port: Name = `${name}Port`
    return (
      <Row>
        <Cell w={left} />
        <Cell w={label} className="text-dim">
          {name}
        </Cell>
        <Cell w={24}>
          <Field
            label={`${name} host`}
            placeholder="mail.example.com"
            value={value.host}
            onChange={(host) => onChange({ ...value, host })}
            onKeyDown={typed}
            ref={(node) => {
              refs.current[name] = node
            }}
            current={field === name}
          />
        </Cell>
        <Cell w={6}>
          <Field
            label={`${name} port`}
            value={value.port}
            onChange={(next) => {
              // A conventional port says which security it speaks; any other keeps the choice.
              const conventional = ["993", "465", "143", "587"].includes(next)
              onChange({
                ...value,
                port: next,
                tls: conventional ? implicit(Number(next)) : value.tls,
              })
            }}
            onKeyDown={typed}
            ref={(node) => {
              refs.current[port] = node
            }}
            current={field === port}
          />
        </Cell>
        <Cell w={3} />
        <Fill>
          <span
            role="radiogroup"
            tabIndex={0}
            aria-label={`${name} security`}
            ref={(node) => {
              refs.current[tls] = node
            }}
            onFocus={() => setField(tls)}
            onKeyDown={(event) => {
              if (event.key === "Tab") {
                event.preventDefault()
                step(event.shiftKey ? -1 : 1)
              }
            }}
            className="outline-none"
          >
            <button
              type="button"
              onClick={() => onChange({ ...value, tls: true })}
              className={cx(
                field === tls && value.tls && "ring-1 ring-accent ring-inset",
                value.tls ? "text-bright" : "text-dim",
              )}
            >
              TLS
            </button>
            <span className="text-dim"> · </span>
            <button
              type="button"
              onClick={() => onChange({ ...value, tls: false })}
              className={cx(
                field === tls && !value.tls && "ring-1 ring-accent ring-inset",
                value.tls ? "text-dim" : "text-bright",
              )}
            >
              STARTTLS
            </button>
          </span>
        </Fill>
      </Row>
    )
  }

  const rows = provider ? 17 : 19

  return (
    <Screen
      where="sign in"
      info={
        connect.isPending
          ? `checking with ${provider?.name ?? imap.host}`
          : undefined
      }
      keys={keys}
      commands={[
        { name: "signin", key: "Enter", run: submit },
        { name: "sample", key: "t", run: () => sample.mutate() },
        ...(account
          ? [
              {
                name: "q",
                key: "q",
                run: () => {
                  void navigate({ to: "/" })
                },
              },
            ]
          : []),
      ]}
    >
      <div className="relative min-h-0 flex-1 overflow-y-auto">
        <div
          className="absolute inset-x-0"
          style={{ top: `round(nearest, (100% - ${rows * 22}px) / 2, 22px)` }}
        >
          <Row>
            <Cell w={left} />
            <Fill className="font-semibold text-bright">FTLL</Fill>
          </Row>
          <Row>
            <Cell w={left} />
            <Fill className="text-dim">
              A keyboard mail client. Your mail stays on this computer.
            </Fill>
          </Row>
          <Blank n={2} />
          <Row>
            <Cell w={left} />
            <Cell w={label} className="text-dim">
              provider
            </Cell>
            <Fill>
              <span
                role="radiogroup"
                tabIndex={0}
                aria-label="provider"
                ref={(node) => {
                  refs.current["provider"] = node
                }}
                onFocus={() => setField("provider")}
                onKeyDown={(event) => {
                  if (event.key === "Tab") {
                    event.preventDefault()
                    step(event.shiftKey ? -1 : 1)
                  }
                }}
                className="outline-none"
              >
                {choices.map((each, at) => (
                  <span key={each.id}>
                    {at > 0 && "   "}
                    <span className="text-accent">
                      {each.id === choice ? "▌" : " "}
                    </span>
                    <button
                      type="button"
                      aria-pressed={each.id === choice}
                      onClick={() => setChoice(each.id)}
                      className={cx(
                        each.id === choice
                          ? "font-medium text-bright"
                          : "text-dim",
                        field === "provider" &&
                          each.id === choice &&
                          "ring-1 ring-accent ring-inset",
                      )}
                    >
                      {each.name}
                    </button>
                  </span>
                ))}
              </span>
            </Fill>
          </Row>
          <Blank />
          {entry("name", named, setNamed)}
          {entry("email", email, setEmail)}
          {entry("password", password, setPassword, {
            secret: true,
            note: provider ? (
              <a
                href={provider.passwords}
                target="_blank"
                rel="noreferrer"
                className="text-dim hover:underline hover:decoration-faint"
              >
                {"   "}an app password, not your login
              </a>
            ) : (
              <span className="text-dim">
                {"   "}an app password, not your login
              </span>
            ),
          })}
          {!provider && (
            <>
              <Blank />
              {server("imap", imap, setImap)}
              {server("smtp", smtp, setSmtp)}
            </>
          )}
          <Blank n={2} />
          <Row>
            <Cell w={left} />
            <Fill>
              <Hints
                hints={[
                  { key: "Enter", label: "sign in  " },
                  { key: "Tab", label: "next field  " },
                  { key: "h l", label: "change provider" },
                ]}
              />
            </Fill>
          </Row>
          <Blank n={3} />
          <Row>
            <Cell w={left} />
            <Fill>
              <button type="button" onClick={() => sample.mutate()}>
                <span className="text-bright">t</span>
                <span className="text-dim"> try it with sample mail</span>
              </button>
              {account && (
                <>
                  {"     "}
                  <button
                    type="button"
                    onClick={() => {
                      void navigate({ to: "/" })
                    }}
                  >
                    <span className="text-bright">q</span>
                    <span className="text-dim"> back to the inbox</span>
                  </button>
                </>
              )}
            </Fill>
          </Row>
        </div>
      </div>
    </Screen>
  )
}
