import type { BackloggdEntry, BackloggdGame, BackloggdStatus, PastSession } from './types'

/** The most entries the backend keeps and the card shows. */
export const MAX_ENTRIES = 50

/** Longest address or slug the field takes. */
export const MAX_PAGE_CHARS = 300

/** A play time in minutes as "45 min", "1h 20m" or "less than a minute". */
export function formatMinutes(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes < 1) return 'less than a minute'
  const whole = Math.floor(minutes)
  if (whole < 60) return whole + ' min'
  return Math.floor(whole / 60) + 'h ' + (whole % 60) + 'm'
}

/** "2026-12-30" as a local date such as "Dec 30, 2026". Anything else is returned as it came. */
export function formatDay(day: string, locale?: string): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day)
  if (!match) return day
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]))
  if (Number.isNaN(date.getTime()) || date.getMonth() !== Number(match[2]) - 1 || date.getDate() !== Number(match[3])) return day
  return date.toLocaleDateString(locale, { month: 'short', day: 'numeric', year: 'numeric' })
}

/** Newest first, at most `MAX_ENTRIES`. The input is not reordered. */
export function orderEntries(entries: readonly BackloggdEntry[]): BackloggdEntry[] {
  return entries.map((entry, index) => ({ entry, index }))
    .sort((a, b) => b.entry.updatedAt - a.entry.updatedAt || a.index - b.index)
    .slice(0, MAX_ENTRIES)
    .map(item => item.entry)
}

export type EntryTone = 'neutral' | 'ok' | 'problem' | 'action'

/** The state of an entry in words, and how it is shown. */
export function entryStateText(entry: BackloggdEntry): { label: string; tone: EntryTone } {
  switch (entry.state) {
    case 'waiting': return { label: 'Waiting', tone: 'neutral' }
    case 'sending': return { label: entry.message ? 'Checking' : 'Saving…', tone: 'neutral' }
    case 'sent': return { label: entry.first ? 'Logged · First session' : 'Logged', tone: 'ok' }
    case 'failed': return { label: 'Failed', tone: 'problem' }
    case 'needsGame': return { label: 'Needs the game', tone: 'action' }
    case 'check': return { label: 'Check this day', tone: 'action' }
  }
}

export const CHECK_TEXT = "Check this day on Backloggd: GameLobbies isn't sure it was saved"
export const STATUS_NOT_SET_TEXT = "Couldn't set it to Playing; set it on Backloggd"

/** An entry whose state needs the person (not an ordinary success or a step still running). */
export const needsAction = (entry: BackloggdEntry) => entry.state === 'needsGame' || entry.state === 'check' || entry.state === 'failed'

/** The line under the card's heading for the connection state. */
export function statusLine(status: BackloggdStatus): string {
  switch (status.state) {
    case 'disconnected': return 'Not connected.'
    case 'connecting': return 'Finish signing in in the Backloggd window.'
    case 'connected': return status.username ? 'Connected as ' + status.username + '.' : 'Connected.'
    case 'needsYou': return status.message?.trim() || 'Backloggd needs you to sign in again.'
  }
}

export type PageCheck = { ok: true; page: string } | { ok: false; problem: string }

const SLUG = /^[a-z0-9][a-z0-9-]*$/i

/**
 * Checks what was typed for a game's Backloggd page: an address on backloggd.com
 * (".../games/<name>/") or just the name from the address ("hollow-knight"). Rust checks it again.
 */
export function checkPageInput(text: string): PageCheck {
  const value = text.trim()
  if (!value) return { ok: false, problem: 'Enter the address of the game on Backloggd.' }
  if (value.length > MAX_PAGE_CHARS) return { ok: false, problem: 'That is too long to be a Backloggd address.' }
  if (/\s/.test(value)) return { ok: false, problem: 'An address has no spaces. Copy it from your browser.' }
  if (SLUG.test(value)) return { ok: true, page: value.toLowerCase() }
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(value) ? value : 'https://' + value
  let url: URL
  try { url = new URL(withScheme) } catch { return { ok: false, problem: "That doesn't look like a Backloggd address." } }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return { ok: false, problem: "That doesn't look like a Backloggd address." }
  const host = url.hostname.toLowerCase()
  if (host !== 'backloggd.com' && host !== 'www.backloggd.com') return { ok: false, problem: 'The address must be on backloggd.com.' }
  const parts = url.pathname.split('/').filter(Boolean)
  if (parts[0] !== 'games' || !parts[1] || !SLUG.test(parts[1])) return { ok: false, problem: 'Open the game on Backloggd and copy its address (it looks like backloggd.com/games/name/).' }
  return { ok: true, page: 'https://backloggd.com/games/' + parts[1].toLowerCase() + '/' }
}

/** A stored page (an address or a slug) as a link; null when it is not one a link can be made from. */
export function pageLink(page: string | undefined): string | null {
  if (!page) return null
  const checked = checkPageInput(page)
  if (!checked.ok) return null
  if (/^https?:\/\//i.test(checked.page)) return checked.page
  if (/^(www\.)?backloggd\.com\//i.test(checked.page)) return 'https://' + checked.page
  return 'https://backloggd.com/games/' + encodeURIComponent(checked.page) + '/'
}

/** What the game page row says about a game. */
export function gameLine(game: BackloggdGame | null, hidden: boolean, tracked = true): { text: string; page: string | null; canReset: boolean; canExclude: boolean } {
  if (hidden) return { text: 'Hidden games are never logged on Backloggd.', page: null, canReset: false, canExclude: false }
  if (!tracked) return { text: "Not logged: this game is left out of playtime tracking.", page: null, canReset: false, canExclude: false }
  if (!game) return { text: 'Checking…', page: null, canReset: false, canExclude: false }
  if (game.excluded) return { text: "Not logged on Backloggd.", page: null, canReset: false, canExclude: false }
  const canReset = game.source === 'user'
  if (game.page) return { text: game.source === 'user' ? 'Linked by you' : game.source === 'igdb' ? 'Linked automatically' : 'Linked', page: game.page, canReset, canExclude: true }
  return { text: 'Not linked', page: null, canReset, canExclude: true }
}

export const PAST_NOTE = "Each day becomes one entry with all the time you pick for it. The time is added to what Backloggd already shows for that day. Don't pick days you already logged there yourself."
export const PAST_START_NOTE = "An existing start date isn't changed. If the game has none, the earliest day you add becomes its start date. It is set to Playing only if you played it in the last 30 days."
export const PAST_HINT = 'Several days are saved together. Keep GameLobbies open until they show as logged.'

export interface PastDay { day: string; sessions: PastSession[]; /** All of the day's sessions together. */ seconds: number; /** Ids of the sessions that can be picked. */ pickable: number[] }

/** Sessions grouped by day, newest day first and newest session first inside it. The input is not reordered. */
export function groupPastSessions(sessions: readonly PastSession[]): PastDay[] {
  const byDay = new Map<string, PastSession[]>()
  for (const session of sessions) {
    const list = byDay.get(session.day)
    if (list) list.push(session); else byDay.set(session.day, [session])
  }
  return [...byDay.entries()]
    .sort((a, b) => (a[0] < b[0] ? 1 : a[0] > b[0] ? -1 : 0))
    .map(([day, list]) => {
      const sorted = [...list].sort((a, b) => b.startedAt - a.startedAt || b.id - a.id)
      return { day, sessions: sorted, seconds: sorted.reduce((sum, item) => sum + Math.max(0, item.seconds), 0), pickable: sorted.filter(item => item.state === 'available').map(item => item.id) }
    })
}

/** Why a session can't be picked, in words; null when it can (`available`). */
export function pastStateText(state: PastSession['state']): string | null {
  switch (state) {
    case 'available': return null
    case 'sent': return 'On Backloggd'
    case 'waiting': return 'Waiting to be sent'
    case 'tooOld': return 'Too long ago'
    case 'tooShort': return 'Too short'
  }
}

/** Every pickable id. */
export const allPickable = (days: readonly PastDay[]): number[] => days.flatMap(day => day.pickable)

/** A day's checkbox: none, some or all of its pickable sessions are in `selected`. */
export function dayCheck(day: PastDay, selected: ReadonlySet<number>): 'none' | 'some' | 'all' {
  if (day.pickable.length === 0) return 'none'
  const count = day.pickable.filter(id => selected.has(id)).length
  return count === 0 ? 'none' : count === day.pickable.length ? 'all' : 'some'
}

/** The day's checkbox clicked: picks all of the day's available sessions, or none when all were picked. */
export function toggleDay(day: PastDay, selected: ReadonlySet<number>): Set<number> {
  const next = new Set(selected)
  const all = dayCheck(day, selected) === 'all'
  for (const id of day.pickable) { if (all) next.delete(id); else next.add(id) }
  return next
}

export interface PastTotals { sessions: number; days: number; seconds: number; /** Picked days whose picked time adds up to under a minute. */ shortDays: string[] }

export function pastTotals(sessions: readonly PastSession[], selected: ReadonlySet<number>): PastTotals {
  const perDay = new Map<string, number>()
  let count = 0, seconds = 0
  for (const session of sessions) {
    if (session.state !== 'available' || !selected.has(session.id)) continue
    count++; seconds += session.seconds
    perDay.set(session.day, (perDay.get(session.day) ?? 0) + session.seconds)
  }
  const shortDays = [...perDay.entries()].filter(([, total]) => total < 60).map(([day]) => day).sort().reverse()
  return { sessions: count, days: perDay.size, seconds, shortDays }
}

const plural = (count: number, one: string, many: string) => count + ' ' + (count === 1 ? one : many)

/** "5 sessions on 3 days · 6h 20m", or "Nothing picked". */
export function totalsText(totals: PastTotals): string {
  if (totals.sessions === 0) return 'Nothing picked'
  return plural(totals.sessions, 'session', 'sessions') + ' on ' + plural(totals.days, 'day', 'days') + ' · ' + formatMinutes(totals.seconds / 60)
}

/** The line about days with under a minute picked; null when there are none. */
export function shortDaysText(totals: PastTotals): string | null {
  if (totals.shortDays.length === 0) return null
  const count = totals.shortDays.length
  return (count === 1 ? formatDay(totals.shortDays[0]) + ' has' : count + ' days have') + ' under a minute picked, which is too short to add.'
}

/** Something can be added: short days are left out, not in the way of the others. */
export const canAddPast = (totals: PastTotals) => totals.days > totals.shortDays.length

/** What is said after the sessions were queued. */
export const pastAddedText = (days: number) => plural(days, 'day', 'days') + ' will be added to Backloggd'

export type BackloggdNotice = { key: string; kind: 'needsYou' | 'needsGame' | 'check'; heading: string; detail: string }

const noticeFor = (entry: BackloggdEntry): BackloggdNotice | null => {
  if (entry.state === 'needsGame') return { key: entry.id + ':needsGame', kind: 'needsGame', heading: 'Backloggd needs the game', detail: 'GameLobbies could not tell which Backloggd game ' + entry.title + ' is.' }
  if (entry.state === 'check') return { key: entry.id + ':check', kind: 'check', heading: 'Check Backloggd', detail: entry.title + ' on ' + formatDay(entry.day) + ": GameLobbies isn't sure it was saved." }
  return null
}

const needsYouNotice = (status: BackloggdStatus): BackloggdNotice => ({
  key: 'needsYou', kind: 'needsYou', heading: 'Backloggd needs you', detail: status.message?.trim() || 'Sign in on Backloggd again to keep logging your sessions.'
})

/** Every notice that could be shown now, the sign-in one first and then the newest entry. */
export function noticeCandidates(status: BackloggdStatus | null): BackloggdNotice[] {
  if (!status || status.state === 'disconnected' || status.state === 'connecting') return []
  const list: BackloggdNotice[] = []
  if (status.state === 'needsYou') list.push(needsYouNotice(status))
  for (const entry of orderEntries(status.entries)) {
    const notice = noticeFor(entry)
    if (notice) list.push(notice)
  }
  return list
}

/** The one notice to show: the first candidate that was not dismissed. Ordinary successes never show. */
export function pickNotice(status: BackloggdStatus | null, dismissed: readonly string[]): { notice: BackloggdNotice; more: number } | null {
  const open = noticeCandidates(status).filter(item => !dismissed.includes(item.key))
  return open.length ? { notice: open[0], more: open.length - 1 } : null
}

/** Dismissed keys that still apply. One that no longer does (the problem was fixed) is forgotten, so it can show again if it returns. */
export function pruneDismissed(status: BackloggdStatus | null, dismissed: readonly string[]): string[] {
  const live = new Set(noticeCandidates(status).map(item => item.key))
  return dismissed.filter(key => live.has(key))
}
