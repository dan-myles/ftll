import { Link } from "@tanstack/react-router"

import { Logo } from "#web/components/logo.tsx"

import { UserMenu } from "./user-menu.tsx"

/**
 * The signed-in counterpart of the landing header: same floating pill, one
 * column wider, with the product sections and the account menu on the right.
 */
export function AppNav() {
  return (
    <header className="flex justify-center px-6 pt-4 sm:pt-7">
      <div className="flex h-14 w-full max-w-2xl items-center justify-between rounded-full border border-white/75 bg-white/42 pr-2 pl-5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9),0_12px_32px_-18px_rgba(27,36,34,0.30)] backdrop-blur-2xl backdrop-saturate-150 sm:h-16 sm:pr-2.5 sm:pl-6">
        <Logo />
        <nav aria-label="Account" className="flex items-center gap-1">
          {(
            [
              ["/dashboard", "Templates"],
              ["/settings/billing", "Billing"],
            ] as const
          ).map(([to, label]) => (
            <Link
              key={to}
              to={to}
              className="flex h-10 items-center rounded-full border border-transparent px-4 text-sm font-medium whitespace-nowrap text-muted-foreground transition hover:text-foreground data-[status=active]:border-white/80 data-[status=active]:bg-white/60 data-[status=active]:text-foreground"
            >
              {label}
            </Link>
          ))}
          <UserMenu />
        </nav>
      </div>
    </header>
  )
}
