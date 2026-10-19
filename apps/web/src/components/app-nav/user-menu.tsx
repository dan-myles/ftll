import { Link, useRouteContext } from "@tanstack/react-router"

import { Avatar, AvatarFallback, AvatarImage } from "@ftll/ui/components/avatar"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@ftll/ui/components/dropdown-menu"
import { CreditCardIcon, LogOutIcon } from "@ftll/ui/components/icons"

export function UserMenu() {
  const { me } = useRouteContext({ from: "/(app)" })

  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        aria-label="Open account menu"
        className="rounded-full ring-offset-background transition outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
      >
        <Avatar size="lg">
          <AvatarImage
            src={me.avatar_url ?? undefined}
            alt={me.name ?? me.email}
          />
          <AvatarFallback className="bg-brand text-xs font-medium tracking-wide text-brand-foreground">
            {me.initials}
          </AvatarFallback>
        </Avatar>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-56">
        <DropdownMenuLabel className="flex flex-col gap-0.5">
          <span className="text-sm font-medium text-foreground">
            {me.name ?? me.email}
          </span>
          {me.name && (
            <span className="text-xs font-normal text-muted-foreground">
              {me.email}
            </span>
          )}
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/settings/billing">
            <CreditCardIcon />
            Billing
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild variant="destructive">
          <a href="/api/v1/auth/sign_out">
            <LogOutIcon />
            Sign out
          </a>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
