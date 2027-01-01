// Pure helpers for playtime that includes a store's figure (Steam or GOG). Tested by store-time.test.mjs
// (`npm run test:web`). The backend computes the numbers; this only formats and picks them.
import type { Game, PlaytimeSource, StoreTime } from './types'
import type { StoreAddition } from './sessions'
import { t } from './i18n.ts'

export function formatHours(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 1) return t('app.hoursNone')
  if (seconds < 60) return t('app.hoursUnderMinute')
  if (seconds < 3600) return t('app.hoursMinutes', { minutes: Math.round(seconds / 60) })
  const hours = Math.round(seconds / 360) / 10
  return t('app.hoursHours', { hours: Number.isInteger(hours) ? String(hours) : hours.toFixed(1) })
}

type Timed = Pick<Game, 'id' | 'playtimeSeconds' | 'playtimeMinutes'>

export const trackedSeconds = (game: Pick<Game, 'playtimeSeconds' | 'playtimeMinutes'>): number =>
  Math.max(0, game.playtimeSeconds ?? game.playtimeMinutes * 60)

export function effectiveSeconds(game: Timed, times: Readonly<Record<string, StoreTime>>): number {
  return Math.max(trackedSeconds(game), times[game.id]?.effectiveSeconds ?? 0)
}

export const effectiveMinutes = (game: Timed, times: Readonly<Record<string, StoreTime>>): number =>
  Math.floor(effectiveSeconds(game, times) / 60)

export function effectiveLastPlayed(game: Pick<Game, 'id' | 'lastPlayed'>, times: Readonly<Record<string, StoreTime>>): number {
  return Math.max(game.lastPlayed ?? 0, times[game.id]?.effectiveLastPlayed ?? 0)
}

export const sourceName = (source: PlaytimeSource | undefined): string => source === 'gog' ? 'GOG' : 'Steam'

export const addedLabel = (seconds: number, source: PlaytimeSource = 'steam'): string => t('app.addedFrom', { source: sourceName(source), time: formatHours(seconds) })

export function addedTooltip(entry: Pick<StoreAddition, 'storeSeconds' | 'trackedSeconds'> & { source?: PlaytimeSource }): string {
  const name = sourceName(entry.source)
  return t('app.addedTooltip', { source: name, reported: formatHours(entry.storeSeconds), recorded: formatHours(entry.trackedSeconds) })
}

export function additionOf(game: Pick<Game, 'id' | 'title'>, store: StoreTime | undefined): StoreAddition | null {
  if (!store || store.addedSeconds <= 0) return null
  return { gameId: game.id, gameTitle: game.title, source: store.source, seconds: store.addedSeconds, storeSeconds: store.seconds, trackedSeconds: store.trackedSeconds, syncedAt: store.syncedAt }
}

export type ActivityRow<S> = { kind: 'session'; session: S } | { kind: 'steam'; entry: StoreAddition }

export function mergeActivity<S extends { startedAt: number }>(sessions: readonly S[], entries: readonly StoreAddition[]): ActivityRow<S>[] {
  const pending = [...entries].sort((a, b) => b.syncedAt - a.syncedAt)
  const rows: ActivityRow<S>[] = []
  for (const session of sessions) {
    while (pending.length && pending[0].syncedAt >= session.startedAt) rows.push({ kind: 'steam', entry: pending.shift()! })
    rows.push({ kind: 'session', session })
  }
  for (const entry of pending) rows.push({ kind: 'steam', entry })
  return rows
}
