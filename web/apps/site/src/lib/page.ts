import { createIsomorphicFn } from "@tanstack/react-start"
import { getRequestUrl } from "@tanstack/react-start/server"

/*
 * What the page says about itself to search engines and link previews.
 * Open Graph wants absolute URLs and the site has no fixed domain yet, so
 * the server takes the origin from the request it is answering, and the
 * browser from its own location, so hydration renders the same tags.
 */

export const TITLE = "FTLL: something is coming"
export const DESCRIPTION =
  "FTLL is a native client for coding agents, built around one commander machine that keeps your projects, threads and fleet in one place."

const origin = createIsomorphicFn()
  .server(() => getRequestUrl().origin)
  .client(() => location.origin)

/** The page's meta tags: description, Open Graph and Twitter's card. */
export const pageMeta = () => {
  const image = `${origin()}/og.png`
  return [
    { content: DESCRIPTION, name: "description" },
    { content: "website", property: "og:type" },
    { content: "FTLL", property: "og:site_name" },
    { content: TITLE, property: "og:title" },
    { content: DESCRIPTION, property: "og:description" },
    { content: `${origin()}/`, property: "og:url" },
    { content: image, property: "og:image" },
    { content: "1200", property: "og:image:width" },
    { content: "630", property: "og:image:height" },
    {
      content: "FTLL's pixel wordmark beside a Möbius band drawn in fine lines",
      property: "og:image:alt",
    },
    { content: "summary_large_image", name: "twitter:card" },
    { content: TITLE, name: "twitter:title" },
    { content: DESCRIPTION, name: "twitter:description" },
    { content: image, name: "twitter:image" },
  ]
}
