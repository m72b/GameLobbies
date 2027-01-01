// Pure helpers for the Backloggd card: formatting, ordering, picking sessions and notices.

import { dateLocale, t } from './i18n.ts'
import type { BackloggdEntry, BackloggdGame, BackloggdStatus, PastSession } from './types'

export const MAX_ENTRIES = 50

export const MAX_PAGE_CHARS = 300

export function formatMinutes(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes < 1) return t('accounts.blLessThanMinute')
  const whole = Math.floor(minutes)
  if (whole < 60) return t('accounts.blMinutes', { minutes: String(whole) })
  return t('accounts.blHoursMinutes', { hours: String(Math.floor(whole / 60)), minutes: String(whole % 60) })
}

export function formatDay(day: string, locale?: string): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day)
  if (!match) return day
  const date = new Date(Number(match[1]), Number(match[2]) - 1, Number(match[3]))
  if (Number.isNaN(date.getTime()) || date.getMonth() !== Number(match[2]) - 1 || date.getDate() !== Number(match[3])) return day
  return date.toLocaleDateString(locale ?? dateLocale(), { month: 'short', day: 'numeric', year: 'numeric' })
}

export function orderEntries(entries: readonly BackloggdEntry[]): BackloggdEntry[] {
  return entries.map((entry, index) => ({ entry, index }))
    .sort((a, b) => b.entry.updatedAt - a.entry.updatedAt || a.index - b.index)
    .slice(0, MAX_ENTRIES)
    .map(item => item.entry)
}

export type EntryTone = 'neutral' | 'ok' | 'problem' | 'action'

export function entryStateText(entry: BackloggdEntry): { label: string; tone: EntryTone } {
  switch (entry.state) {
    case 'waiting': return { label: t('accounts.blWaiting'), tone: 'neutral' }
    case 'sending': return { label: entry.message ? t('accounts.blChecking') : t('common.saving'), tone: 'neutral' }
    case 'sent': return { label: entry.first ? t('accounts.blLogged') + ' · ' + t('accounts.blFirstSession') : t('accounts.blLogged'), tone: 'ok' }
    case 'failed': return { label: t('accounts.blFailed'), tone: 'problem' }
    case 'needsGame': return { label: t('accounts.blNeedsGame'), tone: 'action' }
    case 'check': return { label: t('accounts.blCheckDay'), tone: 'action' }
  }
}

export const checkText = () => t('accounts.blCheckText')
export const statusNotSetText = () => t('accounts.blStatusNotSet')

export const needsAction = (entry: BackloggdEntry) => entry.state === 'needsGame' || entry.state === 'check' || entry.state === 'failed'

export function statusLine(status: BackloggdStatus): string {
  switch (status.state) {
    case 'disconnected': return t('accounts.blNotConnected')
    case 'connecting': return t('accounts.blFinishDot')
    case 'connected': return status.username ? t('accounts.blConnectedAs', { name: status.username }) : t('accounts.blConnected')
    case 'needsYou': return status.message?.trim() || t('accounts.blSignInAgain')
  }
}

const MINUTE_MS = 60_000
const HOUR_MS = 60 * MINUTE_MS

export function formatWhen(ms: number, now = Date.now(), locale?: string): string {
  const when = new Date(ms)
  const today = new Date(now)
  const sameDay = when.getFullYear() === today.getFullYear() && when.getMonth() === today.getMonth() && when.getDate() === today.getDate()
  const options: Intl.DateTimeFormatOptions = sameDay
    ? { hour: '2-digit', minute: '2-digit' }
    : { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' }
  return when.toLocaleString(locale ?? dateLocale(), options)
}

const WAIT_TEXTS = {
  hour: 'accounts.blWaitHour',
  day: 'accounts.blWaitDay',
  rateLimited: 'accounts.blWaitRateLimited',
  refused: 'accounts.blWaitRefused',
  check: 'accounts.blWaitCheck',
  page: 'accounts.blWaitPage'
} as const

export function waitText(status: BackloggdStatus | null, now = Date.now(), locale?: string): string | null {
  if (!status?.waitUntil || !status.waitReason || status.waitUntil <= now) return null
  const key = WAIT_TEXTS[status.waitReason]
  return key ? t(key, { time: formatWhen(status.waitUntil, now, locale) }) : null
}

export function durationText(ms: number): string {
  if (ms < HOUR_MS) return formatMinutes(Math.max(1, Math.round(ms / MINUTE_MS)))
  if (ms < 48 * HOUR_MS) return t('accounts.blHours', { count: String(Math.round(ms / HOUR_MS)) })
  return t('accounts.blDays', { count: String(Math.round(ms / (24 * HOUR_MS))) })
}

export function pastDurationText(days: number, batch: number, ends: readonly number[], now = Date.now()): string | null {
  if (days <= 0 || ends.length === 0) return null
  const visits = Math.ceil(days / Math.max(1, batch))
  const ms = ends[Math.min(visits, ends.length) - 1] - now
  return ms <= 10 * MINUTE_MS ? t('accounts.blPastSoon') : t('accounts.blPastTakes', { duration: durationText(ms) })
}

export type PageCheck = { ok: true; page: string } | { ok: false; problem: string }

const SLUG = /^[a-z0-9][a-z0-9-]*$/i

export function checkPageInput(text: string): PageCheck {
  const value = text.trim()
  if (!value) return { ok: false, problem: t('accounts.blEnterAddress') }
  if (value.length > MAX_PAGE_CHARS) return { ok: false, problem: t('accounts.blTooLong') }
  if (/\s/.test(value)) return { ok: false, problem: t('accounts.blNoSpaces') }
  if (SLUG.test(value)) return { ok: true, page: value.toLowerCase() }
  const withScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(value) ? value : 'https://' + value
  let url: URL
  try { url = new URL(withScheme) } catch { return { ok: false, problem: t('accounts.blNotAddress') } }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return { ok: false, problem: t('accounts.blNotAddress') }
  const host = url.hostname.toLowerCase()
  if (host !== 'backloggd.com' && host !== 'www.backloggd.com') return { ok: false, problem: t('accounts.blWrongHost') }
  const parts = url.pathname.split('/').filter(Boolean)
  if (parts[0] !== 'games' || !parts[1] || !SLUG.test(parts[1])) return { ok: false, problem: t('accounts.blOpenGame') }
  return { ok: true, page: 'https://backloggd.com/games/' + parts[1].toLowerCase() + '/' }
}

export function pageLink(page: string | undefined): string | null {
  if (!page) return null
  const checked = checkPageInput(page)
  if (!checked.ok) return null
  if (/^https?:\/\//i.test(checked.page)) return checked.page
  if (/^(www\.)?backloggd\.com\//i.test(checked.page)) return 'https://' + checked.page
  return 'https://backloggd.com/games/' + encodeURIComponent(checked.page) + '/'
}

export function gameLine(game: BackloggdGame | null, hidden: boolean, tracked = true): { text: string; page: string | null; canReset: boolean; canExclude: boolean } {
  if (hidden) return { text: t('accounts.blHidden'), page: null, canReset: false, canExclude: false }
  if (!tracked) return { text: t('accounts.blNotTracked'), page: null, canReset: false, canExclude: false }
  if (!game) return { text: t('accounts.blCheckingDots'), page: null, canReset: false, canExclude: false }
  if (game.excluded) return { text: t('accounts.blNotLogged'), page: null, canReset: false, canExclude: false }
  const canReset = game.source === 'user'
  if (game.page) return { text: game.source === 'user' ? t('accounts.blLinkedYou') : game.source === 'igdb' ? t('accounts.blLinkedAuto') : t('accounts.blLinked'), page: game.page, canReset, canExclude: true }
  return { text: t('accounts.blNotLinked'), page: null, canReset, canExclude: true }
}

export const pastNote = () => t('accounts.blPastNote')
export const pastStartNote = () => t('accounts.blPastStartNote')
export const pastHint = () => t('accounts.blPastHint')

export interface PastDay { day: string; sessions: PastSession[];  seconds: number;  pickable: number[] }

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

export function pastStateText(state: PastSession['state']): string | null {
  switch (state) {
    case 'available': return null
    case 'sent': return t('accounts.blOnBackloggd')
    case 'waiting': return t('accounts.blWaitingSend')
    case 'tooOld': return t('accounts.blTooOld')
    case 'tooShort': return t('accounts.blTooShort')
  }
}

export const allPickable = (days: readonly PastDay[]): number[] => days.flatMap(day => day.pickable)

export function dayCheck(day: PastDay, selected: ReadonlySet<number>): 'none' | 'some' | 'all' {
  if (day.pickable.length === 0) return 'none'
  const count = day.pickable.filter(id => selected.has(id)).length
  return count === 0 ? 'none' : count === day.pickable.length ? 'all' : 'some'
}

export function toggleDay(day: PastDay, selected: ReadonlySet<number>): Set<number> {
  const next = new Set(selected)
  const all = dayCheck(day, selected) === 'all'
  for (const id of day.pickable) { if (all) next.delete(id); else next.add(id) }
  return next
}

export interface PastTotals { sessions: number; days: number; seconds: number;  shortDays: string[] }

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


export function totalsText(totals: PastTotals): string {
  if (totals.sessions === 0) return t('accounts.blNothingPicked')
  return t('accounts.blSessionsOnDays', { sessions: t('accounts.blSessions', { count: String(totals.sessions) }), days: t('accounts.blDays', { count: String(totals.days) }) }) + ' · ' + formatMinutes(totals.seconds / 60)
}

export function shortDaysText(totals: PastTotals): string | null {
  if (totals.shortDays.length === 0) return null
  const count = totals.shortDays.length
  return t('accounts.blShortDays', { count: String(count), day: formatDay(totals.shortDays[0]) })
}

export const canAddPast = (totals: PastTotals) => totals.days > totals.shortDays.length

export const pastAddedText = (days: number) => t('accounts.blAdded', { count: String(days) })

export type BackloggdNotice = { key: string; kind: 'needsYou' | 'needsGame' | 'check'; heading: string; detail: string }

const noticeFor = (entry: BackloggdEntry): BackloggdNotice | null => {
  if (entry.state === 'needsGame') return { key: entry.id + ':needsGame', kind: 'needsGame', heading: t('accounts.blNoticeGame'), detail: t('accounts.blNoticeGameDetail', { title: entry.title }) }
  if (entry.state === 'check') return { key: entry.id + ':check', kind: 'check', heading: t('accounts.blNoticeCheck'), detail: t('accounts.blNoticeCheckDetail', { title: entry.title, day: formatDay(entry.day) }) }
  return null
}

const needsYouNotice = (status: BackloggdStatus): BackloggdNotice => ({
  key: 'needsYou', kind: 'needsYou', heading: t('accounts.blNoticeYou'), detail: status.message?.trim() || t('accounts.blNoticeYouDetail')
})

export function noticeCandidates(status: BackloggdStatus | null): BackloggdNotice[] {
  if (!status || status.state === 'disconnected' || status.state === 'connecting') return []
  const list: BackloggdNotice[] = []
  if (status.state === 'needsYou') list.push(needsYouNotice(status))
  for (const entry of orderEntries(status.entries)) {
    const notice = noticeFor(entry)
    if (notice) list.push(notice)
  }
  for (const send of status.sends ?? []) if (send.state === 'check') list.push({ key: send.id + ':check', kind: 'check', heading: t('accounts.blNoticeCheck'), detail: t('accounts.blNoticeSend', { title: send.title }) })
  return list
}

export function pickNotice(status: BackloggdStatus | null, dismissed: readonly string[]): { notice: BackloggdNotice; more: number } | null {
  const open = noticeCandidates(status).filter(item => !dismissed.includes(item.key))
  return open.length ? { notice: open[0], more: open.length - 1 } : null
}

export function pruneDismissed(status: BackloggdStatus | null, dismissed: readonly string[]): string[] {
  const live = new Set(noticeCandidates(status).map(item => item.key))
  return dismissed.filter(key => live.has(key))
}
