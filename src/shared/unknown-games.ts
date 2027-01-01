// Helpers for programs noticed as games: ordering and wording.

import type { UnknownGame } from './types'
import { t } from './i18n.ts'

export function formatPlayed(seconds: number): string {
  const total = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  if (total < 60) return t('app.playedUnderMinute')
  if (total < 3600) return t('app.playedMinutes', { minutes: Math.floor(total / 60) })
  return t('app.playedHours', { hours: String(Math.floor(total / 3600)), minutes: Math.floor((total % 3600) / 60) })
}

export function orderUnknownGames(list: readonly UnknownGame[]): UnknownGame[] {
  return [...list].sort((a, b) => Number(b.running) - Number(a.running) || b.seconds - a.seconds || b.startedAt - a.startedAt || a.id.localeCompare(b.id))
}

export function pickUnknownGame(list: readonly UnknownGame[]): { game: UnknownGame; more: number } | null {
  const ordered = orderUnknownGames(list)
  return ordered.length ? { game: ordered[0], more: ordered.length - 1 } : null
}

export interface UnknownGameText {
  heading: string
  detail: string
  action: 'add' | 'scan'
  actionLabel: string
}

export function unknownGameText(game: UnknownGame, scanMissed = false): UnknownGameText {
  if (game.kind === 'store') {
    return {
      heading: game.running ? t('app.unknownPlaying', { title: game.title }) : t('app.unknownPlayed', { title: game.title, time: formatPlayed(game.seconds) }),
      detail: scanMissed
        ? t('app.unknownScanMissed')
        : t('app.unknownStoreGame'),
      action: 'scan',
      actionLabel: t('app.scanLibraries')
    }
  }
  if (game.running) {
    return {
      heading: t('app.unknownPlaying', { title: game.title }),
      detail: game.seconds >= 60
        ? t('app.unknownAddSoFar', { time: formatPlayed(game.seconds) })
        : t('app.unknownAddTrack'),
      action: 'add',
      actionLabel: t('app.addToLibrary')
    }
  }
  return {
    heading: t('app.unknownPlayed', { title: game.title, time: formatPlayed(game.seconds) }),
    detail: t('app.unknownAddKeep'),
    action: 'add',
    actionLabel: t('app.addToLibrary')
  }
}

export function moreText(more: number): string {
  return more > 0 ? t('app.unknownMore', { count: more }) : ''
}

export function neverAskNotice(title: string): string {
  return t('app.unknownNeverAsk', { title })
}
