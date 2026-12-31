import { siBattledotnet, siEa, siEpicgames, siGogdotcom, siItchdotio, siSteam, siUbisoft } from 'simple-icons'
import { FolderOpen, Gamepad2, Joystick } from 'lucide-react'
import type { AchievementProvider } from '../shared/types'
import { PROVIDERS } from '../shared/achievements'

// Brand icons come from simple-icons (CC0). Stores without a brand icon in the
// installed version (Xbox, Amazon Games) fall back to a short text mark.
const brandPaths: Record<string, string> = {
  Steam: siSteam.path,
  'Epic Games': siEpicgames.path,
  GOG: siGogdotcom.path,
  'EA app': siEa.path,
  'Battle.net': siBattledotnet.path,
  Ubisoft: siUbisoft.path,
  'itch.io': siItchdotio.path
}

const textMarks: Record<string, string> = { Xbox: 'X', 'Amazon Games': 'a', Humble: 'H' }

const displayNames: Record<string, string> = {
  'Xbox / Microsoft Store': 'Xbox',
  'Ubisoft Connect': 'Ubisoft'
}

export function normalizeStoreName(name: string): string {
  return displayNames[name] ?? name
}

export function StoreIcon({ store, size = 12, className }: { store: string; size?: number; className?: string }) {
  const name = normalizeStoreName(store)
  const path = brandPaths[name]
  if (path) {
    return (
      <svg className={'store-icon ' + (className ?? '')} viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden="true" focusable="false">
        <path d={path} />
      </svg>
    )
  }
  if (name === 'Emulator') return <Gamepad2 className={'store-icon ' + (className ?? '')} size={size} aria-hidden="true" />
  if (name === 'Custom') return <FolderOpen className={'store-icon ' + (className ?? '')} size={size} aria-hidden="true" />
  const text = textMarks[name] ?? (name ? name[0].toUpperCase() : '•')
  return <span className={'store-icon store-icon-text ' + (className ?? '')} style={{ fontSize: Math.round(size * 0.9) }} aria-hidden="true">{text}</span>
}

export function ProviderIcon({ provider, size = 16, className }: { provider: AchievementProvider; size?: number; className?: string }) {
  if (PROVIDERS[provider]?.icon === 'steam') return <StoreIcon store="Steam" size={size} className={className} />
  if (PROVIDERS[provider]?.icon === 'gog') return <StoreIcon store="GOG" size={size} className={className} />
  return <Joystick className={'store-icon ' + (className ?? '')} size={size} strokeWidth={1.5} aria-hidden="true" />
}
