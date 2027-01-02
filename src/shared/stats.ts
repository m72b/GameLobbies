// Pure helpers for the Statistics view. Run the tests with `npm run test:web`.
// Months, days and years are local time and a session counts on the day it started, as in the play history.
import type { StatsGame, StatsTopGame } from './types'
import type { FinishedGame } from './backlog.ts'
import { dayKey } from './memories.ts'
import { dateLocale, t, type TextKey } from './i18n.ts'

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

export type SessionRow = readonly [number, number, number]

export const ratingStep = (index: number) => (index + 1) / 2

/** A rating or an average with one decimal, in the reader's number format. */
export function formatRating(value: number | undefined | null): string {
  if (value === undefined || value === null || !Number.isFinite(value)) return '–'
  return value.toLocaleString(dateLocale(), { minimumFractionDigits: 1, maximumFractionDigits: 1 })
}

const byTitle = (a: StatsGame, b: StatsGame) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' })
const bestFirst = (a: StatsGame, b: StatsGame) => (b.rating ?? -1) - (a.rating ?? -1) || b.seconds - a.seconds || byTitle(a, b)

/** Rated games, best first, then the most played, then by title. */
export const highestRated = (games: readonly StatsGame[]) => games.filter(game => game.rating !== undefined).sort(bestFirst)
export const gamesRated = (games: readonly StatsGame[], rating: number) => highestRated(games).filter(game => game.rating === rating)

/** Games released in a decade, best rated first and unrated last. */
export const decadeGames = (games: readonly StatsGame[], decade: number) =>
  games.filter(game => game.year !== undefined && game.year >= decade && game.year < decade + 10).sort(bestFirst)

export const finishedMoreThanOnce = (games: readonly StatsGame[]) =>
  games.filter(game => game.finished > 1).sort((a, b) => b.finished - a.finished || b.seconds - a.seconds || byTitle(a, b))

export interface MonthBar { year: number; month: number; seconds: number }

/** The last `count` months up to the one of `now`, oldest first, with the recorded time started in each. */
export function lastMonths(sessions: readonly SessionRow[], now: number, count = 12): MonthBar[] {
  const end = new Date(now)
  const bars: MonthBar[] = []
  for (let back = count - 1; back >= 0; back--) {
    const d = new Date(end.getFullYear(), end.getMonth() - back, 1)
    bars.push({ year: d.getFullYear(), month: d.getMonth(), seconds: 0 })
  }
  const first = bars[0]
  const index = (y: number, m: number) => (y - first.year) * 12 + m - first.month
  for (const [, startedAt, seconds] of sessions) {
    const d = new Date(startedAt)
    const i = index(d.getFullYear(), d.getMonth())
    if (i >= 0 && i < bars.length && seconds > 0) bars[i].seconds += seconds
  }
  return bars
}

/** The index of the largest value, or -1 when every value is 0. */
export function busiest(values: readonly number[]): number {
  let best = -1
  values.forEach((value, i) => { if (value > 0 && (best < 0 || value > values[best])) best = i })
  return best
}

export interface YearTaste { year: string; games: number; top: Array<{ name: string; count: number }> }

/** Per year, newest first: the top genres of the games played (sessions) or finished (dated completions) that year. */
export function tasteByYear(games: readonly StatsGame[], sessions: readonly SessionRow[], finished: readonly FinishedGame[], limit = 3): YearTaste[] {
  const years = new Map<string, Set<number>>()
  const add = (year: string, index: number | undefined) => {
    if (index === undefined || !games[index]?.genres.length) return
    let set = years.get(year)
    if (!set) years.set(year, set = new Set())
    set.add(index)
  }
  for (const [index, startedAt] of sessions) add(String(new Date(startedAt).getFullYear()), index)
  const indexOf = new Map(games.map((game, i) => [game.id, i]))
  for (const item of finished) if (item.date && /^\d{4}/.test(item.date)) add(item.date.slice(0, 4), indexOf.get(item.gameId))
  return [...years].sort((a, b) => b[0].localeCompare(a[0])).map(([year, set]) => {
    const counts = new Map<string, number>()
    for (const index of set) for (const genre of games[index].genres) counts.set(genre, (counts.get(genre) ?? 0) + 1)
    const top = [...counts].map(([name, count]) => ({ name, count })).sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)).slice(0, limit)
    return { year, games: set.size, top }
  })
}

/** The years with recorded time, newest first. */
export function calendarYears(sessions: readonly SessionRow[]): number[] {
  const years = new Set<number>()
  for (const [, startedAt, seconds] of sessions) if (seconds > 0) years.add(new Date(startedAt).getFullYear())
  return [...years].sort((a, b) => b - a)
}

/** Time per local day ("2026-03-05") in a year. */
export function dayTotals(sessions: readonly SessionRow[], year: number): Map<string, number> {
  const out = new Map<string, number>()
  const prefix = year + '-'
  for (const [, startedAt, seconds] of sessions) {
    if (seconds <= 0) continue
    const key = dayKey(startedAt)
    if (key.startsWith(prefix)) out.set(key, (out.get(key) ?? 0) + seconds)
  }
  return out
}

/** 0 for no play, else 1 to 4 by the share of the busiest day. */
export function shade(seconds: number, most: number): number {
  if (!(seconds > 0) || !(most > 0)) return 0
  return Math.min(4, Math.max(1, Math.ceil(seconds / most * 4)))
}

export const daysInMonth = (year: number, month: number) => new Date(year, month + 1, 0).getDate()

/** The games played on a day ("2026-03-05") or in a month ("2026-03"), most time first. */
export function playedIn(sessions: readonly SessionRow[], prefix: string): Array<{ index: number; seconds: number }> {
  const out = new Map<number, number>()
  for (const [index, startedAt, seconds] of sessions) if (seconds > 0 && dayKey(startedAt).startsWith(prefix)) out.set(index, (out.get(index) ?? 0) + seconds)
  return [...out].map(([index, seconds]) => ({ index, seconds })).sort((a, b) => b.seconds - a.seconds || a.index - b.index)
}

/** One or two letters for a studio's square. */
export function initials(name: string): string {
  const words = name.split(/[\s\-_/.,&:]+/).map(word => Array.from(word).filter(c => /[\p{L}\p{N}]/u.test(c)).join('')).filter(Boolean)
  const letters = words.length > 1 ? [Array.from(words[0])[0], Array.from(words[1])[0]] : words.length ? [Array.from(words[0])[0]] : ['?']
  return letters.join('').toLocaleUpperCase()
}

// IGDB's genre names as stored, and their texts.
const GENRES: Record<string, TextKey> = {
  'Adventure': 'stats.genreAdventure',
  'Arcade': 'stats.genreArcade',
  'Card & Board Game': 'stats.genreCard',
  'Fighting': 'stats.genreFighting',
  "Hack and slash/Beat 'em up": 'stats.genreHack',
  'Indie': 'stats.genreIndie',
  'MOBA': 'stats.genreMoba',
  'Music': 'stats.genreMusic',
  'Pinball': 'stats.genrePinball',
  'Platform': 'stats.genrePlatform',
  'Point-and-click': 'stats.genrePoint',
  'Puzzle': 'stats.genrePuzzle',
  'Quiz/Trivia': 'stats.genreQuiz',
  'Racing': 'stats.genreRacing',
  'Real Time Strategy (RTS)': 'stats.genreRts',
  'Role-playing (RPG)': 'stats.genreRpg',
  'Shooter': 'stats.genreShooter',
  'Simulator': 'stats.genreSimulator',
  'Sport': 'stats.genreSport',
  'Strategy': 'stats.genreStrategy',
  'Tactical': 'stats.genreTactical',
  'Turn-based strategy (TBS)': 'stats.genreTbs',
  'Visual Novel': 'stats.genreVisualNovel'
}

/** A well-known IGDB genre in the reader's language; any other name as it is stored. */
export const genreLabel = (name: string) => Object.prototype.hasOwnProperty.call(GENRES, name) ? t(GENRES[name]) : name
/** How strongly a country is shaded on the map, in percent of the accent: 0 with no games, the busiest gets 100,
 * and from 20 for one game on a square-root scale, so one big country doesn't make the others look alike. */
export function mapShare(games: number, most: number): number {
  if (!(games > 0)) return 0
  if (!(most > 1) || games >= most) return 100
  return Math.round(20 + 80 * (Math.sqrt(games) - 1) / (Math.sqrt(most) - 1))
}

const sameName = (a: string, b: string) => a.toLocaleLowerCase() === b.toLocaleLowerCase()

/** The games of a series, oldest release first, then by title. */
export const seriesGames = (games: readonly StatsGame[], name: string) =>
  games.filter(game => game.series.some(item => sameName(item, name))).sort((a, b) => (a.year ?? 9999) - (b.year ?? 9999) || byTitle(a, b))

/** The games made by developers from a country, most played first. */
export const countryGames = (games: readonly StatsGame[], code: number) =>
  games.filter(game => game.countries.includes(code)).sort((a, b) => b.seconds - a.seconds || byTitle(a, b))