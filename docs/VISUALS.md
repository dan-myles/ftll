# Visuals and Studio

Static previews use the [native renderer](../blood/visual/README.md).
Sanitize input before rendering or exporting. On Linux use browser export.
The desktop queues 16 render jobs. A timeout after ten seconds leaves the
worker to finish. Close the channel before joining workers.

Open an interactive Studio artifact explicitly. Keep WebKit on the AppKit
main thread and close the view on removal. The host supplies the bridge,
policy and allowed operations. A page cannot grant itself permissions.
Drain at most 32 messages per turn. The [sample board](examples/studio-board.html)
and the WebKit probe exercise denied operations, theme changes and replacement.

[Transcript figures](../blood/figure/README.md) preserve source for search,
selection and copy. The [canvas](GENERATIVE-CANVAS.md) renders a decision
from a document. On a rejected patch, resubscribe for a fresh snapshot.
Revalidate an action before dispatch. An image or a rendered control cannot
authorize an approval.
