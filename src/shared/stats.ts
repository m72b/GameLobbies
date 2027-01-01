// Pure helpers for the Statistics view. Run the tests with `npm run test:web`.
import type { StatsTopGame } from './types'
import { t } from './i18n.ts'

export function formatPercent(value: number | undefined | null): string {
  if (value === undefined || value === null || !Number.isFinite(value) || value <= 0) return '0%'
  if (value < 0.1) return '<0.1%'
  const rounded = Math.min(100, Math.round(value * 10) / 10)
  return (Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1)) + '%'
}

export function barWidth(part: number, whole: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(whole) || part <= 0 || whole <= 0) return 0
  return Math.min(100, Math.max(1, (part / whole) * 100))
}

export type TopSortKey = 'title' | 'seconds'
export type SortDirection = 'asc' | 'desc'

export function sortTop(rows: readonly StatsTopGame[], key: TopSortKey, direction: SortDirection): StatsTopGame[] {
  const byTitle = (a: StatsTopGame, b: StatsTopGame) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' })
  const sign = direction === 'asc' ? 1 : -1
  return [...rows].sort((a, b) => key === 'title' ? sign * byTitle(a, b) : sign * (a.seconds - b.seconds) || byTitle(a, b))
}

export const defaultDirection = (key: TopSortKey): SortDirection => key === 'title' ? 'asc' : 'desc'

export function storeHint(sources: readonly string[]): string {
  const list = sources.filter(Boolean)
  if (!list.length) return ''
  const names = list.length === 1 ? list[0] : t('stats.listAnd', { head: list.slice(0, -1).join(', '), last: list[list.length - 1] })
  return t('stats.includesPlaytime', { names })
}

export function playtimeBreakdown(row: Pick<StatsTopGame, 'seconds' | 'trackedSeconds' | 'storeSeconds' | 'storeSource'>, format: (seconds: number) => string): string {
  const parts = [t('stats.tracked', { time: format(row.trackedSeconds) })]
  if (row.storeSeconds !== undefined) {
    parts.push(t('stats.storeReports', { store: row.storeSource ?? t('stats.store'), time: format(row.storeSeconds) }))
    parts.push(t('stats.counted', { time: format(row.seconds) }))
  }
  return parts.join('\n')
}
