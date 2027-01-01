// The language on screen: loads its texts, sets the reading direction, and redraws the app when it changes.

import { Fragment, useSyncExternalStore, type ReactNode } from 'react'
import { currentLanguage, isRtl, onLanguage, pickLanguage, pieces, setLanguage, type LanguageId, type Messages, type TextKey, type Values } from '../shared/i18n'

const loaders: Partial<Record<LanguageId, () => Promise<{ default: unknown }>>> = {
  en: () => import('../shared/locales/en.json')
}

const REMEMBERED = 'gamelobbies.language'
let wanted: LanguageId = 'en'

/** Shows the language of a setting. If its texts can't be loaded the current language stays. */
export async function applyLanguage(setting: string) {
  const id = pickLanguage(setting, navigator.languages)
  wanted = id
  const texts = (await loaders[id]?.())?.default as Messages | undefined
  if (wanted !== id || !texts) return
  setLanguage(id, texts, navigator.languages)
  document.documentElement.lang = id
  document.documentElement.dir = isRtl() ? 'rtl' : 'ltr'
  localStorage.setItem(REMEMBERED, setting)
}

/** The setting of the last run, so the first screen already has the right language. */
export const rememberedLanguage = () => localStorage.getItem(REMEMBERED) ?? 'system'

export const useLanguage = () => useSyncExternalStore(onLanguage, currentLanguage)

/** A text with simple tags: `<T id={key} tags={{ b: text => <b>{text}</b> }} />`. */
export function T({ id, values, tags }: { id: TextKey; values?: Values; tags: Record<string, (text: string) => ReactNode> }) {
  useLanguage()
  return <>{pieces(id, values).map((piece, index) => <Fragment key={index}>{tags[piece.tag]?.(piece.text) ?? piece.text}</Fragment>)}</>
}
