// Color rules for a chosen accent and background: text stays readable whatever is picked.

import { t } from './i18n.ts'
import type { AppBackground, ThemeTokens } from './types'

export const MIN_CONTRAST = 4.5
export const DARK_TEXT = '#0f1410'
export const LIGHT_TEXT = '#ffffff'
export const OK_GREEN = '#75d18a'
export const DIM_RANGE = { min: 65, max: 95, readable: 85 } as const

export const accentPresets = [
  { get name() { return t('settings.accentGreen') }, color: '#75d18a' },
  { get name() { return t('settings.accentTeal') }, color: '#4fd1c5' },
  { get name() { return t('settings.accentBlue') }, color: '#6cb6ff' },
  { get name() { return t('settings.accentViolet') }, color: '#b79cff' },
  { get name() { return t('settings.accentPink') }, color: '#f48fb1' },
  { get name() { return t('settings.accentCoral') }, color: '#ff8a75' },
  { get name() { return t('settings.accentOrange') }, color: '#f5a35c' },
  { get name() { return t('settings.accentYellow') }, color: '#e8c95a' }
] as const

type Rgb = [number, number, number]

export const isHexColor = (value: string) => /^#[0-9a-f]{6}$/i.test(value)

// Themes may use #rgb or #rrggbbaa; the alpha is left out, as text is measured against the solid color.
function parse(hex: string): Rgb {
  const digits = hex.replace('#', '')
  const full = digits.length < 6 ? [...digits].map(d => d + d).join('') : digits
  const part = (at: number) => parseInt(full.slice(at, at + 2), 16) || 0
  return [part(0), part(2), part(4)]
}

const toHex = (rgb: Rgb) => '#' + rgb.map(v => Math.round(v).toString(16).padStart(2, '0')).join('')

function luminance(hex: string) {
  const [r, g, b] = parse(hex).map(v => v / 255).map(v => v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrast(a: string, b: string) {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y)
  return (high + 0.05) / (low + 0.05)
}

function mix(from: string, to: string, amount: number) {
  const a = parse(from), b = parse(to)
  return toHex([0, 1, 2].map(i => a[i] + (b[i] - a[i]) * amount) as Rgb)
}

// The smallest step from `color` toward `toward` that reads well against `against`.
function moveUntilReadable(color: string, toward: string, against: string) {
  for (let step = 0; step <= 50; step++) {
    const next = step === 0 ? color.toLowerCase() : mix(color, toward, step / 50)
    if (contrast(next, against) >= MIN_CONTRAST) return next
  }
  return toward
}

export const onColor = (color: string) => contrast(color, DARK_TEXT) >= contrast(color, LIGHT_TEXT) ? DARK_TEXT : LIGHT_TEXT

export function readableAccent(color: string, theme: Pick<ThemeTokens, 'text' | 'surface2'>) {
  const shown = moveUntilReadable(color, theme.text, theme.surface2)
  return { color: shown, adjusted: shown !== color.toLowerCase() }
}

// --text-2 in styles.css. Small text uses it over a chosen background, so it has to stay readable too.
const SECONDARY_TEXT = '#a1a1a6'

export const isDarkTheme = (text: string) => luminance(text) > 0.18

export function readableBackground(color: string, text: string) {
  const dark = isDarkTheme(text)
  const forText = moveUntilReadable(color, dark ? '#000000' : '#ffffff', text)
  const shown = dark ? moveUntilReadable(forText, '#000000', SECONDARY_TEXT) : forText
  return { color: shown, adjusted: shown !== color.toLowerCase() }
}

export interface AppearanceColors { accent: string; onAccent: string; ok: string; accentAdjusted: boolean; backgroundAdjusted: boolean; backdrop: string | null }

// `backdrop` is the CSS background, or null for the theme's own look. `wallpaper` is the picture's address,
// or null when there is none to show.
export function appearanceColors(theme: ThemeTokens, accentColor: string, background: AppBackground, wallpaper: string | null): AppearanceColors {
  const own = isHexColor(accentColor) ? readableAccent(accentColor, theme) : null
  const accent = own?.color ?? theme.accent
  const first = readableBackground(background.color, theme.text)
  const second = readableBackground(background.color2, theme.text)
  let backdrop: string | null = null
  if (background.kind === 'solid') backdrop = first.color
  if (background.kind === 'gradient') backdrop = `linear-gradient(${background.angle}deg,${first.color},${second.color})`
  if (background.kind === 'image' && wallpaper) {
    const shade = `color-mix(in srgb,${theme.bg} ${background.dim}%,transparent)` // i18n-same
    backdrop = `linear-gradient(${shade},${shade}),url("${wallpaper.replace(/["\\\r\n]/g, '')}") center/cover no-repeat ${theme.bg}`
  }
  return {
    accent,
    onAccent: own ? onColor(accent) : DARK_TEXT,
    ok: own ? readableAccent(OK_GREEN, theme).color : accent,
    accentAdjusted: own?.adjusted ?? false,
    backgroundAdjusted: background.kind === 'solid' ? first.adjusted : background.kind === 'gradient' && (first.adjusted || second.adjusted),
    backdrop
  }
}
