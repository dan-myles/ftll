/** The router's default pending component: the empty grid, since loading from the store takes no time to speak of. */
export function Pending() {
  return <main className="flex min-h-0 flex-1 flex-col" />
}
