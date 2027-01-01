// Applies the theme. The built-in theme always shows today's values, even where an older default is
// persisted.

import type { Settings, ThemeTokens } from '../shared/types'
import { defaultBackground, defaultLogo, defaultTheme } from '../shared/defaults'
import { gridMetrics } from '../shared/density'
import { appearanceColors, logoLook } from '../shared/appearance'
import { coverUrl } from './lobby-api'
import { useSyncExternalStore } from 'react'

export function effectiveTheme(stored: ThemeTokens): ThemeTokens {
  return stored.name === defaultTheme.name ? { ...defaultTheme, hover: stored.hover, backgroundImage: stored.backgroundImage } : stored
}

// A picture whose file is gone falls back to the theme background (wallpaper) or to Match accent (logo). Only a
// failed load finds that out.
let current: { stored: ThemeTokens; settings?: Settings } | null = null
const watchers = new Set<() => void>()

function watchPicture(image: (settings: Settings) => string) {
  let missingImage = ''
  let probed = ''
  return {
    use: () => useSyncExternalStore(run => { watchers.add(run); return () => { watchers.delete(run) } }, () => missingImage !== '' && !!current?.settings && missingImage === image(current.settings)),
    url(name: string) {
      if (!name || name === missingImage) return null
      const url = coverUrl('lobby-cover://' + name)
      if (probed !== name) {
        probed = name
        const picture = new Image()
        picture.onerror = () => {
          if (probed !== name) return
          missingImage = name
          watchers.forEach(run => run())
          if (current) applyTheme(current.stored, current.settings)
        }
        picture.src = url
      }
      return url
    }
  }
}

const wallpaperWatch = watchPicture(settings => settings.background.image)
const logoWatch = watchPicture(settings => settings.logo.image)
export const useWallpaperMissing = wallpaperWatch.use
export const useLogoMissing = logoWatch.use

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
  const colors = appearanceColors(theme, settings?.accentColor ?? 'theme', chosen, chosen.kind === 'image' ? wallpaperWatch.url(chosen.image) : null)
  root.style.setProperty('--accent', colors.accent)
  root.style.setProperty('--on-accent', colors.onAccent)
  root.style.setProperty('--ok', colors.ok)
  const logo = settings?.logo ?? defaultLogo
  const logoColors = logoLook(theme, colors.accent, logo, logo.kind === 'image' ? logoWatch.url(logo.image) : null)
  root.style.setProperty('--logo', logoColors.fill)
  root.style.setProperty('--logo-mark', logoColors.mark)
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
