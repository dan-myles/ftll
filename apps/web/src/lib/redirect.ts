import { messageOf } from "@ftll/client"
import { toast } from "@ftll/ui/components/sonner"

/** Callbacks for mutations that answer with a URL to continue at: checkout and the billing portal. */
export const redirect = {
  onSuccess: ({ url }: { readonly url: string }) => {
    window.location.assign(url)
  },
  onError: (error: unknown) => toast.error(messageOf(error)),
}
