// Grid density: how much room the library grid leaves between and under the cards.
// Tested by density.test.mjs (`npm run test:web`; Node strips the TypeScript types).
import { t } from './i18n.ts'

export const gridDensities = ['comfortable', 'default', 'compact'] as const
export type GridDensity = typeof gridDensities[number]

export const gridDensityLabels: Record<GridDensity, string> = {
  get comfortable() { return t('settings.densityComfortable') },
  get default() { return t('settings.densityDefault') },
  get compact() { return t('settings.densityCompact') }
}

export interface GridMetrics {
  /** Space between cards, in px. */
  gap: number
  /** Space under each row of cards. */
  rowGap: number
  /** Space between a poster and its title. */
  titleGap: number
  /** Space between the title and the line under it. */
  subtitleGap: number
}

const FALLBACK_GAP = 16
const MAX_GAP = 64
const MIN_GAP = 6

export const isGridDensity = (value: unknown): value is GridDensity => gridDensities.includes(value as GridDensity)

/** The theme's gap in px ("16px"); a value that is not one falls back to the built-in 16. */
export function themeGapPx(raw: string | undefined): number {
  const match = /^(\d{1,3})px$/.exec((raw ?? '').trim())
  return match ? Number(match[1]) : FALLBACK_GAP
}

/** Default keeps today's spacing exactly; the other two scale the theme's own gap. */
export function gridMetrics(themeGap: string | undefined, density: GridDensity | undefined): GridMetrics {
  const base = themeGapPx(themeGap)
  if (density === 'comfortable') return { gap: Math.min(MAX_GAP, Math.round(base * 1.25)), rowGap: 32, titleGap: 10, subtitleGap: 4 }
  if (density === 'compact') return { gap: Math.max(Math.min(MIN_GAP, base), Math.round(base * 0.6)), rowGap: 14, titleGap: 6, subtitleGap: 2 }
  return { gap: Math.min(MAX_GAP, base), rowGap: 24, titleGap: 8, subtitleGap: 4 }
}

/** How many cards fit in a row. */
export function gridColumns(width: number, posterWidth: number, gap: number): number {
  return Math.max(2, Math.floor(width / (posterWidth + gap)))
}

/** The height the grid guesses for a row before it is measured. */
export function estimateRowHeight(posterWidth: number, metrics: GridMetrics): number {
  return Math.round(posterWidth * 1.5) + 40 + metrics.rowGap + metrics.titleGap
}
