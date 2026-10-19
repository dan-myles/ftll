import mark from "@ftll/assets/logo/mark.svg?url"

/**
 * The mark is masked rather than inlined so it takes the current text color,
 * which keeps one asset working on light and dark surfaces.
 */
export function Logo() {
  return (
    <a
      aria-label="FTLL home"
      className="flex items-center gap-1.5 text-foreground"
      href="/"
    >
      <span
        aria-hidden="true"
        className="size-5 shrink-0 bg-current mask-contain mask-center mask-no-repeat"
        style={{ maskImage: `url(${mark})` }}
      />
      <span className="font-display text-xl leading-none font-medium tracking-tight">
        FTLL
      </span>
    </a>
  )
}
