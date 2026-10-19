import { cn } from "@ftll/ui/lib/utils"

const looks: Record<
  "pending" | "granted",
  { label: string; className: string }
> = {
  pending: {
    label: "Connect GitHub",
    className:
      "bg-muted-foreground/10 text-muted-foreground [&>i]:bg-muted-foreground",
  },
  granted: {
    label: "Access active",
    className: "bg-brand/8 text-brand [&>i]:bg-brand",
  },
}

export function StatusPill({ granted }: { granted: boolean }) {
  const look = granted ? looks.granted : looks.pending

  return (
    <p
      className={cn(
        "flex h-8 shrink-0 items-center gap-2 rounded-full px-3 text-sm leading-4 font-medium whitespace-nowrap",
        look.className,
      )}
    >
      <i aria-hidden="true" className="size-2 rounded-full" />
      {look.label}
    </p>
  )
}
