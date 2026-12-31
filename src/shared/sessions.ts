// Play session history: types shared with the Rust `sessions` module, and pure helpers for the
// history view. Tested by sessions.test.mjs (`npm run test:web`).

import type { PlaySource } from './types'

export interface SessionShot { id: string; src: string }
export interface SessionEntry { id: number; gameId: string; gameTitle: string; startedAt: number; endedAt?: number; seconds: number; source: PlaySource; edited: boolean; interrupted: boolean; note?: string; screenshots: SessionShot[] }
export interface SessionCursor { startedAt: number; id: number }
export interface StoreAddition { gameId: string; gameTitle: string; source: 'steam' | 'gog'; seconds: number; storeSeconds: number; trackedSeconds: number; syncedAt: number }
export interface SessionPage { sessions: SessionEntry[]; next?: SessionCursor; storeEntries: StoreAddition[] }
export type ShareFormat = 'txt' | 'md'

export const MAX_NOTE_CHARS = 2000
export const MAX_SESSION_SCREENSHOTS = 24
export const MIN_START_MS = 946_684_800_000
export const MAX_SESSION_MS = 30 * 24 * 3_600_000

const pad = (value: number) => String(value).padStart(2, '0')

export function toLocalInput(ms: number): string {
  const d = new Date(ms)
  return d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate()) + 'T' + pad(d.getHours()) + ':' + pad(d.getMinutes())
}

export function fromLocalInput(value: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(value.trim())
  if (!m) return null
  const [year, month, day, hour, minute, second] = m.slice(1).map(part => Number(part ?? 0))
  const d = new Date(year, month - 1, day, hour, minute, second)
  if (d.getFullYear() !== year || d.getMonth() !== month - 1 || d.getDate() !== day) return null
  return d.getTime()
}

export function editProblem(startedAt: number | null, endedAt: number | null, now: number): string | null {
  if (startedAt === null || endedAt === null) return 'Enter a start and an end.'
  if (startedAt < MIN_START_MS) return 'The start must be after 1 January 2000.'
  if (endedAt <= startedAt) return 'The end must be after the start.'
  if (endedAt > now) return "The end can't be in the future."
  if (endedAt - startedAt < 1000) return 'A session must be at least one second long.'
  if (endedAt - startedAt > MAX_SESSION_MS) return 'A session can be at most 30 days long.'
  return null
}

export const durationSeconds = (startedAt: number, endedAt: number) => Math.max(0, Math.floor((endedAt - startedAt) / 1000))

export const noteLength = (note: string) => Array.from(note).length

export const utcOffsetMinutes = (ms: number) => -new Date(ms).getTimezoneOffset()

export function backloggdSearchUrl(title: string): string {
  const query = title.trim().slice(0, 200)
  return 'https://backloggd.com/search/games/' + encodeURIComponent(query)
}

export function formatRange(startedAt: number, endedAt: number | undefined, clock: (ms: number) => string): string {
  if (endedAt === undefined) return clock(startedAt) + ' – now'
  const startDay = new Date(startedAt); startDay.setHours(0, 0, 0, 0)
  const endDay = new Date(endedAt); endDay.setHours(0, 0, 0, 0)
  const days = Math.round((endDay.getTime() - startDay.getTime()) / 86_400_000)
  return clock(startedAt) + ' – ' + clock(endedAt) + (days > 0 ? ' (+' + days + (days === 1 ? ' day)' : ' days)') : '')
}

export const sourceLabel = (source: PlaySource) => source === 'launch' ? 'Launched from GameLobbies' : 'Detected'
