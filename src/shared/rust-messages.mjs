// Finds the English texts in the Rust sources that can reach a screen. Used by messages.test.mjs only.
// A text is a string literal that starts a message: the first text of bail!, anyhow!, ensure!, Err(..),
// .context(..), format!(..), ok_or(..), a `message:` / `error:` / `status:` field and so on.
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, relative } from 'node:path'

/** Reads a Rust string literal at `at` (a `"` or `r"`/`r#"`). Returns the value and the index after it. */
export function readLiteral(src, at) {
  let i = at
  if (src[i] === 'b') i++
  if (src[i] === 'r') {
    i++
    let hashes = 0
    while (src[i] === '#') { hashes++; i++ }
    if (src[i] !== '"') return null
    const close = '"' + '#'.repeat(hashes)
    const end = src.indexOf(close, i + 1)
    if (end < 0) return null
    return { value: src.slice(i + 1, end), end: end + close.length }
  }
  if (src[i] !== '"') return null
  i++
  let value = ''
  while (i < src.length && src[i] !== '"') {
    if (src[i] !== '\\') { value += src[i++]; continue }
    const next = src[i + 1]
    if (next === '\n' || next === '\r') { i += 2; while (/\s/.test(src[i])) i++; continue }
    i += 2
    if (next === 'n') value += '\n'
    else if (next === 't') value += '\t'
    else if (next === 'r') value += '\r'
    else if (next === '0') value += '\0'
    else if (next === 'u') { const close = src.indexOf('}', i); value += String.fromCodePoint(parseInt(src.slice(i + 1, close), 16)); i = close + 1 }
    else if (next === 'x') { value += String.fromCharCode(parseInt(src.slice(i, i + 2), 16)); i += 2 }
    else value += next
  }
  return { value, end: i + 1 }
}

/** Blanks comments and keeps literals, so searching the code never matches a comment. */
export function stripComments(src) {
  let out = ''
  let i = 0
  while (i < src.length) {
    const two = src.slice(i, i + 2)
    if (two === '//') { while (i < src.length && src[i] !== '\n') { out += ' '; i++ } continue }
    if (two === '/*') { let depth = 0; do { if (src.slice(i, i + 2) === '/*') { depth++; out += '  '; i += 2 } else if (src.slice(i, i + 2) === '*/') { depth--; out += '  '; i += 2 } else { out += src[i] === '\n' ? '\n' : ' '; i++ } } while (depth > 0 && i < src.length); continue }
    const lit = /["r]/.test(src[i]) && !/\w/.test(src[i - 1] ?? ' ') ? readLiteral(src, i) : null
    if (lit) { out += src.slice(i, lit.end); i = lit.end; continue }
    if (src[i] === "'") {
      // a character such as '"' or '\'' must not start a string
      const ch = /^'(\\.[^']*|[^\\'])'/.exec(src.slice(i, i + 12))
      if (ch) { out += ch[0].replace(/[^\n]/g, ' '); i += ch[0].length; continue }
    }
    out += src[i++]
  }
  return out
}

// What can stand right before the opening quote of a user-facing text.
const BEFORE = [
  /\b(?:bail|anyhow|format|ensure|write|writeln)!\(\s*$/,
  /\bensure!\([^"]*,\s*$/,
  /\bErr\(\s*$/,
  /\bOk\(Err\(\s*$/,
  /\.(?:context|with_context|ok_or|ok_or_else|expect_err)\(\s*(?:\|\|\s*)?$/,
  /\.(?:context|with_context|ok_or|ok_or_else)\(\s*(?:\|\|\s*)?(?:anyhow!|format!)\(\s*$/,
  /\b(?:message|error|status|reason|warning|detail|note|hint|summary|text|title|label|body|description|problem|notice)\s*:\s*(?:Some\(\s*)?(?:format!\(\s*)?$/,
  /\b(?:message|error|status|reason|warning|detail|note|hint|summary|text|title|label|body|description|problem|notice)\s*=\s*(?:Some\(\s*)?(?:format!\(\s*)?$/
]

/** Format placeholders turned into {1}, {2}… in order; `{{` and `}}` become plain braces. */
export function numbered(format) {
  let n = 0
  let out = ''
  for (let i = 0; i < format.length; i++) {
    const c = format[i]
    if (c === '{' && format[i + 1] === '{') { out += '{'; i++; continue }
    if (c === '}' && format[i + 1] === '}') { out += '}'; i++; continue }
    if (c === '{') {
      const end = format.indexOf('}', i)
      if (end > 0 && /^[\w.]*(:[^{}]*)?$/.test(format.slice(i + 1, end))) { out += '{' + ++n + '}'; i = end; continue }
    }
    out += c
  }
  return out
}

// Code that writes to a log, panics or checks something never shows its text on a screen.
const NEVER_SHOWN = /\b(?:log::\w+|e?println|eprint|panic|assert\w*|debug_assert\w*|unreachable|todo|dbg|trace|debug|info|warn|error)!\(\s*$|\.expect\(\s*$|\.unwrap_or_else\(\|\w*\|\s*panic!\(\s*$/
// A literal that reads as a sentence: a capital letter, several words, a closing mark.
const SENTENCE = /^[A-Z{][^]*[ ][^]*[.?!:)]$/
// A reason inside a longer message, or a short one-line text given to an error.
const WORDS = /[A-Za-z]{2,}[ ,.'][A-Za-z{]|^[A-Z][a-z]+\.$/
const SQL = /\b(?:SELECT|INSERT|CREATE|ALTER|PRAGMA|DELETE FROM|DROP|WHERE|ORDER BY)\b|^(?:BEGIN|fields|search) /
const DEBUG_FORMAT = /\((?:.* )?hidden\)$/

/** Every candidate text in a source: { line, raw, text (numbered) }. */
export function candidates(source) {
  const src = stripComments(source)
  const found = []
  const lineAt = index => src.slice(0, index).split('\n').length
  let i = 0
  while (i < src.length) {
    const c = src[i]
    if (c === '"' || (c === 'r' && /^r#*"/.test(src.slice(i, i + 4)) && !/\w/.test(src[i - 1] ?? ' '))) {
      const lit = readLiteral(src, i)
      if (!lit) { i++; continue }
      const before = src.slice(Math.max(0, i - 160), i)
      const text = numbered(lit.value)
      const words = (text.match(/[A-Za-z]{2,}/g) ?? []).length
      const sentence = SENTENCE.test(text) && words >= 3
      // a text given to the translation helper of Rust (messages::tr), even a single word
      if (/(?:^|[^\w])(?:tr|word)\(\s*$/.test(before) && /[A-Za-z]/.test(text)) { found.push({ line: lineAt(i), raw: lit.value, text }); i = lit.end; continue }
      const placed = BEFORE.some(rule => rule.test(before)) || /\b(?:write_str|write!\(f,)\s*$/.test(before) || /=>\s*(?:Some\(\s*)?$/.test(before) && sentence
      if (!NEVER_SHOWN.test(before) && !SQL.test(text) && !DEBUG_FORMAT.test(text) && !/^\w+:\/\//.test(text) && (sentence || (placed && WORDS.test(text)))) found.push({ line: lineAt(i), raw: lit.value, text })
      i = lit.end
      continue
    }
    i++
  }
  return found
}

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name)
    if (statSync(path).isDirectory()) walk(path, out)
    else if (name.endsWith('.rs') && !name.endsWith('.tests.rs') && !name.endsWith('_tests.rs')) out.push(path)
  }
  return out
}

/** Texts that look like a message but never reach a user. Each rule has its reason. */
export const EXCLUDED = [
  { reason: 'the log and the diagnostics report stay English', file: /^(?:applog|diagnostics|accounts\/devtools)\.rs$/ },
  { reason: 'the startup entry errors are only written to the log', file: /^autostart\.rs$/ },
  { reason: 'test data for the ROM readers', file: /^romhash\/fixtures\.rs$/ },
  { reason: 'a file name, path or web address put together by the code', text: /^[^ ]*[\\/_][^ ]*$|^\{1\}[\\/.]|^[^ ]+\.(?:bak|yaml|lpl|cfg|png|jpg|json|sqlite)$|^\w+:\/\// },
  { reason: 'a request to a web service (HTTP answer, SPARQL), not text for a person', text: /^HTTP\/1\.1|^\{ VALUES/ },
  { reason: 'a technical word or a name the code puts together (status code, key prefix, file name)', text: /^(?:HTTP \{1\}|openid\.\{1\}|\{1\} saves \{2\}\.zip)$/ },
  {
    reason: 'a developer error about a field the app itself sends; a user can not cause it',
    file: /^validation\.rs$/,
    text: /^(?:[a-z]\w* |\{1\} must be (?:an object|a whole number|true or false)|\{1\} has an unrecognized|Game page customization|Install state|Routes must|A custom launcher route|A launch route's launcher label|Game is missing|Settings are missing|Unknown (?:store|system|emulator)|Emulator source|Theme color|Theme radius|Theme font|Logo position|Logo size|Background|Logo (?:must|colors|angle|image)|URL must)/
  },
  { reason: 'the page of the Backloggd window, for developers', file: /^backloggd\/script\.rs$/ },
  { reason: 'IGDB genre names that Statistics merges with; the page translates them itself (genreLabel in stats.ts)', file: /^stats_details\.rs$/, text: /^(?:Role-playing \(RPG\)|Real Time Strategy \(RTS\)|Turn-based strategy \(TBS\))$/ }
]

/** The texts that a user can see: the candidates without the excluded ones. */
export function userMessages(root) {
  return rustMessages(root).filter(found => !EXCLUDED.some(rule => (!rule.file || rule.file.test(found.file)) && (!rule.text || rule.text.test(found.text)) && (rule.file || rule.text)))
}

/** All candidates in src-tauri/src (not in test files or after #[cfg(test)]), as { file, line, text }. */
export function rustMessages(root) {
  const base = join(root, 'src-tauri', 'src')
  const all = []
  for (const path of walk(base)) {
    let source = readFileSync(path, 'utf8').replace(/\r\n/g, '\n')
    const tests = source.search(/^#\[cfg\(test\)\]\s*\r?\nmod\s+\w+\s*\{/m)
    if (tests >= 0) source = source.slice(0, tests)
    const file = relative(base, path).replace(/\\/g, '/')
    for (const found of candidates(source)) all.push({ file, ...found })
  }
  return all
}
