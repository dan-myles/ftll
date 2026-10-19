import type { VariantProps } from "class-variance-authority"
import type { ComponentProps } from "react"

import { cva } from "class-variance-authority"

import { Button } from "@ftll/ui/components/button"
import { cn } from "@ftll/ui/lib/utils"

const pillButtonVariants = cva("rounded-full text-sm font-medium shadow-none", {
  variants: {
    tone: {
      brand: "bg-brand text-brand-foreground hover:bg-brand/90",
      glass:
        "border border-white/80 bg-white/60 text-foreground hover:bg-white/85",
      ghost: "text-muted-foreground hover:bg-white/40 hover:text-foreground",
      dark: "bg-white/12 text-background hover:bg-white/20",
    },
    size: {
      lg: "h-14 px-8 text-base sm:h-15 sm:px-9 sm:text-lg",
      md: "h-11 px-5",
      sm: "h-10 px-4",
    },
  },
  defaultVariants: {
    tone: "brand",
    size: "md",
  },
})

/** The rounded action used across the marketing site and the dashboard. */
function PillButton({
  tone,
  size,
  className,
  ...props
}: Omit<ComponentProps<typeof Button>, "variant" | "size"> &
  VariantProps<typeof pillButtonVariants>) {
  return (
    <Button
      variant="ghost"
      className={cn(pillButtonVariants({ tone, size }), className)}
      {...props}
    />
  )
}

export { PillButton, pillButtonVariants }
