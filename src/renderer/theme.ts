// Applies the theme. The built-in theme always shows today's values, even where an older default is
// persisted.

import type { Settings, ThemeTokens } from '../shared/types'
import { defaultBackground, defaultTheme } from '../shared/defaults'
import { gridMetrics } from '../shared/density'
import { appearanceColors } from '../shared/appearance'
import { coverUrl } from './lobby-api'
import { useSyncExternalStore } from 'react'

export function effectiveTheme(stored: ThemeTokens): ThemeTokens {
  return stored.name === defaultTheme.name ? { ...defaultTheme, hover: stored.hover, backgroundImage: stored.backgroundImage } : stored
}

// A wallpaper whose file is gone falls back to the theme background. Only a failed load finds that out.
let missingImage = ''
let probed = ''
let current: { stored: ThemeTokens; settings?: Settings } | null = null
const watchers = new Set<() => void>()
const setMissing = (name: string) => { if (missingImage !== name) { missingImage = name; watchers.forEach(run => run()) } }

export const useWallpaperMissing = () => useSyncExternalStore(run => { watchers.add(run); return () => { watchers.delete(run) } }, () => missingImage !== '' && missingImage === current?.settings?.background.image)

function wallpaperUrl(name: string) {
  if (!name || name === missingImage) return null
  const url = coverUrl('lobby-cover://' + name)
  if (probed !== name) {
    probed = name
    const image = new Image()
    image.onerror = () => { if (probed !== name) return; setMissing(name); if (current) applyTheme(current.stored, current.settings) }
    image.src = url
  }
  return url
}

export function applyTheme(stored: ThemeTokens, settings?: Settings) {
  current = { stored, settings }
  const theme = effectiveTheme(stored)
  const root = document.documentElement
  root.style.setProperty('--bg', theme.bg)
  root.style.setProperty('--surface', theme.surface)
  root.style.setProperty('--surface-2', theme.surface2)
  root.style.setProperty('--text', theme.text)
  root.style.setProperty('--muted', theme.muted)
  root.style.setProperty('--radius', theme.radius)
  root.style.setProperty('--gap', theme.gap)
  root.style.setProperty('--font', theme.font)
  const grid = gridMetrics(theme.gap, settings?.gridDensity)
  root.style.setProperty('--grid-gap', grid.gap + 'px')
  root.style.setProperty('--row-gap', grid.rowGap + 'px')
  root.style.setProperty('--title-gap', grid.titleGap + 'px')
  root.style.setProperty('--subtitle-gap', grid.subtitleGap + 'px')

  const chosen = settings?.background ?? defaultBackground
  const colors = appearanceColors(theme, settings?.accentColor ?? 'theme', chosen, chosen.kind === 'image' ? wallpaperUrl(chosen.image) : null)
  root.style.setProperty('--accent', colors.accent)
  root.style.setProperty('--on-accent', colors.onAccent)
  root.style.setProperty('--ok', colors.ok)
  if (colors.backdrop) { root.style.setProperty('--backdrop', colors.backdrop); root.dataset.backdrop = 'custom' }
  else { root.style.removeProperty('--backdrop'); delete root.dataset.backdrop }

  let background = 'none'
  try {
    const url = new URL(theme.backgroundImage || '')
    if (url.protocol === 'https:') background = 'url("' + url.href.replace(/["\\\r\n]/g, '') + '")'
  } catch {  }
  root.style.setProperty('--background-image', background)
  root.dataset.hover = theme.hover
  if (settings) root.dataset.animations = settings.animations ? 'on' : 'off'
}
