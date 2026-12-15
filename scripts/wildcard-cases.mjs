// Expected results for FTLL's port of OpenCode's permission pattern matcher, from the matcher
// itself. `match` below is copied verbatim from OpenCode 2.4.6 (b774eac),
// packages/core/src/util/wildcard.ts, with its platform default made an argument.
// Run: node scripts/wildcard-cases.mjs > native/crates/ftll-satellite/tests/fixtures/wildcard-cases.json
function match(input, pattern, ignoreCase) {
  const normalized = input.replaceAll("\\", "/")
  let escaped = pattern
    .replaceAll("\\", "/")
    .replace(/[.+^${}()|[\]\\]/g, "\\$&")
    .replace(/\*/g, ".*")
    .replace(/\?/g, ".")

  if (escaped.endsWith(" .*")) escaped = escaped.slice(0, -3) + "( .*)?"

  return new RegExp("^" + escaped + "$", ignoreCase ? "si" : "s").test(normalized)
}

const patterns = [
  "*", "**", "* *", "git push *", "git push", "a?c", "?", "??", "*.env", "*.env.*", "*.env.example",
  "src/*", "src\\*", "C:\\Users\\*", "echo '*'", "a.b", "a+b", "(x)", "[ab]", "$HOME/*", "^x", "a|b",
  "x{2}", "*.ENV", "ß", "İ", "é*", "😀", "a😀b", "?b", "a ?", "a *", "a  *", " *", "*\n*", ".*",
  "rm -rf *", "npm run *", "* --force", "*/.git/*", "ﬀ", "Σ*", "k", "K", "ǅ",
  "s", "S", "i", "I", "\u017F", "\u0131", "*.env", "*s*", "µ", "Μ",
]
const inputs = [
  "", "a", "abc", "ac", "abbc", "git push", "git push origin main", "git pushy", "git push ", ".env",
  ".ENV", "/p/.env", "/p/.Env", "/p/.env.local", "/p/.env.example", "/P/.ENV.EXAMPLE", "src/main.rs",
  "src\\main.rs", "C:/Users/me", "c:\\users\\me", "echo 'rm -rf /'", "echo '*'", "a.b", "axb", "a+b",
  "aab", "(x)", "x", "[ab]", "a", "$HOME/x", "^x", "a|b", "xx", "x{2}", "SS", "ss", "ß", "i̇", "İ",
  "é", "É", "éx", "😀", "a😀b", "two\nlines", "a b", "a  b", "a\tb", " ",
  " x", "rm -rf /", "npm run build", "git push --force", "/r/.git/config", "ff", "ﬀ", "ΣΑ", "σα",
  "ς", "k", "K", "\u212A", "ǅ", "ǆ", "Ǆ",
  "s", "S", "i", "I", "\u017F", "\u0131", ".en\u017F", "\u00B5", "\u039C", "\u03BC",
]
const cases = []
for (const pattern of patterns)
  for (const input of inputs)
    for (const ignoreCase of [false, true])
      cases.push({ pattern, input, ignoreCase, matches: match(input, pattern, ignoreCase) })
console.log(JSON.stringify(cases))
