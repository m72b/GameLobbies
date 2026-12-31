import { memo, useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { BookMarked, Check, ExternalLink, History, LogIn, ShieldCheck, TriangleAlert, X } from 'lucide-react'
import type { BackloggdEntry, BackloggdGame, BackloggdStatus, PastSession } from '../shared/types'
import { backloggdSearchUrl } from '../shared/sessions'
import { formatTime } from './format'
import { PAST_HINT, PAST_NOTE, PAST_START_NOTE, allPickable, canAddPast, dayCheck, groupPastSessions, pastStateText, pastTotals, shortDaysText, toggleDay, totalsText } from '../shared/backloggd'
import { CHECK_TEXT, STATUS_NOT_SET_TEXT, checkPageInput, entryStateText, formatDay, formatMinutes, gameLine, orderEntries, pageLink, pickNotice, pruneDismissed, statusLine } from '../shared/backloggd'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

/** The Backloggd connection for the whole window (kept by App), with the calls that change it. */
export function useBackloggd(say: (text: string) => void) {
  const [status, setStatus] = useState<BackloggdStatus | null>(null)
  const [busy, setBusy] = useState(false)
  const sayRef = useRef(say); sayRef.current = say
  useEffect(() => {
    let live = true
    void window.lobby.backloggd.status().then(next => { if (live) setStatus(next) }).catch(() => undefined)
    const off = window.lobby.backloggd.onChanged(next => { if (live) setStatus(next) })
    return () => { live = false; off() }
  }, [])
  const run = useCallback(async (action: () => Promise<BackloggdStatus>, fallback: string) => {
    setBusy(true)
    try { setStatus(await action()); return true }
    catch (error) { sayRef.current(errorText(error, fallback)); return false }
    finally { setBusy(false) }
  }, [])
  return useMemo(() => ({
    status, busy,
    /** Takes a status an API call returned (the event may not have arrived yet). */
    apply: (next: BackloggdStatus) => setStatus(next),
    connect: () => run(() => window.lobby.backloggd.connect(), 'Could not start the Backloggd sign-in'),
    cancel: () => run(() => window.lobby.backloggd.cancel(), 'Could not cancel the sign-in'),
    disconnect: () => run(() => window.lobby.backloggd.disconnect(), 'Could not disconnect Backloggd'),
    setAuto: (enabled: boolean) => run(() => window.lobby.backloggd.setAuto(enabled), 'Could not change that'),
    show: () => run(() => window.lobby.backloggd.show(), 'Could not open the Backloggd window'),
    retry: (id: string) => run(() => window.lobby.backloggd.retry(id), 'Could not try again'),
    resolve: (id: string, logged: boolean) => run(() => window.lobby.backloggd.resolve(id, logged), 'Could not save that')
  }), [status, busy, run])
}
export type Backloggd = ReturnType<typeof useBackloggd>

const NOTE_ITEMS = [
  "You sign in on Backloggd's own page. GameLobbies never sees your password.",
  'Your sign-in stays on this PC.',
  'Backloggd has no official way for apps to do this, so check its terms first. A change to the site can stop it working.',
  'What gets logged appears on your Backloggd profile.',
  'Only sessions played after you connect are logged.'
]

function EntryRow({ entry, backloggd }: { entry: BackloggdEntry; backloggd: Backloggd }) {
  const [page, setPage] = useState('')
  const [problem, setProblem] = useState('')
  const [saving, setSaving] = useState(false)
  const state = entryStateText(entry)
  const link = pageLink(entry.page)
  const save = async (event: FormEvent) => {
    event.preventDefault()
    const checked = checkPageInput(page)
    if (!checked.ok) { setProblem(checked.problem); return }
    setProblem(''); setSaving(true)
    try {
      await window.lobby.backloggd.setGame(entry.gameId, checked.page, false)
      await backloggd.retry(entry.id)
      setPage('')
    } catch (error) { setProblem(errorText(error, 'Could not save the address')) }
    finally { setSaving(false) }
  }
  const working = backloggd.busy || saving
  return <li className="bl-entry">
    <div className="bl-entry-line">
      <b className="bl-entry-title">{entry.title}</b>
      <span className="bl-entry-when">{formatDay(entry.day)} · {formatMinutes(entry.minutes)}</span>
      <span className={'bl-state ' + state.tone}>{state.label}</span>
      {link && <a className="external-link" href={link} title="Opens this game on Backloggd in your browser">Backloggd <ExternalLink size={16} /></a>}
    </div>
    {entry.statusNotSet && <small className="inline-warning">{STATUS_NOT_SET_TEXT}</small>}
    {entry.state === 'sending' && entry.message && <small>{entry.message}</small>}
    {entry.state === 'failed' && <div className="bl-entry-extra">
      {entry.message && <small className="key-row-problem">{entry.message}</small>}
      <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.retry(entry.id)}>Try again</button>
    </div>}
    {entry.state === 'needsGame' && <form className="bl-entry-extra" onSubmit={event => void save(event)}>
      {entry.message && <small>{entry.message}</small>}
      <label className="bl-address">Backloggd address of {entry.title}
        <input type="text" value={page} onChange={event => { setPage(event.target.value); setProblem('') }} placeholder="https://backloggd.com/games/…" autoComplete="off" spellCheck={false} maxLength={300} />
      </label>
      {problem && <small className="key-row-problem" role="alert">{problem}</small>}
      <div className="account-actions">
        <button type="submit" className="primary-button" disabled={working || !page.trim()}>Save</button>
        <a className="external-link" href={backloggdSearchUrl(entry.title)} title="Opens a Backloggd search for this game in your browser">Find it on Backloggd <ExternalLink size={16} /></a>
      </div>
    </form>}
    {entry.state === 'check' && <div className="bl-entry-extra">
      <small>{CHECK_TEXT}</small>
      {entry.message && <small>{entry.message}</small>}
      <div className="account-actions">
        <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.resolve(entry.id, true)}>It's there</button>
        <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.resolve(entry.id, false)}>Not there, send it</button>
      </div>
    </div>}
  </li>
}

/** Settings → Accounts: the Backloggd card. Not a store, so it sits apart from the store accounts. */
export function BackloggdCard({ backloggd }: { backloggd: Backloggd }) {
  const { status, busy } = backloggd
  const [confirming, setConfirming] = useState(false)
  const entries = useMemo(() => status ? orderEntries(status.entries) : [], [status])
  useEffect(() => { if (status?.state !== 'connected') setConfirming(false) }, [status?.state])
  return <div className="settings-card" id="settings-backloggd">
    <div className="card-heading"><div><h3>Backloggd</h3>
      {!status || status.state === 'disconnected'
        ? <p>Log your play sessions on Backloggd automatically.</p>
        : <p>{statusLine(status)}</p>}
    </div></div>
    {!status && <p className="muted-text">Checking…</p>}
    {status?.state === 'disconnected' && <>
      <div className="account-note bl-note">
        <ShieldCheck size={16} aria-hidden="true" />
        <ul>{NOTE_ITEMS.map(item => <li key={item}>{item}</li>)}</ul>
      </div>
      <div className="account-actions"><button type="button" className="primary-button" disabled={busy} onClick={() => void backloggd.connect()}><LogIn size={16} /> Connect Backloggd</button></div>
    </>}
    {status?.state === 'connecting' && <>
      {status.message && <small className="muted-text">{status.message}</small>}
      <div className="account-actions">
        <span className="account-waiting" role="status">Finish signing in in the Backloggd window</span>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void backloggd.show()}>Show window</button>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void backloggd.cancel()}>Cancel</button>
      </div>
    </>}
    {status?.state === 'needsYou' && <div className="bl-needs" role="status">
      <TriangleAlert size={16} aria-hidden="true" />
      <span>{status.message?.trim() || 'Backloggd needs you to sign in again.'}</span>
      <button type="button" className="primary-button" disabled={busy} onClick={() => void backloggd.show()}>Open Backloggd</button>
    </div>}
    {(status?.state === 'connected' || status?.state === 'needsYou') && <>
      <label className="toggle-row"><span><b>Log sessions automatically</b><small>Each finished session is added to your Backloggd journal.</small></span>
        <input type="checkbox" checked={status.auto} disabled={busy} onChange={event => void backloggd.setAuto(event.target.checked)} /></label>
      <div className="account-actions">
        {confirming
          ? <span className="confirm-group"><span>Disconnect Backloggd? Sessions stop being logged. Nothing already on Backloggd is removed.</span>
            <button type="button" className="secondary-button danger" disabled={busy} onClick={() => { setConfirming(false); void backloggd.disconnect() }}>Disconnect</button>
            <button type="button" className="secondary-button" onClick={() => setConfirming(false)}>Cancel</button></span>
          : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>Disconnect</button>}
      </div>
    </>}
    {status && status.state !== 'disconnected' && <div className="bl-activity">
      <div className="detail-label">Recent activity</div>
      {entries.length === 0
        ? <p className="muted-text">Nothing yet. Sessions you finish from now on appear here.</p>
        : <ul className="bl-entries">{entries.map(entry => <EntryRow key={entry.id} entry={entry} backloggd={backloggd} />)}</ul>}
    </div>}
  </div>
}

/**
 * A small notice for what needs the person: the sign-in ran out, or an entry needs its game or a check.
 * Each is shown once (until dismissed or opened), never for ordinary successes. It sits below the update
 * notice, away from the toast and the unknown-game prompt.
 */
export function BackloggdNotice({ status, enabled, belowUpdate, onOpen }: {
  status: BackloggdStatus | null
  /** False while the card itself is on screen. */
  enabled: boolean
  /** The update notice is showing at the top right; sit under it. */
  belowUpdate: boolean
  onOpen(): void
}) {
  const [dismissed, setDismissed] = useState<string[]>([])
  useEffect(() => {
    setDismissed(current => {
      const next = pruneDismissed(status, current)
      return next.length === current.length ? current : next
    })
  }, [status])
  const picked = enabled ? pickNotice(status, dismissed) : null
  if (!picked) return null
  const { notice, more } = picked
  const dismiss = () => setDismissed(current => [...current, notice.key])
  return <div className={'bl-notice' + (belowUpdate ? ' below-update' : '')} role="status" aria-live="polite">
    <BookMarked size={16} strokeWidth={1.5} aria-hidden="true" className="bl-notice-icon" />
    <div className="bl-notice-body">
      <b>{notice.heading}</b>
      <span>{notice.detail}</span>
      <div className="bl-notice-actions">
        <button type="button" className="primary-button" onClick={() => { dismiss(); onOpen() }}>Open in Settings</button>
        {more > 0 && <small className="bl-notice-more">{more === 1 ? '1 more' : more + ' more'}</small>}
      </div>
    </div>
    <button type="button" className="update-notice-close" title="Dismiss" aria-label="Dismiss the Backloggd notice" onClick={dismiss}><X size={16} strokeWidth={1.5} /></button>
  </div>
}

/** Game page: the Backloggd page this game is logged to, with Change and "Don't log this game". Shown only when connected. */
export function BackloggdGameRow({ gameId, title, hidden, tracked, connected, onAdded }: {
  gameId: string; title: string; hidden: boolean; tracked: boolean; connected: boolean
  /** Past sessions were queued: the new status and how many days. */
  onAdded(status: BackloggdStatus, days: number): void
}) {
  const [game, setGame] = useState<BackloggdGame | null>(null)
  const [pastOpen, setPastOpen] = useState(false)
  const [editing, setEditing] = useState(false)
  const [text, setText] = useState('')
  const [problem, setProblem] = useState('')
  const [saving, setSaving] = useState(false)
  useEffect(() => {
    setGame(null); setEditing(false); setProblem(''); setPastOpen(false)
    if (!connected) return
    let live = true
    void window.lobby.backloggd.game(gameId).then(next => { if (live) setGame(next) }).catch(() => undefined)
    return () => { live = false }
  }, [gameId, connected])
  if (!connected) return null
  const line = gameLine(game, hidden, tracked)
  const link = pageLink(line.page ?? undefined)
  const apply = async (page: string | null, excluded: boolean) => {
    setSaving(true); setProblem('')
    try { setGame(await window.lobby.backloggd.setGame(gameId, page, excluded)); setEditing(false); setText('') }
    catch (error) { setProblem(errorText(error, 'Could not save that')) }
    finally { setSaving(false) }
  }
  const submit = (event: FormEvent) => {
    event.preventDefault()
    const checked = checkPageInput(text)
    if (!checked.ok) { setProblem(checked.problem); return }
    void apply(checked.page, false)
  }
  return <div className="gp-side-block bl-game"><div className="detail-label">Backloggd</div>
    <div className="bl-game-line">
      <span>{line.text}</span>
      {link && <a className="external-link" href={link} title="Opens this game on Backloggd in your browser">Open <ExternalLink size={16} /></a>}
    </div>
    {game && !hidden && tracked && !game.excluded && !editing && <div className="bl-game-past">
      <button type="button" className="secondary-button" disabled={!game.page || saving} onClick={() => setPastOpen(true)}><History size={16} /> Add past sessions…</button>
      {!game.page && <small>Link this game to its Backloggd page first.</small>}
    </div>}
    {game && !hidden && tracked && !editing && <div className="bl-game-actions">
      {!game.excluded && <button type="button" className="secondary-button" disabled={saving} onClick={() => { setEditing(true); setText(game.source === 'user' ? game.page ?? '' : '') }}>{game.page ? 'Change link' : 'Link game'}</button>}
      {line.canReset && <button type="button" className="secondary-button" disabled={saving} onClick={() => void apply(null, false)}>Use automatic</button>}
      {line.canExclude && <button type="button" className="secondary-button" disabled={saving} title="Don't log this game on Backloggd" onClick={() => void apply(game.page && game.source === 'user' ? game.page : null, true)}>Don't log</button>}
      {game.excluded && <button type="button" className="secondary-button" disabled={saving} onClick={() => void apply(game.source === 'user' && game.page ? game.page : null, false)}><Check size={16} /> Log this game again</button>}
    </div>}
    {pastOpen && <PastSessionsDialog gameId={gameId} title={title} onClose={() => setPastOpen(false)} onAdded={(status, days) => { setPastOpen(false); onAdded(status, days) }} />}
    {editing && <form className="bl-game-edit" onSubmit={submit}>
      <label className="bl-address">Backloggd address or name
        <input type="text" value={text} onChange={event => { setText(event.target.value); setProblem('') }} placeholder="https://backloggd.com/games/…" autoComplete="off" spellCheck={false} maxLength={300} />
      </label>
      <div className="account-actions">
        <button type="submit" className="primary-button" disabled={saving || !text.trim()}>Save</button>
        <button type="button" className="secondary-button" disabled={saving} onClick={() => { setEditing(false); setProblem('') }}>Cancel</button>
      </div>
    </form>}
    {problem && <div className="form-error" role="alert">{problem}</div>}
  </div>
}

const PastRow = memo(function PastRow({ session, checked, onToggle }: { session: PastSession; checked: boolean; onToggle(id: number): void }) {
  const why = pastStateText(session.state)
  return <li className={'bl-past-row' + (why ? ' off' : '')}>
    <label>
      <input type="checkbox" checked={checked} disabled={!!why} onChange={() => onToggle(session.id)} aria-label={formatTime(session.startedAt) + ' to ' + formatTime(session.endedAt)} />
      <span className="bl-past-time">{formatTime(session.startedAt)} – {formatTime(session.endedAt)}</span>
    </label>
    <span className="bl-past-dur">{formatMinutes(session.seconds / 60)}</span>
    {why && <span className="bl-past-why">{why}</span>}
  </li>
})

/** The dialog for adding a game's past play sessions to Backloggd: pick sessions, grouped by day. */
function PastSessionsDialog({ gameId, title, onClose, onAdded }: { gameId: string; title: string; onClose(): void; onAdded(status: BackloggdStatus, days: number): void }) {
  const [sessions, setSessions] = useState<PastSession[] | null>(null)
  const [error, setError] = useState('')
  const [loadProblem, setLoadProblem] = useState('')
  const [selected, setSelected] = useState<ReadonlySet<number>>(() => new Set())
  const [sending, setSending] = useState(false)
  const dialogRef = useRef<HTMLDivElement>(null)
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null
    dialogRef.current?.focus()
    return () => { before?.focus?.() }
  }, [])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') onClose() }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])
  useEffect(() => {
    let live = true
    void window.lobby.backloggd.pastSessions(gameId)
      .then(result => { if (live) setSessions(result.sessions) })
      .catch(caught => { if (live) setLoadProblem(errorText(caught, 'Could not load the sessions')) })
    return () => { live = false }
  }, [gameId])
  const days = useMemo(() => groupPastSessions(sessions ?? []), [sessions])
  const totals = useMemo(() => pastTotals(sessions ?? [], selected), [sessions, selected])
  const toggleOne = useCallback((id: number) => setSelected(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next }), [])
  const short = shortDaysText(totals)
  const add = async () => {
    setSending(true); setError('')
    try {
      const status = await window.lobby.backloggd.addSessions(gameId, (sessions ?? []).filter(item => selected.has(item.id) && !totals.shortDays.includes(item.day)).map(item => item.id))
      onAdded(status, totals.days - totals.shortDays.length)
    } catch (caught) { setError(errorText(caught, 'Could not add the sessions')); setSending(false) }
  }
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal bl-past-modal" role="dialog" aria-modal="true" aria-label="Add past sessions to Backloggd" tabIndex={-1} ref={dialogRef}>
      <div className="modal-head">
        <h2><History size={16} /> Add past sessions to Backloggd</h2>
        <button type="button" aria-label="Close" onClick={onClose}><X size={16} /></button>
      </div>
      <p className="muted-text bl-past-for">{title}</p>
      <p className="bl-past-note">{PAST_NOTE} {PAST_START_NOTE}</p>
      {sessions === null && !loadProblem && <div className="empty-inline" role="status">Loading sessions…</div>}
      {loadProblem && <div className="form-error" role="alert">{loadProblem}</div>}
      {sessions && sessions.length === 0 && <div className="empty-inline">No finished sessions yet</div>}
      {sessions && sessions.length > 0 && <>
        <div className="bl-past-tools">
          <button type="button" className="gp-options-button" disabled={sending} onClick={() => setSelected(new Set(allPickable(days)))}>Select all</button>
          <button type="button" className="gp-options-button" disabled={sending} onClick={() => setSelected(new Set())}>Select none</button>
        </div>
        <div className="bl-past-list">
          {days.map(day => {
            const check = dayCheck(day, selected)
            return <section key={day.day} className="bl-past-day">
              <label className="bl-past-day-head">
                <input type="checkbox" checked={check === 'all'} disabled={day.pickable.length === 0 || sending} ref={element => { if (element) element.indeterminate = check === 'some' }} onChange={() => setSelected(current => toggleDay(day, current))} />
                <b>{formatDay(day.day)}</b>
                <span className="bl-past-dur">{formatMinutes(day.seconds / 60)}</span>
              </label>
              <ul>{day.sessions.map(session => <PastRow key={session.id} session={session} checked={selected.has(session.id)} onToggle={toggleOne} />)}</ul>
            </section>
          })}
        </div>
      </>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="bl-past-foot">
        <div className="bl-past-sum">
          <b>{totalsText(totals)}</b>
          {short && <small className="inline-warning" role="status">{short}</small>}
          <small className="muted-text">{PAST_HINT}</small>
        </div>
        <div className="modal-actions">
          <button type="button" className="secondary-button" onClick={onClose}>Cancel</button>
          <button type="button" className="primary-button" disabled={sending || !canAddPast(totals)} onClick={() => void add()}>{sending ? 'Adding…' : 'Add to Backloggd'}</button>
        </div>
      </div>
    </div>
  </div>
}
