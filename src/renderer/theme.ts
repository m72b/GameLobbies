// Applies the theme. The built-in theme always shows today's values, even where an older default is
// persisted.

import type { Settings, ThemeTokens } from '../shared/types'
import { defaultTheme } from '../shared/defaults'
import { gridMetrics } from '../shared/density'

export function effectiveTheme(stored: ThemeTokens): ThemeTokens {
  return stored.name === defaultTheme.name ? { ...defaultTheme, hover: stored.hover, backgroundImage: stored.backgroundImage } : stored
}

export function applyTheme(stored: ThemeTokens, settings?: Settings) {
  const theme = effectiveTheme(stored)
  const root = document.documentElement
  root.style.setProperty('--bg', theme.bg)
  root.style.setProperty('--surface', theme.surface)
  root.style.setProperty('--surface-2', theme.surface2)
  root.style.setProperty('--accent', theme.accent)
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

  let background = 'none'
  try {
    const url = new URL(theme.backgroundImage || '')
    if (url.protocol === 'https:') background = 'url("' + url.href.replace(/["\\\r\n]/g, '') + '")'
  } catch {  }
  root.style.setProperty('--background-image', background)
  root.dataset.hover = theme.hover
  if (settings) root.dataset.animations = settings.animations ? 'on' : 'off'
}
