/** Joins class names, dropping the ones a condition turned off. */
export function cx(...parts: (string | false | undefined)[]) {
  return parts.filter(Boolean).join(" ")
}
