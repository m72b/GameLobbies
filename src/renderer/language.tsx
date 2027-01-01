// The language on screen: loads its texts, sets the reading direction, and redraws the app when it changes.

import { Fragment, useSyncExternalStore, type ReactNode } from 'react'
import { LANGUAGES, currentLanguage, isRtl, onLanguage, pickLanguage, pieces, setLanguage, t, type LanguageId, type Messages, type TextKey, type Values } from '../shared/i18n'
import { setMessages, type MessageTable } from '../shared/messages'
import type { Settings } from '../shared/types'

const loaders: Record<LanguageId, () => Promise<{ default: unknown }>> = {
  en: () => import('../shared/locales/en.json'),
  ar: () => import('../shared/locales/ar.json'),
  es: () => import('../shared/locales/es.json'),
  fr: () => import('../shared/locales/fr.json')
}

// messages made in Rust, in the same languages (English stays as Rust wrote it)
const messageLoaders: Partial<Record<LanguageId, () => Promise<{ default: unknown }>>> = {
  ar: () => import('../shared/locales/messages/ar.json'),
  es: () => import('../shared/locales/messages/es.json'),
  fr: () => import('../shared/locales/messages/fr.json')
}

const REMEMBERED = 'gamelobbies.language'
let wanted: LanguageId = 'en'

/** Shows the language of a setting. If its texts can't be loaded the current language stays. */
export async function applyLanguage(setting: string) {
  const id = pickLanguage(setting, navigator.languages)
  wanted = id
  const texts = (await loaders[id]()).default as Messages
  const table = messageLoaders[id] ? ((await messageLoaders[id]!()).default as MessageTable) : null
  if (wanted !== id) return
  setMessages(id, table)
  setLanguage(id, texts, navigator.languages)
  document.documentElement.lang = id
  document.documentElement.dir = isRtl() ? 'rtl' : 'ltr'
  localStorage.setItem(REMEMBERED, setting)
}

/** The setting of the last run, so the first screen already has the right language. */
export const rememberedLanguage = () => localStorage.getItem(REMEMBERED) ?? 'system'

export const useLanguage = () => useSyncExternalStore(onLanguage, currentLanguage)

/** The language choice of Settings and the first-time setup. */
export function LanguageRow({ value, onChange }: { value: Settings['language']; onChange(next: Settings['language']): void }) {
  return <label className="setting-row"><span><b>{t('settings.language')}</b><small className="setting-help">{t('settings.languageHelp')}</small></span><select value={value} aria-label={t('settings.language')} onChange={event => onChange(event.target.value as Settings['language'])}>
    <option value="system">{t('settings.languageSystem')}</option>
    {LANGUAGES.map(item => <option key={item.id} value={item.id} lang={item.id}>{item.beta ? t('settings.languageBeta', { name: item.name }) : item.name}</option>)}
  </select></label>
}

/** A text with simple tags: `<T id={key} tags={{ b: text => <b>{text}</b> }} />`. */
export function T({ id, values, tags }: { id: TextKey; values?: Values; tags: Record<string, (text: string) => ReactNode> }) {
  useLanguage()
  return <>{pieces(id, values).map((piece, index) => <Fragment key={index}>{tags[piece.tag]?.(piece.text) ?? piece.text}</Fragment>)}</>
}
