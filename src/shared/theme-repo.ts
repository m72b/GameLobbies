// Pure helpers for the theme repository card.
// Tested by theme-repo.test.mjs (`npm run test:web`; Node strips the TypeScript types).

export const defaultThemeIndexUrl = 'https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/index.json'

const HEX = /^#(?:[\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/i

export const isHexColor = (value: unknown): value is string => typeof value === 'string' && HEX.test(value)

interface Palette { bg: string; surface: string; surface2: string; accent: string; text: string }

/** The colours a card shows, in order; anything that is not a hex colour is left out. */
export function swatchColors(theme: Partial<Palette> | undefined): string[] {
  if (!theme) return []
  return [theme.bg, theme.surface, theme.surface2, theme.accent, theme.text].filter(isHexColor)
}

/** A saved index address, or the default when nothing usable is saved. */
export function indexUrlOrDefault(saved: string | null | undefined): string {
  const value = (saved ?? '').trim()
  return /^https:\/\//i.test(value) && value.length <= 2048 ? value : defaultThemeIndexUrl
}

/** What is sent to the backend: nothing for the default index, so it can change on the server side. */
export const indexUrlToSend = (value: string): string | null => {
  const url = value.trim()
  return url === '' || url === defaultThemeIndexUrl ? null : url
}

/** Whether the applied theme came from this file. */
export function isApplied(themeUrl: string | undefined, file: string): boolean {
  if (!themeUrl) return false
  try { return new URL(themeUrl).pathname.split('/').pop() === file } catch { return false }
}
