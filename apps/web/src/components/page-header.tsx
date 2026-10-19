import { Eyebrow } from "#web/components/eyebrow.tsx"

export function PageHeader({
  eyebrow,
  title,
  description,
}: {
  eyebrow: string
  title: string
  description: string
}) {
  return (
    <header className="flex flex-col gap-3.5">
      <Eyebrow>{eyebrow}</Eyebrow>
      <h1 className="font-display text-4xl leading-none font-light tracking-tight text-balance text-foreground sm:text-6xl">
        {title}
      </h1>
      <p className="max-w-xl text-lg leading-7 text-pretty text-muted-foreground">
        {description}
      </p>
    </header>
  )
}
