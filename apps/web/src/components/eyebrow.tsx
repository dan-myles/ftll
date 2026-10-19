import type { ComponentProps } from "react"

import { cn } from "@ftll/ui/lib/utils"

/** Small tracked caps label that opens a page or a section. */
export function Eyebrow({ className, ...props }: ComponentProps<"p">) {
  return (
    <p
      className={cn(
        "text-xs leading-4 font-medium tracking-widest text-muted-foreground uppercase",
        className,
      )}
      {...props}
    />
  )
}
