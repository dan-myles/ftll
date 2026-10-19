# Billing

Polar is the merchant of record. It owns products, checkout, payment, tax,
receipts, refunds, the customer portal, and repository access: each product
carries a GitHub repository benefit that invites the buyer's connected GitHub
account to the template as a read-only collaborator and removes it on refund.
Argo stores nothing about purchases; it asks Polar when a page needs an answer,
through its own Polar client (`services/argo/src/services/polar.rs`), pinned to
API version `2026-10`.

## Customers

Every user is a Polar customer whose external id is the local user id. The
sign-in callback and WorkOS's `user.created` both store the user and create
the customer: whichever comes first creates it, and the other finds it done.
The callback only does so when it created the user, so a stage that missed the
delivery, such as a laptop that was off, still gets the customer at first
sign-in. A native app signs in with WorkOS directly, so its first bearer
request to a stage that has no row for its user does the same. A failure there only logs, and checkout creates a customer both
missed. `user.updated` copies email and name changes. Hookdeck may deliver an
event more than once, so an existing customer with the id counts as done. A
Polar customer with the same email and no external id is linked by setting
ours. The same email under another external id, an update for a user with no
customer, and an email Polar rejects on update are logged and left alone:
someone must look at it. Any other webhook failure answers 500 so Hookdeck
delivers the event again; an email Polar rejects at creation, such as an
undeliverable address, is reported as a defect with Polar's reason. Deleting a
user keeps the customer, and a returning sign-up with the same email restores
the local user and its id once the email is verified, so the customer and its
purchases match again.

Every stage of an account shares that account's Polar organization, so outside
production Argo tags its customers with the stage (`POLAR_CUSTOMER_TAG`): the
email it gives Polar becomes `name+<stage>@domain` (`name+old-<stage>@domain`
when it already has a suffix), and `metadata.stage` names the stage. Polar keeps
emails unique, so one person signing in to two stages becomes two customers,
and receipts still reach the same inbox. Production customers keep their real
email.

Never create customers by hand in Polar's dashboard.

## Endpoints

| Endpoint                               | Behavior                                                                         |
| -------------------------------------- | -------------------------------------------------------------------------------- |
| `GET /api/v1/products`                 | Public; list each tier's current price from its Polar product                    |
| `GET /api/v1/billing`                  | Read purchases and repository access from Polar; changes nothing                 |
| `POST /api/v1/checkout/sessions`       | Accept Starter or Pro; create a Polar checkout and return `{ url }`              |
| `POST /api/v1/billing_portal/sessions` | Create a portal session and return `{ url }` for receipts and the GitHub account |

A product is `{ tier, amount, currency }`, with `amount` in the currency's
minor unit as Polar charges it.

Billing is `{ purchases, owned, access }`. `purchases` are Polar's paid
orders mapped to tiers. `owned` is every tier those purchases include: Pro
includes Starter. `access` is the highest tier and its `repository`, which is
`null` until Polar grants the GitHub benefit: the customer connects GitHub in
the portal, Polar delivers the invitation, and the grant names the repository.

`GET /products` is public so pages can show prices before sign-in. Every other
billing route requires a session or bearer token. The server chooses the
customer id, product id, and return URL; it never accepts prices, arbitrary
return URLs, or anything that grants access. Customer responses are private and
uncached.

## Purchase flow

1. Web calls `POST /checkout/sessions { tier }`. Argo reads the user's Polar
   customer, creating it if sign-in and the webhook both missed, and creates
   the checkout for it, which locks the email; a customer it still cannot have
   answers 503 `checkout_unavailable`. Web opens the returned URL.
2. The customer pays on Polar's hosted checkout. Polar records the order and
   creates the benefit grant; discount codes are allowed.
3. Polar redirects to `/checkout?tier=<tier>`. The redirect carries nothing and
   grants nothing; the page polls `GET /billing` until the order shows, then
   moves to `/dashboard`.
4. While `access.repository` is `null`, the dashboard's button opens the
   portal, where the customer connects the GitHub account that should receive
   the invitation. Polar invites it, and the dashboard polls every 15 seconds
   until the repository appears.
5. A refund in Polar revokes the benefit, which removes the collaborator.

Polar sends Argo no webhooks: nothing is mirrored, so nothing needs to be kept
in sync.

## Products

Polar owns prices. Argo identifies each tier's product per environment by
`POLAR_PRODUCT_STARTER` and `POLAR_PRODUCT_PRO`, and `GET /products` reads them
on every request, without caching, so a price changed in Polar's dashboard shows
on the next page load. The price is the product's active fixed price; a product
without one is a configuration mistake, which Argo logs and answers with 500.
When Polar cannot be reached, it answers 503 `products_unavailable`.

Argo's `Tier` lists the tiers lowest first. Code owns only that order
and what it means: Pro includes Starter and adds lifetime support, and rebuying
an owned tier or buying Starter while owning Pro is rejected with
`plan_already_owned`. Web keeps each tier's name, marketing copy, and support
level in `apps/web/src/lib/plans.ts`.

## Configure a Polar environment

Polar has a sandbox and production, each with its own organization, products,
token, and GitHub connection. Cloud `prod` uses production; every other
stage uses the sandbox. Each AWS account's `POLAR_SERVER` secret records which
one its token belongs to.

1. Create the organization and connect your GitHub organization through
   Polar's GitHub App so it can manage collaborators on the repository you sell.
2. Create the Starter and Pro products as one-time purchases with one fixed
   price each and a GitHub repository benefit for that repository with
   read permission. The dashboard shows their prices as configured.
3. Create an organization access token, without an expiry so checkout never
   breaks when it lapses, with the `products:read`,
   `customers:write`, `orders:read`, `checkouts:write`, and
   `customer_sessions:write` scopes.
4. Store `POLAR_ACCESS_TOKEN`, `POLAR_SERVER` (`production` or `sandbox`),
   `POLAR_PRODUCT_STARTER`, and `POLAR_PRODUCT_PRO` in that environment's AWS
   account with `task aws:secrets`, following [secret shape](./ENVIRONMENT.md#secret-shape).
5. In the sandbox, complete a checkout with a test card, connect GitHub in the
   portal, confirm the invitation arrives, then refund the order and confirm the
   collaborator is removed. Check the dashboard at each step before enabling it
   for customers.

## Internal access

Create a 100% discount code in Polar for internal testing, restricted to the
two products with a redemption limit. Checkout accepts discount codes. Retire
the code in Polar after testing. To grant access without a purchase, create a
free order from the Polar dashboard for the customer sign-up already created;
it grants the same benefit.
