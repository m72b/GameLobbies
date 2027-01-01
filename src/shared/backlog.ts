// Game statuses, the completion history and which hours count for it.
// Tested by backlog.test.mjs.
import { dayKey } from './memories.ts'
import { t } from './i18n.ts'

export type GameStatus = 'backlog' | 'playing' | 'completed' | 'shelved' | 'abandoned'
export type Outcome = 'completed' | 'shelved' | 'abandoned'
export interface StatusEntry { gameId: string; status: GameStatus }
export interface CompletionInput { outcome: Outcome; date: string | null; sessionId: number | null; finishSeconds: number | null; full: boolean; note: string }
export interface Completion extends CompletionInput { id: number }
export interface GameBacklog { status: GameStatus | null; completions: Completion[] }
export interface FinishSession { id: number; startedAt: number; endedAt: number | null; seconds: number }
export interface FinishInfo { sessions: FinishSession[]; trackedSeconds: number; storeSeconds: Record<string, number> }
export interface FinishedGame { id: number; gameId: string; title: string; date: string | null; finishSeconds: number | null; full: boolean }

export const STATUSES: readonly GameStatus[] = ['playing', 'backlog', 'completed', 'shelved', 'abandoned']
export const OUTCOMES: readonly Outcome[] = ['completed', 'shelved', 'abandoned']
export const STATUS_NAMES: Record<GameStatus, string> = {
  get backlog() { return t('game.statusBacklog') },
  get playing() { return t('game.statusPlaying') },
  get completed() { return t('game.statusCompleted') },
  get shelved() { return t('game.statusShelved') },
  get abandoned() { return t('game.statusAbandoned') }
}
export const MAX_COMPLETION_NOTE = 2000

export const isFinished = (status: GameStatus | null | undefined): status is Outcome => !!status && (OUTCOMES as readonly string[]).includes(status)

const FILTER_PREFIX = 'status-view:'
export const statusFilter = (status: GameStatus) => FILTER_PREFIX + status
export function filterStatus(filter: string): GameStatus | undefined {
  const status = filter.startsWith(FILTER_PREFIX) ? filter.slice(FILTER_PREFIX.length) : ''
  return STATUSES.find(item => item === status)
}

/** The statuses that have games among the shown ones, in menu order. */
export function statusCounts(entries: readonly StatusEntry[], shownIds: ReadonlySet<string>): Array<{ status: GameStatus; count: number }> {
  return STATUSES.map(status => ({ status, count: entries.filter(entry => entry.status === status && shownIds.has(entry.gameId)).length })).filter(item => item.count > 0)
}

export type HoursChoice = 'page' | 'gamelobbies' | 'steam' | 'gog' | 'steam+gog' | 'own'
export interface HoursOption { id: HoursChoice; name: string; seconds: number | null }

/** Only sources that have hours for the game. GameLobbies and store hours are never added together. */
export function hoursOptions(info: Pick<FinishInfo, 'trackedSeconds' | 'storeSeconds'>): HoursOption[] {
  const tracked = Math.max(0, info.trackedSeconds)
  const steam = Math.max(0, info.storeSeconds.steam ?? 0)
  const gog = Math.max(0, info.storeSeconds.gog ?? 0)
  const out: HoursOption[] = [{ id: 'page', name: t('game.hoursPage'), seconds: Math.max(tracked, ...Object.values(info.storeSeconds)) }]
  if (tracked > 0) out.push({ id: 'gamelobbies', name: t('game.hoursGameLobbies'), seconds: tracked })
  if (steam > 0) out.push({ id: 'steam', name: t('game.hoursSteam'), seconds: steam })
  if (gog > 0) out.push({ id: 'gog', name: t('game.hoursGog'), seconds: gog })
  if (steam > 0 && gog > 0) out.push({ id: 'steam+gog', name: t('game.hoursSteamGog'), seconds: steam + gog })
  out.push({ id: 'own', name: t('game.hoursOwn'), seconds: null })
  return out
}

/** Hours typed by the user, with a dot or a comma. Null when it isn't a usable number. */
export function parseHours(text: string): number | null {
  const clean = text.trim().replace(',', '.')
  if (!/^\d{1,6}(\.\d{1,2})?$/.test(clean)) return null
  return Math.round(Number(clean) * 3600)
}
export const hoursText = (seconds: number) => String(Math.round(seconds / 36) / 100)

/** When the game was finished: at the end of a session, on a day, or unknown. */
export type FinishMoment = { kind: 'session'; id: number } | { kind: 'day'; day: string } | { kind: 'unknown' }

export const sessionDay = (session: FinishSession) => dayKey(session.endedAt ?? session.startedAt)

/** Tracked play after the finish. Older hours without a date count as played before it. */
export function secondsAfter(sessions: readonly FinishSession[], moment: FinishMoment): number {
  const sum = (list: readonly FinishSession[]) => list.reduce((total, item) => total + Math.max(0, item.seconds), 0)
  if (moment.kind === 'day') return moment.day ? sum(sessions.filter(item => dayKey(item.startedAt) > moment.day)) : 0
  if (moment.kind === 'unknown') return 0
  const last = sessions.find(item => item.id === moment.id)
  return last ? sum(sessions.filter(item => item.startedAt > last.startedAt)) : 0
}

export const finishSeconds = (total: number | null, sessions: readonly FinishSession[], moment: FinishMoment): number | null =>
  total === null ? null : Math.max(0, total - secondsAfter(sessions, moment))

export interface HoursMemory { all: HoursChoice; games: Record<string, HoursChoice> }
const CHOICES: readonly HoursChoice[] = ['page', 'gamelobbies', 'steam', 'gog', 'steam+gog', 'own']
const isChoice = (value: unknown): value is HoursChoice => (CHOICES as readonly unknown[]).includes(value)

export function parseHoursMemory(text: string | null): HoursMemory {
  const out: HoursMemory = { all: 'page', games: {} }
  try {
    const value = JSON.parse(text ?? '{}') as { all?: unknown; games?: unknown }
    if (isChoice(value?.all) && value.all !== 'own') out.all = value.all
    if (value?.games && typeof value.games === 'object') for (const [id, choice] of Object.entries(value.games)) if (isChoice(choice)) out.games[id] = choice
  } catch { /* the default is used */ }
  return out
}

/** The remembered choice of this game, else the usual one, else the default when that source has no hours here. */
export function startingChoice(memory: HoursMemory, gameId: string, options: readonly HoursOption[]): HoursChoice {
  const has = (choice: HoursChoice | undefined) => !!choice && options.some(item => item.id === choice)
  const own = Object.prototype.hasOwnProperty.call(memory.games, gameId) ? memory.games[gameId] : undefined
  return has(own) ? own! : has(memory.all) ? memory.all : 'page'
}

export function rememberChoice(memory: HoursMemory, gameId: string, choice: HoursChoice, forAll: boolean): HoursMemory {
  return { all: forAll && choice !== 'own' ? choice : memory.all, games: { ...memory.games, [gameId]: choice } }
}

export interface FinishedYear { year: string; games: FinishedGame[] }
/** Completions by year, newest first; entries without a date come last under an empty year. */
export function byYear(list: readonly FinishedGame[]): FinishedYear[] {
  const years = new Map<string, FinishedGame[]>()
  for (const item of list) { const year = item.date?.slice(0, 4) ?? ''; years.set(year, [...(years.get(year) ?? []), item]) }
  return [...years].map(([year, games]) => ({ year, games })).sort((a, b) => a.year === '' ? 1 : b.year === '' ? -1 : b.year.localeCompare(a.year))
}
