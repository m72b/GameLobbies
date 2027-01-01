// The Backloggd logging card, its notices and the per-game row on the game page.

import { memo, useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { BookMarked, Check, ExternalLink, History, LogIn, ShieldCheck, TriangleAlert, X } from 'lucide-react'
import type { BackloggdEntry, BackloggdGame, BackloggdStatus, PastSession } from '../shared/types'
import { backloggdSearchUrl } from '../shared/sessions'
import { t } from '../shared/i18n'
import { useLanguage } from './language'
import { formatTime } from './format'
import { allPickable, canAddPast, dayCheck, groupPastSessions, pastDurationText, pastHint, pastNote, pastStartNote, pastStateText, pastTotals, shortDaysText, toggleDay, totalsText, waitText } from '../shared/backloggd'
import { checkPageInput, checkText, entryStateText, formatDay, formatMinutes, gameLine, orderEntries, pageLink, pickNotice, pruneDismissed, statusLine, statusNotSetText } from '../shared/backloggd'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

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
    apply: (next: BackloggdStatus) => setStatus(next),
    connect: () => run(() => window.lobby.backloggd.connect(), t('accounts.blConnectFailed')),
    cancel: () => run(() => window.lobby.backloggd.cancel(), t('accounts.cancelFailed')),
    disconnect: () => run(() => window.lobby.backloggd.disconnect(), t('accounts.blDisconnectFailed')),
    setAuto: (enabled: boolean) => run(() => window.lobby.backloggd.setAuto(enabled), t('accounts.blChangeFailed')),
    show: () => run(() => window.lobby.backloggd.show(), t('accounts.blShowFailed')),
    retry: (id: string) => run(() => window.lobby.backloggd.retry(id), t('accounts.blRetryFailed')),
    resolve: (id: string, logged: boolean) => run(() => window.lobby.backloggd.resolve(id, logged), t('accounts.blSaveFailed'))
  }), [status, busy, run])
}
export type Backloggd = ReturnType<typeof useBackloggd>

const NOTE_ITEMS = ['accounts.blNote1', 'accounts.blNote2', 'accounts.blNote3', 'accounts.blNote4', 'accounts.blNote5'] as const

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
    } catch (error) { setProblem(errorText(error, t('accounts.blAddressFailed'))) }
    finally { setSaving(false) }
  }
  const working = backloggd.busy || saving
  return <li className="bl-entry">
    <div className="bl-entry-line">
      <b className="bl-entry-title">{entry.title}</b>
      <span className="bl-entry-when">{formatDay(entry.day)} · {formatMinutes(entry.minutes)}</span>
      <span className={'bl-state ' + state.tone}>{state.label}</span>
      {link && <a className="external-link" href={link} title={t('accounts.blOpensGame')}>Backloggd <ExternalLink size={16} /></a>}{/* i18n-same */}
    </div>
    {entry.statusNotSet && <small className="inline-warning">{statusNotSetText()}</small>}
    {entry.state === 'sending' && entry.message && <small>{entry.message}</small>}
    {entry.state === 'failed' && <div className="bl-entry-extra">
      {entry.message && <small className="key-row-problem">{entry.message}</small>}
      <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.retry(entry.id)}>{t('common.retry')}</button>
    </div>}
    {entry.state === 'needsGame' && <form className="bl-entry-extra" onSubmit={event => void save(event)}>
      {entry.message && <small>{entry.message}</small>}
      <label className="bl-address">{t('accounts.blAddressOf', { title: entry.title })}
        <input type="text" value={page} onChange={event => { setPage(event.target.value); setProblem('') }} placeholder="https://backloggd.com/games/…" /* i18n-same */ autoComplete="off" spellCheck={false} maxLength={300} />
      </label>
      {problem && <small className="key-row-problem" role="alert">{problem}</small>}
      <div className="account-actions">
        <button type="submit" className="primary-button" disabled={working || !page.trim()}>{t('common.save')}</button>
        <a className="external-link" href={backloggdSearchUrl(entry.title)} title={t('accounts.blOpensSearch')}>{t('accounts.blFindIt')} <ExternalLink size={16} /></a>
      </div>
    </form>}
    {entry.state === 'check' && <div className="bl-entry-extra">
      <small>{checkText()}</small>
      {entry.message && <small>{entry.message}</small>}
      <div className="account-actions">
        <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.resolve(entry.id, true)}>{t('accounts.blItsThere')}</button>
        <button type="button" className="secondary-button" disabled={working} onClick={() => void backloggd.resolve(entry.id, false)}>{t('accounts.blNotThere')}</button>
      </div>
    </div>}
  </li>
}

export function BackloggdCard({ backloggd }: { backloggd: Backloggd }) {
  const { status, busy } = backloggd
  const [confirming, setConfirming] = useState(false)
  const entries = useMemo(() => status ? orderEntries(status.entries) : [], [status])
  const wait = waitText(status)
  useEffect(() => { if (status?.state !== 'connected') setConfirming(false) }, [status?.state])
  return <div className="settings-card" id="settings-backloggd">
    <div className="card-heading"><div><h3>Backloggd</h3>{/* i18n-same */}
      {!status || status.state === 'disconnected'
        ? <p>{t('accounts.blIntro')}</p>
        : <p>{statusLine(status)}</p>}
    </div></div>
    {!status && <p className="muted-text">{t('accounts.blCheckingDots')}</p>}
    {status?.state === 'disconnected' && <>
      <div className="account-note bl-note">
        <ShieldCheck size={16} aria-hidden="true" />
        <ul>{NOTE_ITEMS.map(item => <li key={item}>{t(item)}</li>)}</ul>
      </div>
      <div className="account-actions"><button type="button" className="primary-button" disabled={busy} onClick={() => void backloggd.connect()}><LogIn size={16} /> {t('accounts.blConnect')}</button></div>
    </>}
    {status?.state === 'connecting' && <>
      {status.message && <small className="muted-text">{status.message}</small>}
      <div className="account-actions">
        <span className="account-waiting" role="status">{t('accounts.blFinish')}</span>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void backloggd.show()}>{t('accounts.blShowWindow')}</button>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void backloggd.cancel()}>{t('common.cancel')}</button>
      </div>
    </>}
    {status?.state === 'needsYou' && <div className="bl-needs" role="status">
      <TriangleAlert size={16} aria-hidden="true" />
      <span>{status.message?.trim() || t('accounts.blSignInAgain')}</span>
      <button type="button" className="primary-button" disabled={busy} onClick={() => void backloggd.show()}>{t('accounts.blOpen')}</button>
    </div>}
    {(status?.state === 'connected' || status?.state === 'needsYou') && <>
      {wait && <p className="muted-text" role="status">{wait} {t('accounts.blWaitKept')}</p>}
      <label className="toggle-row"><span><b>{t('accounts.blAuto')}</b><small>{t('accounts.blAutoHelp')}</small></span>
        <input type="checkbox" checked={status.auto} disabled={busy} onChange={event => void backloggd.setAuto(event.target.checked)} /></label>
      <div className="account-actions">
        {confirming
          ? <span className="confirm-group"><span>{t('accounts.blConfirmDisconnect')}</span>
            <button type="button" className="secondary-button danger" disabled={busy} onClick={() => { setConfirming(false); void backloggd.disconnect() }}>{t('accounts.blDisconnect')}</button>
            <button type="button" className="secondary-button" onClick={() => setConfirming(false)}>{t('common.cancel')}</button></span>
          : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>{t('accounts.blDisconnect')}</button>}
      </div>
    </>}
    {status && status.state !== 'disconnected' && <div className="bl-activity">
      <div className="detail-label">{t('accounts.blRecent')}</div>
      {entries.length === 0
        ? <p className="muted-text">{t('accounts.blNothingYet')}</p>
        : <ul className="bl-entries">{entries.map(entry => <EntryRow key={entry.id} entry={entry} backloggd={backloggd} />)}</ul>}
    </div>}
  </div>
}

export function BackloggdNotice({ status, enabled, belowUpdate, onOpen }: {
  status: BackloggdStatus | null
  enabled: boolean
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
        <button type="button" className="primary-button" onClick={() => { dismiss(); onOpen() }}>{t('accounts.blOpenSettings')}</button>
        {more > 0 && <small className="bl-notice-more">{t('accounts.blMore', { count: String(more) })}</small>}
      </div>
    </div>
    <button type="button" className="update-notice-close" title={t('accounts.blDismiss')} aria-label={t('accounts.blDismissNotice')} onClick={dismiss}><X size={16} strokeWidth={1.5} /></button>
  </div>
}

export function BackloggdGameRow({ gameId, title, hidden, tracked, connected, onAdded }: {
  gameId: string; title: string; hidden: boolean; tracked: boolean; connected: boolean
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
    catch (error) { setProblem(errorText(error, t('accounts.blSaveFailed'))) }
    finally { setSaving(false) }
  }
  const submit = (event: FormEvent) => {
    event.preventDefault()
    const checked = checkPageInput(text)
    if (!checked.ok) { setProblem(checked.problem); return }
    void apply(checked.page, false)
  }
  return <div className="gp-side-block bl-game"><div className="detail-label">Backloggd</div>{/* i18n-same */}
    <div className="bl-game-line">
      <span>{line.text}</span>
      {link && <a className="external-link" href={link} title={t('accounts.blOpensGame')}>{t('common.open')} <ExternalLink size={16} /></a>}
    </div>
    {game && !hidden && tracked && !game.excluded && !editing && <div className="bl-game-past">
      <button type="button" className="secondary-button" disabled={!game.page || saving} onClick={() => setPastOpen(true)}><History size={16} /> {t('accounts.blAddPast')}</button>
      {!game.page && <small>{t('accounts.blLinkFirst')}</small>}
    </div>}
    {game && !hidden && tracked && !editing && <div className="bl-game-actions">
      {!game.excluded && <button type="button" className="secondary-button" disabled={saving} onClick={() => { setEditing(true); setText(game.source === 'user' ? game.page ?? '' : '') }}>{game.page ? t('accounts.blChangeLink') : t('accounts.blLinkGame')}</button>}
      {line.canReset && <button type="button" className="secondary-button" disabled={saving} onClick={() => void apply(null, false)}>{t('accounts.blUseAuto')}</button>}
      {line.canExclude && <button type="button" className="secondary-button" disabled={saving} title={t('accounts.blDontLogTitle')} onClick={() => void apply(game.page && game.source === 'user' ? game.page : null, true)}>{t('accounts.blDontLog')}</button>}
      {game.excluded && <button type="button" className="secondary-button" disabled={saving} onClick={() => void apply(game.source === 'user' && game.page ? game.page : null, false)}><Check size={16} /> {t('accounts.blLogAgain')}</button>}
    </div>}
    {pastOpen && <PastSessionsDialog gameId={gameId} title={title} onClose={() => setPastOpen(false)} onAdded={(status, days) => { setPastOpen(false); onAdded(status, days) }} />}
    {editing && <form className="bl-game-edit" onSubmit={submit}>
      <label className="bl-address">{t('accounts.blAddressOrName')}
        <input type="text" value={text} onChange={event => { setText(event.target.value); setProblem('') }} placeholder="https://backloggd.com/games/…" /* i18n-same */ autoComplete="off" spellCheck={false} maxLength={300} />
      </label>
      <div className="account-actions">
        <button type="submit" className="primary-button" disabled={saving || !text.trim()}>{t('common.save')}</button>
        <button type="button" className="secondary-button" disabled={saving} onClick={() => { setEditing(false); setProblem('') }}>{t('common.cancel')}</button>
      </div>
    </form>}
    {problem && <div className="form-error" role="alert">{problem}</div>}
  </div>
}

const PastRow = memo(function PastRow({ session, checked, onToggle }: { session: PastSession; checked: boolean; onToggle(id: number): void }) {
  useLanguage()
  const why = pastStateText(session.state)
  return <li className={'bl-past-row' + (why ? ' off' : '')}>
    <label>
      <input type="checkbox" checked={checked} disabled={!!why} onChange={() => onToggle(session.id)} aria-label={t('accounts.blTimeRange', { start: formatTime(session.startedAt), end: formatTime(session.endedAt) })} />
      <span className="bl-past-time">{t('accounts.blTimeSpan', { start: formatTime(session.startedAt), end: formatTime(session.endedAt) })}</span>
    </label>
    <span className="bl-past-dur">{formatMinutes(session.seconds / 60)}</span>
    {why && <span className="bl-past-why">{why}</span>}
  </li>
})

function PastSessionsDialog({ gameId, title, onClose, onAdded }: { gameId: string; title: string; onClose(): void; onAdded(status: BackloggdStatus, days: number): void }) {
  const [sessions, setSessions] = useState<PastSession[] | null>(null)
  const [plan, setPlan] = useState<{ batch: number; ends: number[] }>({ batch: 1, ends: [] })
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
      .then(result => { if (live) { setSessions(result.sessions); setPlan({ batch: result.batch, ends: result.ends }) } })
      .catch(caught => { if (live) setLoadProblem(errorText(caught, t('accounts.blLoadFailed'))) })
    return () => { live = false }
  }, [gameId])
  const days = useMemo(() => groupPastSessions(sessions ?? []), [sessions])
  const totals = useMemo(() => pastTotals(sessions ?? [], selected), [sessions, selected])
  const toggleOne = useCallback((id: number) => setSelected(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next }), [])
  const short = shortDaysText(totals)
  const takes = pastDurationText(totals.days - totals.shortDays.length, plan.batch, plan.ends)
  const add = async () => {
    setSending(true); setError('')
    try {
      const status = await window.lobby.backloggd.addSessions(gameId, (sessions ?? []).filter(item => selected.has(item.id) && !totals.shortDays.includes(item.day)).map(item => item.id))
      onAdded(status, totals.days - totals.shortDays.length)
    } catch (caught) { setError(errorText(caught, t('accounts.blAddFailed'))); setSending(false) }
  }
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal bl-past-modal" role="dialog" aria-modal="true" aria-label={t('accounts.blPastTitle')} tabIndex={-1} ref={dialogRef}>
      <div className="modal-head">
        <h2><History size={16} /> {t('accounts.blPastTitle')}</h2>
        <button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button>
      </div>
      <p className="muted-text bl-past-for">{title}</p>
      <p className="bl-past-note">{pastNote()} {pastStartNote()}</p>
      {sessions === null && !loadProblem && <div className="empty-inline" role="status">{t('accounts.blLoadingSessions')}</div>}
      {loadProblem && <div className="form-error" role="alert">{loadProblem}</div>}
      {sessions && sessions.length === 0 && <div className="empty-inline">{t('accounts.blNoSessions')}</div>}
      {sessions && sessions.length > 0 && <>
        <div className="bl-past-tools">
          <button type="button" className="gp-options-button" disabled={sending} onClick={() => setSelected(new Set(allPickable(days)))}>{t('accounts.blSelectAll')}</button>
          <button type="button" className="gp-options-button" disabled={sending} onClick={() => setSelected(new Set())}>{t('accounts.blSelectNone')}</button>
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
          {takes && <small className="muted-text">{takes}</small>}
          <small className="muted-text">{pastHint()}</small>
        </div>
        <div className="modal-actions">
          <button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
          <button type="button" className="primary-button" disabled={sending || !canAddPast(totals)} onClick={() => void add()}>{sending ? t('accounts.blAdding') : t('accounts.blAddTo')}</button>
        </div>
      </div>
    </div>
  </div>
}
