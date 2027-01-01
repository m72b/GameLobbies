// The list of what GameLobbies can fill in on Backloggd for one game, used by Log to Backloggd and by
// the finish panel. Showing it reads the game's log there once; only its button sends anything.

import { useCallback, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { CalendarDays, ExternalLink, ListChecks, X } from 'lucide-react'
import type { BackloggdField, BackloggdFieldResult, BackloggdFields, BackloggdSend, BackloggdValues } from '../shared/types'
import { hoursOptions, parseHours, parseHoursMemory, startingChoice, STATUS_NAMES, type Completion, type FinishInfo, type GameBacklog, type HoursChoice } from '../shared/backlog'
import { PLATFORM_NAMES, buildSend, canEditRow, canTick, completionFor, nothingReason, offeredStatus, oursValues, parseUsual, platformChoices, platformKey, ratingFromBackloggd, setAll, setTick, tickedCount, ticksOf, usualTicks, waitingSend, windowRows, type FieldRow, type FieldValue, type NothingReason, type OursInput, type SeenStatus, type Ticks } from '../shared/backloggd-fields'
import { formatDay, formatMinutes, formatWhen, pageLink } from '../shared/backloggd'
import type { GameReview } from '../shared/reviews'
import { t, type TextKey } from '../shared/i18n'
import { PastSessionsDialog } from './backloggd'
import { inOrder } from './game-notes'
import './backloggd-fields.css'

export const HOURS_KEY = 'gameLobby.finishHours'
const TICKS_KEY = 'gameLobby.backloggdTicks'
const stored = (key: string) => { try { return window.localStorage.getItem(key) } catch { return null } }
const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

const NAMES: Record<BackloggdField, TextKey> = {
  status: 'accounts.blFieldStatus', rating: 'accounts.blFieldRating', startedOn: 'accounts.blFieldStarted', finishedOn: 'accounts.blFieldFinished',
  platform: 'accounts.blFieldPlatform', mastered: 'accounts.blFieldMastered', timePlayed: 'accounts.blFieldPlayed', timeToFinish: 'accounts.blFieldToFinish', review: 'accounts.blFieldReview'
}
export const fieldName = (field: BackloggdField) => t(NAMES[field])

const NOTHING: Record<NothingReason, TextKey> = {
  noStatus: 'accounts.blNoStatus', noRating: 'accounts.blNoRating', noSessions: 'accounts.blNoSessionsYet', olderPlay: 'accounts.blOlderPlay', noDate: 'accounts.blNoDate',
  notCompleted: 'accounts.blNotCompleted', noPlatform: 'accounts.blNoPlatform', notFull: 'accounts.blNotFull', noHours: 'accounts.blNoHours', noReview: 'accounts.blNoReview'
}

function shownStatus(status: string): string {
  switch (status) {
    case 'played': return t('accounts.blShownPlayed')
    case 'retired': return t('accounts.blShownRetired')
    case 'wishlist': return t('accounts.blShownWishlist')
    default: return STATUS_NAMES[status as keyof typeof STATUS_NAMES] ?? status
  }
}
const platformName = (id: number) => PLATFORM_NAMES[platformKey(id) ?? ''] ?? t('accounts.blOtherPlatform')
const starsText = (value: number) => t('game.stars', { value: String(ratingFromBackloggd(value)) })
const shorten = (text: string) => { const line = text.trim().split('\n')[0]; return line.length > 60 ? line.slice(0, 60) + '…' : line }

function valueText(field: BackloggdField, value: FieldValue): string {
  if (value === undefined || value === '' || value === 0 || value === false || value === 'none') return t('accounts.blEmpty')
  switch (field) {
    case 'status': return shownStatus(value as string)
    case 'rating': return starsText(value as number)
    case 'startedOn': case 'finishedOn': return formatDay(value as string)
    case 'platform': return platformName(value as number)
    case 'mastered': return t('common.yes')
    case 'timePlayed': case 'timeToFinish': return formatMinutes(value as number)
    case 'review': return shorten((value as GameReview).text) || t('accounts.blEmpty')
  }
}

/** What Backloggd showed for a field that needs checking, or nothing. */
export function seenText(result: BackloggdFieldResult): string | null {
  const value = result.seen?.[result.field]
  return value === undefined ? null : t('accounts.blNowShows', { value: valueText(result.field, value) })
}

function effectText(row: FieldRow, input: OursInput, manyLogs: boolean): string {
  const value = valueText(row.field, row.current)
  switch (row.kind) {
    case 'same': return t('accounts.blSame', { value })
    case 'add': return row.ticked ? t('accounts.blWillAdd') : t('accounts.blCanAdd')
    case 'replace': return row.ticked ? t('accounts.blWillReplace', { value }) : t('accounts.blCanReplace', { value })
    case 'unknown': return row.reasonKey === 'openStatusOnly' ? t('accounts.blUnknownStatus') : t('accounts.blUnknownValue')
    case 'grey':
      if (row.reasonKey === 'nothing') return t(NOTHING[nothingReason(row.field, input)])
      if (row.reasonKey === 'finishedThere') return t('accounts.blFinishedThere')
      if (row.reasonKey === 'notOffered') return t('accounts.blNotOffered')
      return manyLogs || !row.reason ? t('accounts.blNotAvailable') : row.reason
  }
}

// ----- reading Backloggd -----

const reading = new Map<string, Promise<BackloggdFields>>()
const seenStatuses = new Map<string, SeenStatus>()
const watchers = new Set<() => void>()
const watch = (listener: () => void) => { watchers.add(listener); return () => { watchers.delete(listener) } }
const tellWatchers = () => { for (const listener of watchers) listener() }

/** Reads a game's log on Backloggd: one visit. While it runs, asking again waits for the same visit. */
export function readLog(gameId: string): Promise<BackloggdFields> {
  const running = reading.get(gameId)
  if (running) return running
  const next = window.lobby.backloggd.fields(gameId).then(view => {
    if (view.read === 'read' && view.current.status) {
      seenStatuses.set(gameId, { status: view.current.status, finishedOn: view.current.finishedOn, at: Date.now() })
      tellWatchers()
    }
    return view
  }).finally(() => reading.delete(gameId))
  reading.set(gameId, next)
  return next
}

/** After disconnecting, what was read belongs to an account that may not be used again. */
export function forgetSeenStatuses() { if (seenStatuses.size > 0) { seenStatuses.clear(); tellWatchers() } }

export interface StatusOffer { status: NonNullable<GameBacklog['status']>; finishedOn: string | null }
/** Backloggd's status, when a read found one that differs from the one in GameLobbies. */
export function useStatusOffer(gameId: string, local: GameBacklog | null, sends: readonly BackloggdSend[]): StatusOffer | null {
  const seen = useSyncExternalStore(watch, () => seenStatuses.get(gameId))
  const status = local ? offeredStatus(seen, local.status, sends, gameId) : null
  return status ? { status, finishedOn: seen?.finishedOn || null } : null
}

// ----- the list -----

interface Ours { backlog: GameBacklog; info: FinishInfo; rating: number | null; review: GameReview }
/** What is chosen in the finish panel and not saved yet. */
export interface FinishDraft { completion: Completion; seconds: number | null }

/** The list of one game. Nothing is read from Backloggd until `active`. */
export function useBackloggdList(gameId: string, active: boolean, draft?: FinishDraft) {
  const finishing = !!draft
  const [ours, setOurs] = useState<Ours | null>(null)
  const [view, setView] = useState<BackloggdFields | null>(null)
  const [loading, setLoading] = useState(false)
  const [problem, setProblem] = useState('')
  const [hours, setHours] = useState<HoursChoice>('page')
  const [own, setOwn] = useState('')
  const [hoursChanged, setHoursChanged] = useState(false)
  const [edits, setEdits] = useState<BackloggdValues>({})
  const [ticks, setTicks] = useState<Ticks>({})
  const [usual] = useState(() => parseUsual(stored(TICKS_KEY)))
  const [sends, setSends] = useState<BackloggdSend[]>([])
  const [busy, setBusy] = useState(false)
  const [queued, setQueued] = useState(false)
  const live = useRef(true)
  useEffect(() => { live.current = true; return () => { live.current = false } }, [])

  const load = useCallback(async () => {
    setLoading(true); setProblem('')
    try {
      const [next, backlog, info, notes, review] = await Promise.all([
        readLog(gameId), window.lobby.backlog.get(gameId), window.lobby.backlog.finishInfo(gameId),
        inOrder(() => window.lobby.notes.get(gameId)), inOrder(() => window.lobby.reviewText.get(gameId))
      ])
      if (!live.current) return
      setOurs({ backlog, info, rating: notes.rating, review })
      setHours(startingChoice(parseHoursMemory(stored(HOURS_KEY)), gameId, hoursOptions(info))); setHoursChanged(false)
      setTicks({}); setView(next)
    } catch (caught) { if (live.current) setProblem(errorText(caught, t('accounts.blReadFailed'))) }
    finally { if (live.current) setLoading(false) }
  }, [gameId])
  const wanted = active && !view
  useEffect(() => { if (wanted) void load() }, [wanted, load])
  useEffect(() => {
    if (!active) return
    let on = true
    void window.lobby.backloggd.status().then(next => { if (on) setSends(next.sends) }).catch(() => undefined)
    const off = window.lobby.backloggd.onChanged(next => { if (on) setSends(next.sends) })
    return () => { on = false; off() }
  }, [active])

  const options = ours ? hoursOptions(ours.info) : []
  const seconds = draft ? draft.seconds : hours === 'own' ? parseHours(own) : options.find(item => item.id === hours)?.seconds ?? null
  const input: OursInput | null = ours && {
    status: draft ? draft.completion.outcome : ours.backlog.status, completion: draft ? draft.completion : completionFor(ours.backlog),
    rating: ours.rating, info: ours.info, review: ours.review, seconds, hoursChanged: !draft && hoursChanged, platform: view?.oursPlatform
  }
  const rows = input && view ? windowRows({ ...oursValues(input), ...edits }, view, ticks, usual, finishing) : []
  const count = loading ? 0 : tickedCount(rows)

  /** Puts exactly the ticked fields that are on screen in the list of sends. */
  const send = async (): Promise<boolean> => {
    if (!view || count === 0) return false
    setBusy(true); setProblem('')
    try {
      const { values, shown, logId } = buildSend(rows, view)
      await window.lobby.backloggd.sendFields(gameId, values, shown, logId)
      try { window.localStorage.setItem(TICKS_KEY, JSON.stringify({ ...usual, ...usualTicks(rows) })) } catch { /* starts with the earlier ticks next time */ }
      if (live.current) setQueued(true)
      return true
    } catch (caught) { if (live.current) setProblem(errorText(caught, t('accounts.blSendFailed'))); return false }
    finally { if (live.current) setBusy(false) }
  }
  return {
    gameId, finishing, view, input, rows, count, loading, problem, busy, queued, options, hours, own, replaces: !!waitingSend(sends, gameId), load, send,
    badHours: hours === 'own' && own.trim() !== '' && seconds === null,
    edit: (next: BackloggdValues) => setEdits(current => ({ ...current, ...next })),
    keepTicks: (next: readonly FieldRow[]) => setTicks(ticksOf(next)),
    changeHours: (choice: HoursChoice, text: string) => { setHours(choice); setOwn(text); setHoursChanged(true) }
  }
}
type List = ReturnType<typeof useBackloggdList>

const RATINGS = [10, 9, 8, 7, 6, 5, 4, 3, 2, 1]

function Editor({ row, name, list }: { row: FieldRow; name: string; list: List }) {
  if (row.field === 'rating') return <select aria-label={name} disabled={list.busy} value={String(row.value ?? '')} onChange={event => list.edit({ rating: event.target.value ? Number(event.target.value) : undefined })}>
    <option value="">{t('game.notRated')}</option>
    {RATINGS.map(value => <option key={value} value={value}>{starsText(value)}</option>)}
  </select>
  if (row.field === 'platform') {
    const choices = list.view ? platformChoices(list.view) : []
    const chosen = row.value as number | undefined
    return <select aria-label={name} disabled={list.busy} value={String(chosen ?? '')} onChange={event => list.edit({ platform: event.target.value ? Number(event.target.value) : undefined })}>
      <option value="">{t('accounts.blChoosePlatform')}</option>
      {(chosen === undefined || choices.includes(chosen) ? choices : [chosen, ...choices]).map(id => <option key={id} value={id}>{platformName(id)}</option>)}
    </select>
  }
  return <input type="date" aria-label={name} disabled={list.busy} value={(row.value as string | undefined) ?? ''} min="1970-01-01" max="2200-12-31" onChange={event => list.edit({ [row.field]: event.target.value || undefined })} />
}

function Row({ row, list }: { row: FieldRow; list: List }) {
  const id = useId()
  const { view, input } = list
  if (!view || !input) return null
  const can = canTick(row)
  const name = fieldName(row.field)
  // In the finish panel the finish date is chosen above the list.
  const editable = canEditRow(row, input.status) && !(list.finishing && row.field === 'finishedOn') && (row.field !== 'platform' || row.value !== undefined || platformChoices(view).length > 0)
  return <li className={'blf-row' + (can ? '' : ' off')}>
    <input type="checkbox" id={id} checked={row.ticked} disabled={!can || list.busy} aria-describedby={id + 'e ' + id + 'p'} onChange={event => list.keepTicks(setTick(list.rows, row.field, event.target.checked))} />
    <div className="blf-main">
      <div className="blf-line"><label htmlFor={id}>{name}</label>{editable ? <Editor row={row} name={name} list={list} /> : row.value !== undefined && <span className="blf-value">{valueText(row.field, row.value)}</span>}</div>
      <small id={id + 'e'}>{effectText(row, input, (view.logs ?? 0) > 1)}</small>
      {row.field === 'review' && can && <small id={id + 'p'}>{t('accounts.blReviewPublic')}</small>}
      {row.field === 'review' && row.value !== undefined && <details className="blf-texts"><summary>{t('accounts.blReadReview')}</summary>
        <ReviewText label={t('accounts.blReviewYours')} review={row.value as GameReview} />
        {row.kind === 'replace' && <ReviewText label={t('accounts.blReviewTheirs')} review={row.current as GameReview} />}
      </details>}
    </div>
  </li>
}

/** The list itself, without the buttons of the window around it. */
export function BackloggdList({ list, title }: { list: List; title: string }) {
  const [pastOpen, setPastOpen] = useState(false)
  const { view, input, rows, busy } = list
  const link = pageLink(view?.page)
  if (list.queued) return <p className="blf-note" role="status">{t('accounts.blQueued')}</p>
  return <>
    {list.loading && <div className="empty-inline" role="status">{t('accounts.blReading')}</div>}
    {!list.loading && view && input && <div onKeyDown={event => { if (event.key === 'Enter' && event.target instanceof HTMLInputElement) event.preventDefault() }}>
      {view.read === 'unknown' && <div className="blf-note" role="status">
        {view.message && <p>{view.message}</p>}
        {view.waitUntil !== undefined && view.waitUntil > Date.now() && <p>{t('accounts.blWaitUntil', { time: formatWhen(view.waitUntil) })}</p>}
        <p>{t('accounts.blUnknownNote')} <button type="button" className="gp-options-button" disabled={busy} onClick={() => void list.load()}>{t('accounts.blReadAgain')}</button></p>
      </div>}
      {(view.logs ?? 0) > 1 && <p className="blf-note" role="status">{t('accounts.blManyLogs')} {link && <a className="external-link inline" href={link} title={t('accounts.blOpensGame')}>{t('accounts.blOpenOn')} <ExternalLink size={12} /></a>}</p>}
      <div className="blf-tools">
        {!list.finishing && <label>{t('accounts.blHoursFor')}
          <select value={list.hours} disabled={busy} onChange={event => list.changeHours(event.target.value as HoursChoice, list.own)}>
            {list.options.map(item => <option key={item.id} value={item.id}>{item.name}{item.seconds === null ? '' : ' · ' + formatMinutes(Math.round(item.seconds / 60))}</option>)}
          </select>
        </label>}
        {!list.finishing && list.hours === 'own' && <input inputMode="decimal" value={list.own} disabled={busy} placeholder={t('game.hoursExample')} aria-label={t('game.hoursTotal')} aria-invalid={list.badHours} onChange={event => list.changeHours('own', event.target.value)} />}
        <span className="blf-all">
          <button type="button" className="gp-options-button" disabled={busy} onClick={() => list.keepTicks(setAll(rows, true))}>{t('accounts.blTickAll')}</button>
          <button type="button" className="gp-options-button" disabled={busy} onClick={() => list.keepTicks(setAll(rows, false))}>{t('accounts.blUntickAll')}</button>
        </span>
      </div>
      {list.badHours && !list.finishing && <div className="form-error" role="alert">{t('game.hoursBad')}</div>}
      <ul className="blf-list">
        {rows.map(row => <Row key={row.field} row={row} list={list} />)}
        <li className="blf-row">
          <CalendarDays size={16} aria-hidden="true" />
          <div className="blf-main">
            <div className="blf-line"><span>{t('accounts.blJournalDays')}</span><button type="button" className="secondary-button" disabled={busy} onClick={() => setPastOpen(true)}>{t('accounts.blChooseDays')}</button></div>
            <small>{t('accounts.blJournalHelp')}</small>
          </div>
        </li>
      </ul>
      {list.replaces && <p className="inline-warning">{t('accounts.blReplacesWaiting')}</p>}
      <p className="muted-text blf-public">{t('accounts.blPublic')}</p>
    </div>}
    {list.problem && <div className="form-error" role="alert">{list.problem}</div>}
    {pastOpen && createPortal(<div onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); setPastOpen(false) } }}>
      <PastSessionsDialog gameId={list.gameId} title={title} onClose={() => setPastOpen(false)} onAdded={() => setPastOpen(false)} />
    </div>, document.body)}
  </>
}

/** A review as plain text, with whose it is. */
export function ReviewText({ label, review }: { label: string; review: Pick<GameReview, 'text' | 'spoilers'> }) {
  return <div className="blf-text"><b>{label}{review.spoilers ? ' · ' + t('accounts.blSpoilers') : ''}</b><p tabIndex={0} role="group" aria-label={label}>{review.text}</p></div>
}

/** Log to Backloggd: the list for one game in a window of its own. */
export function LogToBackloggdDialog({ gameId, title, onClose }: { gameId: string; title: string; onClose(): void }) {
  const list = useBackloggdList(gameId, true)
  const ref = useRef<HTMLDivElement>(null)
  const close = useRef(onClose); close.current = onClose
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    ref.current?.focus()
    const onKey = (event: KeyboardEvent) => {
      // The list of past sessions opens on top and closes first.
      if (event.key === 'Escape' && !document.querySelector('.bl-past-modal')) close.current()
    }
    window.addEventListener('keydown', onKey)
    return () => { window.removeEventListener('keydown', onKey); before?.focus?.() }
  }, [])
  useEffect(() => { if (list.queued) ref.current?.focus() }, [list.queued])
  return createPortal(<div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal blf-modal" role="dialog" aria-modal="true" aria-label={t('accounts.blFull')} tabIndex={-1} ref={ref}>
      <div className="modal-head"><h2><ListChecks size={16} aria-hidden="true" /> {t('accounts.blFull')}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      <p className="muted-text blf-for">{title}</p>
      <BackloggdList list={list} title={title} />
      <div className="modal-actions">{list.queued
        ? <button type="button" className="primary-button" onClick={onClose}>{t('common.done')}</button>
        : <>
          <button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
          <button type="button" className="primary-button" disabled={list.busy || list.count === 0} onClick={() => void list.send()}>{t('accounts.blAddItems', { count: list.count })}</button>
        </>}</div>
    </div>
  </div>, document.body)
}
