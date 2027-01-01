// Messages made in Rust reach the screens in English. This turns them into the chosen language.
// A table (src/shared/locales/messages/<lang>.json) maps the English text of Rust, with each value as {1}, {2}…
// in order, to the translation. The text is matched as a whole, values stay as they are, and a text without
// a translation stays English. Nothing here throws. Tested by messages.test.mjs.

export type MessageTable = Readonly<Record<string, string>>

interface Template {
  /** The literal pieces around the values: pieces.length === count + 1. */
  pieces: string[]
  count: number
  literal: number
  translation: string
}
interface Compiled { exact: Map<string, string>; templates: Template[] }

/** The longest text looked at. A longer one is shown as it is. */
export const MAX_TEXT = 8000
const MAX_DEPTH = 3
/** A template must hold this many letters or marks of its own, so it can't swallow unrelated texts. */
const MIN_LITERAL = 6
const HOLE = /\{(\d+)\}/g
const SINGLE_WORD = /^[\p{L}\p{N}_-]+$/u
const ISOLATE_START = '\u2068'
const ISOLATE_END = '\u2069'

let compiled: Compiled | null = null
let rtl = false
// the translation of each template key, for valuesOf and messageText
let all: MessageTable = {}

/** Compiles a table (or removes it with null, which means English). */
export function setMessages(language: string, table: MessageTable | null) {
  rtl = language === 'ar'
  all = table && language !== 'en' ? table : {}
  compiled = table && language !== 'en' ? compile(table) : null
}

function compile(table: MessageTable): Compiled {
  const exact = new Map<string, string>()
  const templates: Template[] = []
  for (const [key, translation] of Object.entries(table)) {
    if (typeof translation !== 'string') continue
    const pieces = key.split(HOLE).filter((_, index) => index % 2 === 0)
    const count = pieces.length - 1
    if (count < 1) { exact.set(key, translation); continue }
    // two values side by side can't be told apart, and a template of mostly values is too greedy
    if (pieces.slice(1, -1).some(piece => piece === '')) continue
    const literal = pieces.join('').replace(/\s/g, '').length
    if (literal < MIN_LITERAL) continue
    templates.push({ pieces, count, literal, translation })
  }
  templates.sort((a, b) => b.literal - a.literal || b.pieces.join('').length - a.pieces.join('').length)
  return { exact, templates }
}

/** The values of a text that has the shape of a template, or null. Scans forward only, so it is never slow. */
function capture(text: string, pieces: readonly string[]): string[] | null {
  const first = pieces[0]
  const last = pieces[pieces.length - 1]
  if (text.length < first.length + last.length || !text.startsWith(first) || !text.endsWith(last)) return null
  const end = text.length - last.length
  const values: string[] = []
  let at = first.length
  for (let index = 1; index < pieces.length - 1; index++) {
    const found = text.indexOf(pieces[index], at)
    if (found < 0 || found + pieces[index].length > end) return null
    values.push(text.slice(at, found))
    at = found + pieces[index].length
  }
  if (at > end) return null
  values.push(text.slice(at, end))
  return values
}

const isolate = (value: string) => rtl && value ? ISOLATE_START + value + ISOLATE_END : value

function fill(translation: string, values: readonly string[], depth: number): string {
  return translation.replace(HOLE, (whole, number: string) => {
    const value = values[Number(number) - 1]
    return value === undefined ? whole : isolate(depth < MAX_DEPTH ? translate(value, depth + 1) : value)
  })
}

function translate(text: string, depth: number): string {
  const table = compiled
  if (!table || !text || text.length > MAX_TEXT) return text
  // a single word is only translated as a value inside a message: on its own it may be a code (a status, a kind)
  if (depth === 0 && SINGLE_WORD.test(text)) return text
  const whole = table.exact.get(text)
  if (whole !== undefined) return whole
  for (const template of table.templates) {
    const values = capture(text, template.pieces)
    if (values) return fill(template.translation, values, depth)
  }
  return depth < MAX_DEPTH ? pieces(text, depth) : text
}

// Several messages joined by the code: lines, or sentences one after the other.
function pieces(text: string, depth: number): string {
  const parts = text.split(/(\r?\n|(?<=[.!?])[ ]+(?=[A-Z{]))/)
  if (parts.length < 3) return text
  let changed = false
  const out = parts.map((part, index) => {
    if (index % 2 === 1 || !part.trim()) return part
    const next = translate(part, depth + 1)
    if (next !== part) changed = true
    return next
  })
  return changed ? out.join('') : text
}

/** Whether a language other than English is loaded. */
export const hasMessages = () => compiled !== null

/** The text in the chosen language, or the same text. Never throws. */
export function translateMessage(text: string): string {
  try {
    return translate(text, 0)
  } catch {
    return text
  }
}

/** The values of an English template (such as "Signed in to {1} as {2}.") in a text that may be translated, or null. */
export function valuesOf(text: string, template: string): string[] | null {
  try {
    const shape = (source: string) => capture(text, source.split(HOLE).filter((_, index) => index % 2 === 0))
    const english = shape(template)
    if (english) return english
    const translation = all[template]
    if (typeof translation !== 'string') return null
    const found = shape(translation)
    if (!found) return null
    // the numbers of the translation say where each value of the template went
    const order = [...translation.matchAll(HOLE)].map(match => Number(match[1]))
    const values: string[] = []
    order.forEach((number, index) => { values[number - 1] = found[index] })
    return values.map(value => value.replace(/[\u2068\u2069]/g, ''))
  } catch {
    return null
  }
}

/** A message with its values filled in, in the chosen language: the same as the English one when nothing is known. */
export function messageText(template: string, values: readonly (string | number)[] = []): string {
  const found = all[template]
  const translation = typeof found === 'string' ? found : template
  return translation.replace(HOLE, (whole, number: string) => {
    const value = values[Number(number) - 1]
    return value === undefined ? whole : isolate(String(value))
  })
}
