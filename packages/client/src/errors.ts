import type {
  AccountGetError,
  BillingGetError,
  BillingPortalSessionsCreateError,
  CheckoutSessionsCreateError,
  ProductsListError,
} from "#client/generated/types.gen.ts"

/*
 * A failed query or mutation rejects with `ApiError`. When the API
 * answered with one of the contract's failures, it carries that body, whose
 * message was written to be shown. Rejected requests and defects carry none,
 * and transport problems reject with the platform's own error, so both get one
 * fallback sentence.
 */

/**
 * Every contract failure an operation in this client can answer with, told
 * apart by `error.code`. The operations also document axum's plain-text
 * rejections of a malformed request; those are not failures a caller handles.
 */
export type Failure = Extract<
  | AccountGetError
  | BillingGetError
  | BillingPortalSessionsCreateError
  | CheckoutSessionsCreateError
  | ProductsListError,
  { error: unknown }
>

/** A request the API answered with something other than success. */
export class ApiError extends Error {
  /** The HTTP status the API answered with. */
  readonly status: number
  /** The contract failure it answered with, when it answered with one. */
  readonly failure: Failure | undefined

  constructor(status: number, failure: Failure | undefined) {
    super(failure?.error.message ?? `The API answered ${status}.`)
    this.name = "ApiError"
    this.status = status
    this.failure = failure
  }
}

/** Whether a response body is one of the contract's failures. */
export const isFailureBody = (body: unknown): body is Failure =>
  typeof body === "object" &&
  body !== null &&
  "error" in body &&
  typeof body.error === "object" &&
  body.error !== null &&
  "code" in body.error &&
  typeof body.error.code === "string"

/** A sentence that is always safe to show a customer. */
export const messageOf = (error: unknown) =>
  (error instanceof ApiError && error.failure?.error.message) ||
  "Something went wrong. Please try again."

/** Whether the API answered with the contract failure `code`, such as `"unauthenticated"`. */
export const isFailure = (error: unknown, code: Failure["error"]["code"]) =>
  error instanceof ApiError && error.failure?.error.code === code
