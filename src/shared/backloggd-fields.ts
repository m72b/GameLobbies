// What the Log to Backloggd window shows for each field of a game's Backloggd log: the same,
// will be added, will be replaced, unknown or can't be used, and whether it starts ticked. It mirrors
// the backend's rules (src-tauri/src/backloggd/fields.rs), which decide again when the send runs.
// Tested by backloggd-fields.test.mjs.

import type { BackloggdEntry, BackloggdField, BackloggdFieldResult, BackloggdFields, BackloggdReview, BackloggdSend, BackloggdSendStatus, BackloggdValues } from './types'
import type { GameReview } from './reviews'
import { finishSeconds, isFinished, sessionDay, type Completion, type FinishInfo, type FinishMoment, type GameBacklog, type GameStatus } from './backlog.ts'

export const FIELDS: readonly BackloggdField[] = ['status', 'rating', 'startedOn', 'finishedOn', 'platform', 'mastered', 'timePlayed', 'timeToFinish', 'review']
export const SEND_STATUSES: readonly BackloggdSendStatus[] = ['playing', 'completed', 'shelved', 'abandoned', 'backlog']
const FINISHED = new Set(['played', 'completed', 'retired', 'shelved', 'abandoned'])
/** Statuses a ticked status may replace even when the window couldn't read them. Mirrors OPEN_STATUSES in fields.rs. */
export const OPEN_STATUSES: readonly string[] = ['none', 'playing', 'backlog']
export const WINDOWS_PC = 6
/** Backloggd's common platforms by IGDB id, as a key for the screen's own name of each. */
export const PLATFORM_KEYS: Readonly<Record<number, string>> = {
  6: 'windowsPc',
  48: 'ps4',
  49: 'xboxOne',
  130: 'switch',
  167: 'ps5',
  169: 'xboxSeries'
}
/** The platforms' own names, the same in every language. */
export const PLATFORM_NAMES: Readonly<Record<string, string>> = { windowsPc: 'Windows PC', ps4: 'PlayStation 4', xboxOne: 'Xbox One', switch: 'Nintendo Switch', ps5: 'PlayStation 5', xboxSeries: 'Xbox Series' } // i18n-same
export const MAX_MINUTES = 9999 * 60 + 59

export type FieldValue = BackloggdValues[BackloggdField]
/**
 * same: Backloggd already shows it, nothing is sent. add: Backloggd's field is empty. replace: Backloggd
 * shows another value. unknown: Backloggd couldn't be read. grey: can't be used, see `reason`.
 */
export type RowKind = 'same' | 'add' | 'replace' | 'unknown' | 'grey'
/**
 * `reason` is a backend text (English, shown as is) when `reasonKey` is absent; otherwise the screen
 * shows its own translated text for the key: `nothing` (GameLobbies has nothing to send, such as no
 * score), `finishedThere` (Backloggd shows a finished status), `notOffered` (not one of the game's
 * platforms on Backloggd), `openStatusOnly` (Backloggd couldn't be read: a ticked status replaces only Playing,
 * Backlog or no status there, never a finished one).
 */
export interface FieldRow { field: BackloggdField; kind: RowKind; ticked: boolean; value?: FieldValue; current?: FieldValue; reason?: string; reasonKey?: 'nothing' | 'finishedThere' | 'notOffered' | 'openStatusOnly' }

export function reviewText(raw: string): string {
  return raw.replace(/\r\n?/g, '\n').trimEnd()
}

/** The words for a review that differs: when one is already on Backloggd, only the latest changes are missing. */
export function notYetKey(seen: { text: string } | null | undefined): 'accounts.blNotYet' | 'accounts.blNotYetChanged' {
  return seen && reviewText(seen.text) ? 'accounts.blNotYetChanged' : 'accounts.blNotYet'
}

export function isEmptyValue(field: BackloggdField, value: FieldValue): boolean {
  if (value === undefined) return true
  if (field === 'review') {
    const review = value as BackloggdValues['review']
    return !review || (review.text.trim() === '' && !review.spoilers)
  }
  if (field === 'status') return value === 'none'
  if (typeof value === 'number') return value === 0
  if (typeof value === 'boolean') return !value
  return value === ''
}

export function sameValue(field: BackloggdField, a: FieldValue, b: FieldValue): boolean {
  if (a === undefined || b === undefined) return false
  if (field === 'review') {
    const x = a as NonNullable<BackloggdValues['review']>
    const y = b as NonNullable<BackloggdValues['review']>
    return reviewText(x.text) === reviewText(y.text) && x.spoilers === y.spoilers
  }
  return a === b
}

/** A notes score of 0.5 to 5 stars as Backloggd's 1 to 10; 0 or nothing is no rating to send. */
export function ratingToBackloggd(stars: number | null | undefined): number | undefined {
  if (typeof stars !== 'number' || !Number.isFinite(stars) || stars <= 0) return undefined
  return Math.min(10, Math.max(1, Math.round(stars * 2)))
}

export function ratingFromBackloggd(value: number): number {
  return value / 2
}

export function platformKey(id: number): string | undefined {
  return PLATFORM_KEYS[id]
}

/** Why a status can't be sent over what Backloggd shows, or null. Mirrors `status_steps`. */
export function statusBlocked(current: string | undefined, target: string): 'finishedThere' | null {
  if ((target === 'playing' || target === 'backlog') && current !== undefined && FINISHED.has(current)) return 'finishedThere'
  return null
}

/**
 * Whether a ticked status may replace what Backloggd shows when the send runs. `shown` is what the
 * window showed (undefined: not read). The read at sending decides: an open status is always
 * replaced, a finished one only if the window showed it. Mirrors `decide` in fields.rs.
 */
export function statusMayReplace(atSending: string, shown: string | undefined): boolean {
  return OPEN_STATUSES.includes(atSending) || shown === atSending
}

export interface RowOptions {
  /** The finish panel: the status is ticked from the start, also over another value. */
  finishing?: boolean
  /** The user's usual tick for a field that would be added; never for the review. */
  usual?: boolean
}

/** One row of the window for a value GameLobbies would send (`undefined`: nothing to send). */
export function fieldRow(field: BackloggdField, value: FieldValue, view: BackloggdFields, options: RowOptions = {}): FieldRow {
  const state = view.fields.find(s => s.field === field)
  const current = state?.known ? view.current[field] : undefined
  const base = { field, value, current }
  const statusTick = field === 'status' && options.finishing === true
  if (value === undefined) return { ...base, kind: 'grey', ticked: false, reasonKey: 'nothing' }
  if (state?.known && sameValue(field, current, value)) return { ...base, kind: 'same', ticked: false }
  if (state && !state.canSet && state.reason && (state.known || view.read === 'read')) return { ...base, kind: 'grey', ticked: false, reason: state.reason }
  if (field === 'status' && statusBlocked(current as string | undefined, value as string)) return { ...base, kind: 'grey', ticked: false, reasonKey: 'finishedThere' }
  if (field === 'platform' && view.read === 'read' && !view.platforms.includes(value as number)) return { ...base, kind: 'grey', ticked: false, reasonKey: 'notOffered' }
  if (!state?.known) return field === 'status' ? { ...base, kind: 'unknown', ticked: statusTick, reasonKey: 'openStatusOnly' } : { ...base, kind: 'unknown', ticked: statusTick }
  if (isEmptyValue(field, current)) {
    const ticked = statusTick || (field !== 'review' && options.usual !== false)
    return { ...base, kind: 'add', ticked }
  }
  return { ...base, kind: 'replace', ticked: statusTick }
}

export function canTick(row: FieldRow): boolean {
  return row.kind === 'add' || row.kind === 'replace' || row.kind === 'unknown'
}

/** The request for `sendFields`: only ticked fields that can be sent; `shown` is what the window read. */
export function buildSend(rows: readonly FieldRow[], view: BackloggdFields): { values: BackloggdValues; shown: BackloggdValues; logId?: string } {
  const values: BackloggdValues = {}
  for (const row of rows) {
    if (!row.ticked || !canTick(row) || row.value === undefined) continue
    ;(values as Record<string, unknown>)[row.field] = row.value
  }
  return { values, shown: view.current, logId: view.logId }
}

export function tickedCount(rows: readonly FieldRow[]): number {
  return rows.filter(row => row.ticked && canTick(row)).length
}

export function setTick(rows: readonly FieldRow[], field: BackloggdField, ticked: boolean): FieldRow[] {
  return rows.map(row => row.field === field && canTick(row) ? { ...row, ticked } : row)
}

/** Tick all leaves the review as it is, since it is public on the profile; Untick all unticks it too. */
export function setAll(rows: readonly FieldRow[], ticked: boolean): FieldRow[] {
  return rows.map(row => {
    if (!canTick(row)) return row
    if (!ticked) return { ...row, ticked: false }
    return row.field === 'review' ? row : { ...row, ticked: true }
  })
}

/** The usual ticks to remember: fields that were added, never the review or a replace. */
export function usualTicks(rows: readonly FieldRow[]): Partial<Record<BackloggdField, boolean>> {
  const out: Partial<Record<BackloggdField, boolean>> = {}
  for (const row of rows) if (row.kind === 'add' && row.field !== 'review') out[row.field] = row.ticked
  return out
}

/**
 * The review on the game page against the one last seen on Backloggd. notOnBackloggd: edited here
 * since, or never sent. differs: Backloggd showed another text after the last edit here; show both.
 */
export type ReviewSync = 'none' | 'same' | 'notOnBackloggd' | 'differs'

export function reviewSync(local: GameReview, seen: BackloggdReview | null): ReviewSync {
  const text = reviewText(local.text)
  if (!seen || !reviewText(seen.text)) return text ? 'notOnBackloggd' : 'none'
  if (reviewText(seen.text) === text && seen.spoilers === local.spoilers) return 'same'
  if (seen.source === 'read' && (local.updatedAt ?? 0) <= seen.seenAt) return 'differs'
  return 'notOnBackloggd'
}

export function sendNeedsAction(send: BackloggdSend): boolean {
  return send.state === 'failed' || send.state === 'check' || send.state === 'needsYou'
}

/** Only before the send starts: Backloggd saves some controls at once, so a started send can't be taken back. */
export function canCancelSend(send: BackloggdSend): boolean {
  return send.state === 'waiting'
}

/** Takes an entry off the list; it changes nothing on Backloggd. */
export function canDismissSend(send: BackloggdSend): boolean {
  return send.state !== 'waiting' && send.state !== 'sending'
}

export function canRetrySend(send: BackloggdSend): boolean {
  return send.state === 'failed'
}

/**
 * Results grouped for the entry: fields that reached Backloggd, the others with their reason, and
 * fields nobody ticked that Backloggd changed by itself (reported, not a failure).
 */
export function resultGroups(results: readonly BackloggdFieldResult[]): { done: BackloggdField[]; same: BackloggdField[]; open: BackloggdFieldResult[]; changed: BackloggdFieldResult[] } {
  return {
    done: results.filter(r => r.outcome === 'sent').map(r => r.field),
    same: results.filter(r => r.outcome === 'same').map(r => r.field),
    open: results.filter(r => r.outcome !== 'sent' && r.outcome !== 'same' && r.outcome !== 'byItself'),
    changed: results.filter(r => r.outcome === 'byItself')
  }
}

/** What GameLobbies knows about a game, from which the window's values follow. */
export interface OursInput {
  status: GameStatus | null
  completion?: Completion
  rating: number | null
  info: FinishInfo
  /** The hours chosen in the window, and whether that choice was changed there. */
  seconds: number | null
  hoursChanged: boolean
  review: GameReview
  platform?: number
}

/** The finish the log's fields come from: the one just saved, or the latest of the game's current status. */
export function completionFor(data: GameBacklog, justSaved = false): Completion | undefined {
  if (!isFinished(data.status)) return undefined
  const list = data.completions.filter(item => item.outcome === data.status)
  return justSaved ? [...list].sort((a, b) => b.id - a.id)[0] : list[0]
}

const toMinutes = (seconds: number | null | undefined) => {
  const minutes = Math.min(MAX_MINUTES, Math.round((seconds ?? 0) / 60))
  return minutes > 0 ? minutes : undefined
}

// Stores and GameLobbies never count to the same minute, so a small difference isn't older play.
const OLDER_PLAY_SECONDS = 600
const olderPlay = (info: FinishInfo) => Math.max(0, ...Object.values(info.storeSeconds)) > info.trackedSeconds + OLDER_PLAY_SECONDS

function momentOf(completion: Completion, info: FinishInfo): FinishMoment {
  if (completion.sessionId !== null && info.sessions.some(item => item.id === completion.sessionId)) return { kind: 'session', id: completion.sessionId }
  return completion.date ? { kind: 'day', day: completion.date } : { kind: 'unknown' }
}

/** The values GameLobbies would send. A field it has nothing certain for is left out. */
export function oursValues(input: OursInput): BackloggdValues {
  const { completion, info } = input
  const completed = input.status === 'completed' && completion?.outcome === 'completed' ? completion : undefined
  const first = info.sessions.length > 0 && !olderPlay(info) ? info.sessions.reduce((a, b) => b.startedAt < a.startedAt ? b : a) : undefined
  const toFinish = completed && (input.hoursChanged ? finishSeconds(input.seconds, info.sessions, momentOf(completed, info)) : completed.finishSeconds)
  return {
    status: input.status ?? undefined,
    rating: ratingToBackloggd(input.rating),
    startedOn: first && sessionDay({ ...first, endedAt: first.startedAt }),
    finishedOn: completed?.date ?? undefined,
    platform: input.platform,
    mastered: completed?.full ? true : undefined,
    timePlayed: toMinutes(input.seconds),
    timeToFinish: toMinutes(toFinish),
    review: reviewText(input.review.text).trim() ? { text: reviewText(input.review.text), spoilers: input.review.spoilers } : undefined
  }
}

export type NothingReason = 'noStatus' | 'noRating' | 'noSessions' | 'olderPlay' | 'noDate' | 'notCompleted' | 'noPlatform' | 'notFull' | 'noHours' | 'noReview'
/** Why there is nothing to send for a field. */
export function nothingReason(field: BackloggdField, input: OursInput): NothingReason {
  const completed = input.status === 'completed'
  switch (field) {
    case 'status': return 'noStatus'
    case 'rating': return 'noRating'
    case 'startedOn': return input.info.sessions.length === 0 ? 'noSessions' : olderPlay(input.info) ? 'olderPlay' : 'noDate'
    case 'finishedOn': return completed ? 'noDate' : 'notCompleted'
    case 'platform': return 'noPlatform'
    case 'mastered': return completed ? 'notFull' : 'notCompleted'
    case 'timePlayed': return 'noHours'
    case 'timeToFinish': return completed ? 'noHours' : 'notCompleted'
    case 'review': return 'noReview'
  }
}

/** Whether the value of a row can be changed in the window. */
export function canEditRow(row: FieldRow, status: GameStatus | null): boolean {
  if (row.kind === 'grey' && row.reasonKey !== 'nothing' && row.reasonKey !== 'notOffered') return false
  return row.field === 'rating' || row.field === 'startedOn' || row.field === 'platform' || row.field === 'finishedOn' && status === 'completed'
}

/** The platforms that can be picked: those Backloggd offers and GameLobbies has a name for. */
export function platformChoices(view: BackloggdFields): number[] {
  const list = view.read === 'read' ? view.platforms : view.oursPlatform === undefined ? [] : [view.oursPlatform]
  return [...new Set(list)].filter(id => platformKey(id) !== undefined)
}

export type Ticks = Partial<Record<BackloggdField, boolean>>

/** All rows of the window. 	icks holds only what the user ticked or unticked in this window. */
export function windowRows(values: BackloggdValues, view: BackloggdFields, ticks: Ticks, usual: Ticks, finishing = false): FieldRow[] {
  return FIELDS.map(field => {
    const row = fieldRow(field, values[field], view, { finishing, usual: usual[field] })
    const own = ticks[field]
    return own === undefined || !canTick(row) ? row : { ...row, ticked: own }
  })
}

/** The ticks as the user left them, to keep while values change in the window. */
export function ticksOf(rows: readonly FieldRow[]): Ticks {
  const out: Ticks = {}
  for (const row of rows) if (canTick(row)) out[row.field] = row.ticked
  return out
}

/** The remembered usual ticks. Anything else in the text, and always the review, is ignored. */
export function parseUsual(text: string | null): Ticks {
  const out: Ticks = {}
  try {
    const value = JSON.parse(text ?? '{}') as Record<string, unknown> | null
    for (const field of FIELDS) if (field !== 'review' && typeof value?.[field] === 'boolean') out[field] = value[field] as boolean
  } catch { /* everything empty starts ticked */ }
  return out
}

export type SendLabel = 'waiting' | 'sending' | 'sent' | 'same' | 'partly' | 'failed' | 'check' | 'needsYou'
/** One word for a send. "Sent" only when every field is confirmed on Backloggd. */
export function sendLabel(send: Pick<BackloggdSend, 'state' | 'fields' | 'results'>): SendLabel {
  if (send.state === 'waiting' || send.state === 'sending' || send.state === 'check' || send.state === 'needsYou') return send.state
  const { done, same, open } = resultGroups(send.results)
  const missing = send.fields.some(field => !send.results.some(result => result.field === field))
  if (done.length > 0 && (open.length > 0 || missing)) return 'partly'
  if (send.state === 'failed') return 'failed'
  if (open.length > 0 || missing) return same.length > 0 ? 'partly' : 'check'
  return done.length > 0 ? 'sent' : 'same'
}

export type Activity = { kind: 'day'; id: string; at: number; entry: BackloggdEntry } | { kind: 'send'; id: string; at: number; send: BackloggdSend }
/** Logged days and sends of fields in one list, newest first. */
export function activityList(entries: readonly BackloggdEntry[], sends: readonly BackloggdSend[], max = 50): Activity[] {
  const list: Activity[] = [
    ...entries.map(entry => ({ kind: 'day' as const, id: entry.id, at: entry.updatedAt, entry })),
    ...sends.map(send => ({ kind: 'send' as const, id: send.id, at: send.updatedAt, send }))
  ]
  return list.sort((a, b) => b.at - a.at).slice(0, max)
}

/** The sends the game page lists: the latest, and every other one that isn't simply done. */
export function gameSends(sends: readonly BackloggdSend[], gameId: string): BackloggdSend[] {
  return sends.filter(send => send.gameId === gameId).filter((send, index) => index === 0 || sendLabel(send) !== 'sent' && sendLabel(send) !== 'same')
}

/** A new send is merged into one of the same game that hasn't started: its own values win field by field. */
export const waitingSend = (sends: readonly BackloggdSend[], gameId: string) => sends.find(send => send.gameId === gameId && (send.state === 'waiting' || send.state === 'needsYou'))

export const reviewOnItsWay = (sends: readonly BackloggdSend[], gameId: string) => sends.some(send => send.gameId === gameId && send.fields.includes('review') && (send.state === 'waiting' || send.state === 'sending' || send.state === 'needsYou'))

/** What a read of the log showed, kept until GameLobbies closes. */
export interface SeenStatus { status: string; finishedOn?: string; at: number }

/** The status to offer: one GameLobbies also has, different from the one here, and not changed by a send since. */
export function offeredStatus(seen: SeenStatus | undefined, local: GameStatus | null, sends: readonly BackloggdSend[], gameId: string): GameStatus | null {
  const status = SEND_STATUSES.find(item => item === seen?.status)
  if (!seen || !status || status === local) return null
  return sends.some(send => send.gameId === gameId && send.updatedAt > seen.at && send.fields.includes('status') && send.state !== 'waiting') ? null : status
}

/**
 * How the review section shows both sides. Once Backloggd's text was found to differ (conflictAt, the
 * time of that read), both stay on screen with the choice, also while the user goes on typing.
 */
export function reviewState(local: GameReview, seen: BackloggdReview | null, conflictAt: number | null): { sync: ReviewSync; choose: boolean; replaces: boolean } {
  const sync = reviewSync(local, seen)
  const choose = sync === 'differs' || sync === 'notOnBackloggd' && seen !== null && conflictAt === seen.seenAt
  return { sync, choose, replaces: sync !== 'same' && !!seen && reviewText(seen.text) !== '' }
}