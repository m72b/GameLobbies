// The Achievements section of the game page: official achievements and the player's progress.
// The backend (Rust) does all the fetching and caching and keeps the keys; this shows the cached
// view at once, asks for a refresh, and hides the details of locked hidden achievements.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Check, EyeOff, Lock, RefreshCw, Trophy, X } from 'lucide-react'
import type { AchievementProblem, AchievementProvider, AchievementsView } from '../shared/types'
import { COLLAPSED_COUNT, clampPercent, fixedInSettings, formatPercent, mayHaveNewCredentials, noProgressNote, orderAchievements, originNote, parseSteamAppId, providerName, PROVIDERS, settingsPage, summaryText, toRow, visibleAchievements, type AchievementFilter, type AchievementRow } from '../shared/achievements'
import { formatDate, formatTime } from './format'
import './achievements.css'

const errorText = (reason: unknown, fallback: string) => reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : fallback

interface Token { gameId: string; seq: number; applied: number; inflight: number }

/**
 * The achievements of one game: the cached view first, then a refresh (the backend skips the
 * network when the data is recent). A result of another game, or one older than a result already
 * shown, is dropped. The page is unmounted while Settings is open, so coming back re-checks; a
 * window focus also re-checks while a missing or rejected key is the problem.
 */
export function useAchievements(gameId: string, storeIds = '') {
  const [state, setState] = useState<AchievementsView | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const token = useRef<Token>({ gameId, seq: 0, applied: 0, inflight: 0 })
  const current = useRef<AchievementsView | null>(null)
  current.current = state

  const request = useCallback((job: (id: string) => Promise<AchievementsView>, track: boolean) => {
    const mine = token.current
    // A cache read shares the place of the newest request: it never makes a refresh that is
    // still on its way (and will know more) look outdated.
    const order = track ? ++mine.seq : mine.seq
    if (track) { mine.inflight++; setBusy(true); setError('') }
    return job(mine.gameId).then(next => {
      if (mine !== token.current) return
      if (order >= mine.applied) { mine.applied = order; setState(next); if (track) setError('') }
    }).catch(reason => {
      if (track && mine === token.current) setError(errorText(reason, 'Could not load achievements'))
    }).finally(() => {
      if (track && mine === token.current) { mine.inflight--; setBusy(mine.inflight > 0) }
    })
  }, [])

  useEffect(() => {
    const mine: Token = { gameId, seq: 0, applied: 0, inflight: 0 }
    token.current = mine
    setState(null); setBusy(false); setError('')
    const api = window.lobby.achievements
    const load = () => { void request(id => api.get(id), false); void request(id => api.refresh(id, false), true) }
    load()
    const off = api.onChanged(event => { if (event.gameId === gameId) void request(id => api.get(id), false) })
    const recheck = () => {
      if (document.visibilityState === 'hidden' || mine.inflight > 0) return
      const view = current.current
      if (view && mayHaveNewCredentials(view)) load()
    }
    window.addEventListener('focus', recheck)
    document.addEventListener('visibilitychange', recheck)
    return () => { off(); window.removeEventListener('focus', recheck); document.removeEventListener('visibilitychange', recheck); if (token.current === mine) token.current = { gameId: '', seq: 0, applied: 0, inflight: 0 } }
  }, [gameId, request])

  // The open game gained or lost a Steam or GOG route (linked or unlinked): its source may differ.
  const seenIds = useRef({ gameId, storeIds })
  useEffect(() => {
    const before = seenIds.current
    seenIds.current = { gameId, storeIds }
    if (before.gameId === gameId && before.storeIds !== storeIds) void request(id => window.lobby.achievements.refresh(id, false), true)
  }, [gameId, storeIds, request])

  const refresh = useCallback((force: boolean) => request(id => window.lobby.achievements.refresh(id, force), true), [request])
  /** Shows a view the backend returned (it counts as newer than anything still on its way). */
  const apply = useCallback((next: AchievementsView) => {
    const mine = token.current
    if (next.gameId !== mine.gameId) return
    mine.applied = ++mine.seq
    setState(next); setError('')
  }, [])
  const view = state && state.gameId === gameId ? state : null
  return { view, busy, error, refresh, apply }
}

export type AchievementsState = ReturnType<typeof useAchievements>

export function Icon({ src, locked, masked }: { src: string | null; locked: boolean; masked: boolean }) {
  const [failed, setFailed] = useState(false)
  if (masked) return <span className="ach-icon fallback" aria-hidden="true"><EyeOff size={16} /></span>
  if (!src || failed) return <span className={'ach-icon fallback' + (locked ? ' locked' : '')} aria-hidden="true"><Trophy size={16} /></span>
  return <img className={'ach-icon' + (locked ? ' locked' : '')} src={src} alt="" loading="lazy" decoding="async" width={40} height={40} onError={() => setFailed(true)} />
}

function Row({ row, known, revealed, onToggle }: { row: AchievementRow; known: boolean; revealed: boolean; onToggle(): void }) {
  const locked = known && !row.unlocked
  const percent = formatPercent(row.globalPercent)
  return <li className={'ach-row' + (row.unlocked ? ' unlocked' : locked ? ' locked' : '') + (row.masked ? ' masked' : '')}>
    <Icon key={row.icon ?? ''} src={row.icon} locked={locked} masked={row.masked} />
    <div className="ach-main">
      <div className="ach-name">{row.name}</div>
      {row.description && <div className="ach-desc">{row.description}</div>}
      {row.masked && <button type="button" className="link-button ach-reveal" onClick={onToggle}>Reveal</button>}
      {!row.masked && row.hidden && !row.unlocked && revealed && <button type="button" className="link-button ach-reveal" onClick={onToggle}>Hide again</button>}
    </div>
    <div className="ach-state">
      {row.unlocked
        ? <span className="ach-unlocked" title={row.unlockedAt ? formatDate(row.unlockedAt) + ', ' + formatTime(row.unlockedAt) : undefined}><Check size={14} aria-hidden="true" /> {row.unlockedAt ? 'Unlocked ' + formatDate(row.unlockedAt) : 'Unlocked'}</span>
        : locked ? <span className="ach-locked"><Lock size={14} aria-hidden="true" /> Locked</span> : null}
      {percent && <span className="ach-global">{percent} of players</span>}
    </div>
  </li>
}

function ProblemNote({ problem, provider, stale, updatedAt }: { problem: AchievementProblem; provider: AchievementProvider; stale: boolean; updatedAt: number | null }) {
  const alert = problem.kind === 'rejected'
  const page = settingsPage(provider)
  return <div className="ach-note" role={alert ? 'alert' : 'status'}>
    <span>{problem.message}</span>
    {stale && <span className="ach-note-sub">{updatedAt ? 'Showing the last saved data from ' + formatDate(updatedAt) + ' at ' + formatTime(updatedAt) + '.' : 'Showing the last saved data.'}</span>}
    {fixedInSettings(problem.kind) && <button type="button" className="secondary-button ach-note-button" onClick={() => void window.lobby.settings.open(page.section)}>{page.label}</button>}
  </div>
}

/** Link a game that is not from Steam to its Steam App ID (or change the one it has). Only shows achievements. */
function LinkDialog({ gameId, title, view, onSaved, onClose }: { gameId: string; title: string; view: AchievementsView; onSaved(view: AchievementsView): void; onClose(): void }) {
  const manual = !!view.source?.manual
  const [text, setText] = useState(manual && view.source ? view.source.externalId : '')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    // Capture phase so the page-level Escape (back to library) does not also fire.
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.stopImmediatePropagation(); event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose])
  const run = async (job: () => Promise<AchievementsView>, fallback: string) => {
    setBusy(true); setError('')
    try { onSaved(await job()) }
    catch (reason) { setError(errorText(reason, fallback)); setBusy(false) }
  }
  const save = () => {
    const appId = parseSteamAppId(text)
    if (!appId) { setError('Enter the Steam App ID (a number) or the address of the game\u2019s Steam store page.'); return }
    void run(() => window.lobby.achievements.setSource(gameId, appId), 'Could not link this game')
  }
  const name = PROVIDERS.steam.name
  // In a portal, so the dialog covers the window however far the game page is scrolled.
  return createPortal(<div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal link-modal ach-dialog" role="dialog" aria-modal="true" aria-labelledby="ach-dialog-title">
      <div className="modal-head"><h2 id="ach-dialog-title">{view.source?.provider === 'steam' ? 'Change ' + PROVIDERS.steam.idLabel : 'Link to ' + name}</h2><button type="button" aria-label="Close" onClick={onClose}><X size={16} /></button></div>
      <p>Show the official {name} achievements for <b>{title}</b>. Progress comes from {name}, or from the {name} app on this PC.</p>
      <form onSubmit={event => { event.preventDefault(); save() }}>
        <label>{PROVIDERS.steam.idLabel} or store page address
          <input value={text} onChange={event => { setText(event.target.value); setError('') }} placeholder="620 or store.steampowered.com/app/620" maxLength={300} autoFocus spellCheck={false} autoComplete="off" aria-invalid={!!error} aria-describedby="ach-dialog-help" />
        </label>
        <p id="ach-dialog-help" className="muted-text">It is {PROVIDERS.steam.idHelp}.</p>
        {error && <div className="form-error" role="alert">{error}</div>}
        <p className="muted-text">This only shows achievements. It does not change how the game launches and it does not unlock anything.</p>
        <div className="modal-actions">
          {manual && <button type="button" className="secondary-button" disabled={busy} onClick={() => void run(() => window.lobby.achievements.clearSource(gameId), 'Could not remove the link')}>Remove link</button>}
          <button type="button" className="secondary-button" onClick={onClose}>Cancel</button>
          <button type="submit" className="primary-button" disabled={busy}>Save</button>
        </div>
      </form>
    </div>
  </div>, document.body)
}

/** The state comes from the game page (one set of requests, shared with the Memories timeline). */
export function AchievementsSection({ gameId, title, state }: { gameId: string; title: string; state: AchievementsState }) {
  const { view, busy, error, refresh, apply } = state
  const [filter, setFilter] = useState<AchievementFilter>('all')
  const [expanded, setExpanded] = useState(false)
  const [revealed, setRevealed] = useState<ReadonlySet<string>>(() => new Set())
  const [linking, setLinking] = useState(false)
  // A different game starts again: collapsed, unfiltered and with every hidden achievement hidden.
  useEffect(() => { setFilter('all'); setExpanded(false); setRevealed(new Set()); setLinking(false) }, [gameId])
  const closeLink = useCallback(() => setLinking(false), [])

  const known = view?.progress !== 'unknown'
  const shown = useMemo(() => view ? visibleAchievements(view.achievements, filter, expanded) : { rows: [], matching: 0 }, [view, filter, expanded])
  const toggle = (id: string) => setRevealed(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next })

  if (!view) return <section className="ach" aria-labelledby="ach-title">
    <div className="gp-activity-head"><h2 id="ach-title">Achievements</h2></div>
    <div className="ach-quiet" role="status">{error || 'Loading achievements\u2026'}</div>
  </section>

  const name = view.source ? providerName(view.source.provider) : ''
  const hasData = view.checked
  const stale = hasData && known && !!view.problem
  const count = orderAchievements(view.achievements).length
  const many = count > COLLAPSED_COUNT
  const pct = clampPercent(view.percent)

  return <section className="ach" aria-labelledby="ach-title">
    <div className="gp-activity-head">
      <h2 id="ach-title">Achievements</h2>
      {view.source && <button type="button" className="secondary-button ach-refresh" disabled={busy} aria-label="Refresh achievements" title={'Ask ' + name + ' for the latest'} onClick={() => void refresh(true)}><RefreshCw size={16} className={busy ? 'ach-spin' : undefined} aria-hidden="true" /> Refresh</button>}
    </div>

    {!view.source && <div className="ach-link-block">
      <p>Got this game outside Steam? Link it to its Steam App ID to see its official achievements.</p>
      <button type="button" className="secondary-button" onClick={() => setLinking(true)}>Link to Steam</button>
    </div>}

    {view.source && !hasData && (view.problem
      ? <ProblemNote problem={view.problem} provider={view.source.provider} stale={false} updatedAt={null} />
      : error
        ? <div className="ach-note" role="alert"><span>{error}</span></div>
        : <div className="ach-quiet" role="status">{busy ? 'Loading achievements\u2026' : 'Achievements have not been loaded yet. Choose Refresh to try again.'}</div>)}

    {view.source && hasData && count === 0 && <>
      <div className="ach-quiet">{name} lists no achievements for this game.</div>
      {view.problem && <ProblemNote problem={view.problem} provider={view.source.provider} stale={stale} updatedAt={view.updatedAt} />}
    </>}

    {view.source && hasData && count > 0 && <>
      <div className="ach-summary">
        <b>{summaryText({ total: count, unlocked: view.unlocked, progress: view.progress })}</b>
        {known && <span className="ach-pct">{pct}%</span>}
      </div>
      {known && <div className="ach-bar" role="progressbar" aria-label="Achievements unlocked" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-valuetext={view.unlocked + ' of ' + count + ' unlocked'}><span style={{ width: pct + '%' }} /></div>}
      {view.problem && <ProblemNote problem={view.problem} provider={view.source.provider} stale={stale} updatedAt={view.updatedAt} />}
      {originNote(view) && <div className="ach-quiet">{originNote(view)}</div>}
      {view.progress === 'none' && <div className="ach-quiet" role="status">{noProgressNote(view.source)}</div>}
      {error && <div className="ach-note" role="alert"><span>{error}</span></div>}

      {many && known && <div className="segmented ach-filter" role="group" aria-label="Show achievements">
        {([['all', 'All'], ['unlocked', 'Unlocked'], ['locked', 'Locked']] as const).map(([id, label]) =>
          <button key={id} type="button" className={filter === id ? 'active' : ''} aria-pressed={filter === id} onClick={() => setFilter(id)}>{label}</button>)}
      </div>}

      {shown.matching === 0
        ? <div className="ach-quiet">No {filter} achievements.</div>
        : <ul className="ach-list">{shown.rows.map(item => {
          const row = toRow(item, revealed.has(item.id))
          return <Row key={item.id} row={row} known={known} revealed={revealed.has(item.id)} onToggle={() => toggle(item.id)} />
        })}</ul>}

      {shown.matching > COLLAPSED_COUNT && <button type="button" className="secondary-button ach-more" aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>{expanded ? 'Show fewer' : 'Show all ' + shown.matching}</button>}
    </>}

    {view.source && <div className="ach-foot">
      <span>{PROVIDERS[view.source.provider].idLabel} {view.source.externalId}{view.source.manual ? ' \u00b7 linked by you' : ''}</span>
      <button type="button" className="link-button" onClick={() => setLinking(true)}>{view.source.provider === 'steam' ? 'Change ' + PROVIDERS.steam.idLabel : 'Use Steam\u2019s list instead'}</button>
    </div>}

    {linking && <LinkDialog gameId={gameId} title={title} view={view} onClose={closeLink}
      onSaved={next => { apply(next); setLinking(false); setRevealed(new Set()); void refresh(true) }} />}
  </section>
}
