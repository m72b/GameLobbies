// On-screen text in the chosen language. English is built in and used for every missing text.
// A text with plural forms is an object such as { "one": "{count} game", "other": "{count} games" }.
// Tested by i18n.test.mjs.
import en from './locales/en.json' with { type: 'json' }

/** The languages offered in Settings. One is added only when its file is complete. */
export const LANGUAGES: readonly { id: LanguageId; name: string; beta: boolean }[] = [
  { id: 'en', name: 'English', beta: false },
  { id: 'ar', name: 'العربية', beta: true },
  { id: 'es', name: 'Español', beta: true },
  { id: 'fr', name: 'Français', beta: true }
]
export type LanguageId = 'en' | 'ar' | 'es' | 'fr'
export type TextKey = keyof typeof en
export type Forms = Partial<Record<Intl.LDMLPluralRule, string>>
export type Messages = Partial<Record<string, string | Forms>>
export type Values = Record<string, string | number>

const english = en as Messages
let language: LanguageId = 'en'
let messages: Messages = english
let locale: string | undefined
let rules = new Intl.PluralRules('en')
const englishRules = rules
const listeners = new Set<() => void>()

/** The language to show for a setting: a chosen one, or the first Windows language GameLobbies knows. */
export function pickLanguage(setting: string, system: readonly string[], offered: readonly LanguageId[] = LANGUAGES.map(item => item.id)): LanguageId {
  const known = (id: string) => offered.find(item => item === id)
  if (setting !== 'system') return known(setting) ?? 'en'
  for (const tag of system) { const found = known(tag.toLowerCase().split('-')[0]); if (found) return found }
  return 'en'
}

/** Dates and numbers follow the language, always with the Gregorian calendar and the digits 0-9. */
export function localeFor(id: LanguageId, system: readonly string[]): string {
  const region = system.find(tag => tag.toLowerCase().split('-')[0] === id)
  return (region ?? id).split('-u-')[0] + '-u-ca-gregory-nu-latn'
}

export function setLanguage(id: LanguageId, texts: Messages, system: readonly string[] = []) {
  language = id
  messages = texts
  locale = localeFor(id, system)
  rules = new Intl.PluralRules(id)
  for (const listener of listeners) listener()
}
export const currentLanguage = () => language
export const dateLocale = () => locale
export const isRtl = () => language === 'ar'
export const onLanguage = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener) } }

export const formatNumber = (value: number) => value.toLocaleString(locale)

function template(key: string, values: Values | undefined): string {
  const pick = (found: string | Forms | undefined, plural: Intl.PluralRules) =>
    typeof found === 'string' || !found ? found : found[plural.select(Number(values?.count ?? 0))] ?? found.other
  return pick(messages[key], rules) ?? pick(english[key], englishRules) ?? key
}

// In a right-to-left sentence a path or title is kept in its own order by invisible isolation marks.
const shown = (value: string | number) => typeof value === 'number' ? formatNumber(value) : isRtl() ? '\u2068' + value + '\u2069' : value

export function t(key: TextKey, values?: Values): string {
  return template(key, values).replace(/\{(\w+)\}/g, (whole, name: string) => values && name in values ? shown(values[name]) : whole)
}

export interface Piece { tag: string; text: string }
/** Splits a text with simple tags such as <b>…</b> into pieces. `tag` is empty for plain text. */
export function pieces(key: TextKey, values?: Values): Piece[] {
  const out: Piece[] = []
  const text = template(key, values)
  const fill = (part: string) => part.replace(/\{(\w+)\}/g, (whole, name: string) => values && name in values ? shown(values[name]) : whole)
  let at = 0
  for (const found of text.matchAll(/<(\w+)>(.*?)<\/\1>/gs)) {
    if (found.index > at) out.push({ tag: '', text: fill(text.slice(at, found.index)) })
    out.push({ tag: found[1], text: fill(found[2]) })
    at = found.index + found[0].length
  }
  if (at < text.length) out.push({ tag: '', text: fill(text.slice(at)) })
  return out
}
