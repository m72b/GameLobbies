// The Achievements section of the game page: official achievements and the player's progress,
// from Steam, GOG and RetroAchievements (a switch when a game has several). The backend (Rust) does
// all the fetching and caching and keeps the keys; this shows the cached view at once, asks for a
// refresh, and hides the details of locked hidden achievements.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Check, Lock, RefreshCw, X } from 'lucide-react'
import type { AchievementProblem, AchievementProvider, AchievementsView, RetroGame } from '../shared/types'
import { COLLAPSED_COUNT, barPercents, clampPercent, fixedInSettings, formatPercent, gameLine, matchText, mayHaveNewCredentials, needsFirstLoad, noProgressNote, orderAchievements, originNote, parseSteamAppId, pickProvider, pointsLabel, pointsSummary, providerName, PROVIDERS, retroNoSetText, retroSignature, retroStage, settingsPage, showProviderSwitch, summaryText, toRow, viewSummary, visibleAchievements, type AchievementFilter, type AchievementRow } from '../shared/achievements'
import type { AchievementSet } from '../shared/memories'
import { formatDate, formatTime } from './format'
import { ProviderIcon } from './store-icons'
import { GameThumb, HardcoreMark, Icon, errorText } from './achievement-parts'
import { RetroMatchDialog } from './retro-match'
import './achievements.css'

interface Token { gameId: string; seq: number; applied: number; inflight: number }

/** One provider's view of the open game, with its own requests. */
export interface ProviderState { view: AchievementsView | null; busy: boolean; error: string; refresh(force: boolean): Promise<void>; apply(next: AchievementsView): void }
/** Every provider of the open game (`providers`, the first one first) and their states. */
export interface AchievementsState { providers: AchievementProvider[]; states: Partial<Record<AchievementProvider, ProviderState>>; primary: ProviderState }

/**
 * The achievements of one game from one provider (`undefined`: the game's first): the cached view
 * first, then a refresh (the backend skips the network when the data is recent). A result of
 * another game, or one older than a result already shown, is dropped. The page is unmounted while
 * Settings is open, so coming back re-checks; a window focus also re-checks while a missing or
 * rejected key is the problem.
 */
function useProviderView(gameId: string, provider: AchievementProvider | undefined, storeIds: string, enabled: boolean): ProviderState {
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
      if (mine !== token.current) return undefined
      if (order >= mine.applied) { mine.applied = order; setState(next); if (track) setError('') }
      return next
    }).catch(reason => {
      if (track && mine === token.current) setError(errorText(reason, 'Could not load achievements'))
      return undefined
    }).finally(() => {
      if (track && mine === token.current) { mine.inflight--; setBusy(mine.inflight > 0) }
    })
  }, [])

  useEffect(() => {
    const mine: Token = { gameId, seq: 0, applied: 0, inflight: 0 }
    token.current = mine
    setState(null); setBusy(false); setError('')
    if (!enabled) return () => { if (token.current === mine) token.current = { gameId: '', seq: 0, applied: 0, inflight: 0 } }
    const api = window.lobby.achievements
    const load = () => { void request(id => api.get(id, provider), false); void request(id => api.refresh(id, false, provider), true) }
    load()
    const follow = async (): Promise<void> => {
      const next = await request(id => api.get(id, provider), false)
      if (!next || mine !== token.current || !needsFirstLoad(next)) return
      if (mine.inflight > 0) window.setTimeout(() => { if (mine === token.current) void follow() }, 1000)
      else void request(id => api.refresh(id, false, provider), true)
    }
    const off = api.onChanged(event => { if (event.gameId === gameId) void follow() })
    let signature: string | undefined
    const offRetro = window.lobby.retro.onChanged(status => {
      const next = retroSignature(status)
      if (next === signature) return
      signature = next
      if (current.current?.provider === 'retroachievements') void follow()
    })
    const recheck = () => {
      if (document.visibilityState === 'hidden' || mine.inflight > 0) return
      const view = current.current
      if (view && mayHaveNewCredentials(view)) load()
    }
    window.addEventListener('focus', recheck)
    document.addEventListener('visibilitychange', recheck)
    return () => { off(); offRetro(); window.removeEventListener('focus', recheck); document.removeEventListener('visibilitychange', recheck); if (token.current === mine) token.current = { gameId: '', seq: 0, applied: 0, inflight: 0 } }
  }, [gameId, provider, enabled, request])

  // The open game gained or lost a Steam or GOG route (linked or unlinked): its source may differ.
  const seenIds = useRef({ gameId, storeIds })
  useEffect(() => {
    const before = seenIds.current
    seenIds.current = { gameId, storeIds }
    if (enabled && before.gameId === gameId && before.storeIds !== storeIds) void request(id => window.lobby.achievements.refresh(id, false, provider), true)
  }, [gameId, storeIds, provider, enabled, request])

  const refresh = useCallback((force: boolean) => request(id => window.lobby.achievements.refresh(id, force, provider), true).then(() => undefined), [request, provider])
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

/**
 * Every provider of the open game: the first one's view says which others it has (at most three:
 * Steam, GOG, RetroAchievements), and each of those loads in a slot of its own.
 */
export function useAchievements(gameId: string, storeIds = ''): AchievementsState {
  const first = useProviderView(gameId, undefined, storeIds, true)
  const providers = first.view ? (first.view.providers?.length ? first.view.providers : [first.view.provider]) : []
  const others = first.view ? providers.filter(item => item !== first.view?.provider) : []
  const secondId = others[0]
  const thirdId = others[1]
  const second = useProviderView(gameId, secondId, storeIds, !!secondId)
  const third = useProviderView(gameId, thirdId, storeIds, !!thirdId)
  const states: Partial<Record<AchievementProvider, ProviderState>> = {}
  if (first.view) states[first.view.provider] = first
  if (secondId) states[secondId] = second
  if (thirdId) states[thirdId] = third
  return { providers, states, primary: first }
}

export { Icon }

/** The achievements of every loaded provider, for the Memories timeline. */
export function timelineSets(state: AchievementsState): AchievementSet[] {
  const out: AchievementSet[] = []
  for (const provider of state.providers) {
    const view = state.states[provider]?.view
    if (view) out.push({ provider, achievements: view.achievements, otherAccount: view.progressOrigin === 'otherAccount' })
  }
  return out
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
      {row.unlocked && row.hardcore && <HardcoreMark />}
      {row.points !== null && <span className="ach-points">{pointsLabel(row.points)}</span>}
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

function Listing({ view, known, revealed, onToggle }: { view: AchievementsView; known: boolean; revealed: ReadonlySet<string>; onToggle(id: string): void }) {
  const [filter, setFilter] = useState<AchievementFilter>('all')
  const [expanded, setExpanded] = useState(false)
  const count = orderAchievements(view.achievements).length
  const many = count > COLLAPSED_COUNT
  const shown = useMemo(() => visibleAchievements(view.achievements, filter, expanded), [view.achievements, filter, expanded])
  return <>
    {many && known && <div className="segmented ach-filter" role="group" aria-label="Show achievements">
      {([['all', 'All'], ['unlocked', 'Unlocked'], ['locked', 'Locked']] as const).map(([id, label]) =>
        <button key={id} type="button" className={filter === id ? 'active' : ''} aria-pressed={filter === id} onClick={() => setFilter(id)}>{label}</button>)}
    </div>}

    {shown.matching === 0
      ? <div className="ach-quiet">No {filter} achievements.</div>
      : <ul className="ach-list">{shown.rows.map(item => {
        const row = toRow(item, revealed.has(item.id))
        return <Row key={item.id} row={row} known={known} revealed={revealed.has(item.id)} onToggle={() => onToggle(item.id)} />
      })}</ul>}

    {shown.matching > COLLAPSED_COUNT && <button type="button" className="secondary-button ach-more" aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>{expanded ? 'Show fewer' : 'Show all ' + shown.matching}</button>}
  </>
}

function useRevealed() {
  const [revealed, setRevealed] = useState<ReadonlySet<string>>(() => new Set())
  const toggle = (id: string) => setRevealed(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next })
  const clear = () => setRevealed(new Set())
  return { revealed, toggle, clear }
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
    void run(() => window.lobby.achievements.setSource(gameId, appId, 'steam'), 'Could not link this game')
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
          {manual && <button type="button" className="secondary-button" disabled={busy} onClick={() => void run(() => window.lobby.achievements.clearSource(gameId, 'steam'), 'Could not remove the link')}>Remove link</button>}
          <button type="button" className="secondary-button" onClick={onClose}>Cancel</button>
          <button type="submit" className="primary-button" disabled={busy}>Save</button>
        </div>
      </form>
    </div>
  </div>, document.body)
}

/** Steam or GOG: a store app's list and the account's progress. */
function StorePanel({ gameId, title, view, state }: { gameId: string; title: string; view: AchievementsView; state: ProviderState }) {
  const { busy, error, refresh, apply } = state
  const { revealed, toggle, clear } = useRevealed()
  const [linking, setLinking] = useState(false)
  const closeLink = useCallback(() => setLinking(false), [])

  const known = view.progress !== 'unknown'
  const name = view.source ? providerName(view.source.provider) : ''
  const hasData = view.checked
  const stale = hasData && known && !!view.problem
  const count = orderAchievements(view.achievements).length
  const pct = clampPercent(view.percent)

  return <>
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
      <Listing view={view} known={known} revealed={revealed} onToggle={toggle} />
    </>}

    {view.source && <div className="ach-foot">
      <span>{PROVIDERS[view.source.provider].idLabel} {view.source.externalId}{view.source.manual ? ' \u00b7 linked by you' : ''}</span>
      {/* GOG: "Show Steam achievements for this game" below the section links a Steam app. */}
      {view.source.provider === 'steam' && <button type="button" className="link-button" onClick={() => setLinking(true)}>Change {PROVIDERS.steam.idLabel}</button>}
    </div>}

    {linking && <LinkDialog gameId={gameId} title={title} view={view} onClose={closeLink}
      onSaved={next => { apply(next); setLinking(false); clear(); void refresh(true) }} />}
  </>
}

function CandidateRow({ game, busy, onPick }: { game: RetroGame; busy: boolean; onPick(): void }) {
  return <li className="ach-candidate">
    <GameThumb src={game.icon} />
    <div className="ach-candidate-main"><b>{game.title}</b><small>{game.consoleName} {'\u00b7'} {game.achievements} achievements {'\u00b7'} {game.points} points</small></div>
    <button type="button" className="secondary-button" disabled={busy} onClick={onPick} aria-label={'Use ' + game.title + ' on ' + game.consoleName}>Use this game</button>
  </li>
}

/** RetroAchievements: the match of the game's ROM (or the user's choice), then its list and progress. */
function RetroPanel({ gameId, title, view, state }: { gameId: string; title: string; view: AchievementsView; state: ProviderState }) {
  const { busy, error, refresh, apply } = state
  const { revealed, toggle } = useRevealed()
  const [matching, setMatching] = useState(false)
  const [working, setWorking] = useState(false)
  const [actionError, setActionError] = useState('')
  const closeMatch = useCallback(() => setMatching(false), [])
  const openKeys = () => void window.lobby.settings.open('api-keys')

  const stage = retroStage(view)
  const match = view.match
  const known = view.progress !== 'unknown'
  const count = orderAchievements(view.achievements).length
  const stale = view.checked && count > 0 && known && !!view.problem
  const pct = clampPercent(view.percent)
  const bars = barPercents(view)
  const showHard = !!view.hardcore && view.unlocked > 0 && known

  const run = async (job: () => Promise<AchievementsView>, fallback: string, after?: () => void) => {
    setWorking(true); setActionError('')
    try { apply(await job()); after?.() }
    catch (reason) { setActionError(errorText(reason, fallback)) }
    finally { setWorking(false) }
  }
  const choose = (game: RetroGame) => void run(() => window.lobby.achievements.setSource(gameId, String(game.id), 'retroachievements'), 'Could not use this game', () => void refresh(true))
  const identify = () => void run(() => window.lobby.retro.rematch(gameId), 'Could not check this ROM again')
  const matchedDialog = (next: AchievementsView) => { apply(next); setMatching(false); void refresh(true) }

  return <>
    {stage === 'credentials' && <div className="ach-link-block">
      <p>Connect your RetroAchievements account to see this game{'\u2019'}s official achievements and your progress.</p>
      <button type="button" className="secondary-button" onClick={openKeys}>Open API keys</button>
    </div>}

    {stage === 'disabled' && <div className="ach-link-block">
      <p>RetroAchievements is turned off. Turn it on under API keys to see achievements for this game.</p>
      <button type="button" className="secondary-button" onClick={openKeys}>Open API keys</button>
    </div>}

    {stage === 'pending' && <div className="ach-quiet" role="status">Checking this ROM for a RetroAchievements match. The file is only read on this PC and never uploaded.</div>}

    {stage === 'ambiguous' && match && <div className="ach-match-block">
      <p>{matchText(match)}</p>
      {match.candidates.length > 0 && <ul className="ach-candidates" aria-label="Possible games">{match.candidates.map(game => <CandidateRow key={game.id} game={game} busy={working} onPick={() => choose(game)} />)}</ul>}
      <div className="ach-actions">
        <button type="button" className="secondary-button" onClick={() => setMatching(true)}>Search by name</button>
        <button type="button" className="secondary-button" disabled={working} onClick={identify}>Identify again</button>
      </div>
    </div>}

    {(stage === 'unmatched' || stage === 'unsupported' || stage === 'removed') && <div className="ach-link-block">
      <p>{matchText(match)}</p>
      <div className="ach-actions">
        <button type="button" className="secondary-button" onClick={() => setMatching(true)}>Search RetroAchievements</button>
        <button type="button" className="secondary-button" disabled={working} onClick={identify}>Identify again</button>
      </div>
    </div>}

    {view.problem && stage !== 'matched' && stage !== 'disabled' && stage !== 'credentials' && <ProblemNote problem={view.problem} provider="retroachievements" stale={false} updatedAt={null} />}

    {stage === 'matched' && <>
      <div className="ach-game-line">
        <span className="ach-thumb fallback" aria-hidden="true"><ProviderIcon provider="retroachievements" size={16} /></span>
        <div className="ach-game-text" title={gameLine(view)}><b>{view.title ?? title}</b>{view.consoleName && <span>{view.consoleName}</span>}</div>
        {view.gameUrl && <a className="external-link ach-site" href={view.gameUrl}>View on RetroAchievements</a>}
      </div>

      {!view.checked && (view.problem
        ? <ProblemNote problem={view.problem} provider="retroachievements" stale={false} updatedAt={null} />
        : error
          ? <div className="ach-note" role="alert"><span>{error}</span></div>
          : <div className="ach-quiet" role="status">{busy ? 'Loading achievements\u2026' : 'Achievements have not been loaded yet. Choose Refresh to try again.'}</div>)}

      {view.checked && count === 0 && <>
        <div className="ach-quiet">{retroNoSetText}</div>
        {view.problem && <ProblemNote problem={view.problem} provider="retroachievements" stale={false} updatedAt={view.updatedAt} />}
      </>}

      {view.checked && count > 0 && <>
        <div className="ach-summary">
          <b>{viewSummary({ ...view, total: count })}</b>
          {known && <span className="ach-pct">{pct}%</span>}
          {view.points && <span className="ach-pct">{pointsSummary(view.points)}</span>}
        </div>
        {known && <div className={'ach-bar' + (showHard ? ' dual' : '')} role="progressbar" aria-label="Achievements unlocked" aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct} aria-valuetext={view.unlocked + ' of ' + count + ' unlocked' + (showHard && view.hardcore ? ', ' + view.hardcore.unlocked + ' hardcore' : '')}>
          <span className="ach-bar-soft" style={{ width: bars.all + '%' }} />
          {showHard && bars.hardcore !== null && <span className="ach-bar-hard" style={{ width: bars.hardcore + '%' }} />}
        </div>}
        {showHard && <div className="ach-legend" aria-hidden="true"><span><i className="ach-swatch soft" /> Unlocked</span><span><i className="ach-swatch hard" /> Hardcore</span></div>}
        {view.problem && <ProblemNote problem={view.problem} provider="retroachievements" stale={stale} updatedAt={view.updatedAt} />}
        {!known && <div className="ach-quiet" role="status">Your progress is not available right now. The list shows the achievements only.</div>}
        {view.progress === 'none' && <div className="ach-quiet" role="status">RetroAchievements has no recorded progress for your account in this game.</div>}
        {error && <div className="ach-note" role="alert"><span>{error}</span></div>}
        <Listing view={view} known={known} revealed={revealed} onToggle={toggle} />
      </>}

      <div className="ach-foot">
        <span>{PROVIDERS.retroachievements.idLabel} {view.source?.externalId ?? ''} {'\u00b7'} {matchText(match).toLowerCase()}</span>
        <button type="button" className="link-button" onClick={() => setMatching(true)}>Change match</button>
      </div>
    </>}

    {actionError && <div className="ach-note" role="alert"><span>{actionError}</span></div>}

    {matching && <RetroMatchDialog gameId={gameId} title={title} view={view} onClose={closeMatch} onSaved={matchedDialog} />}
  </>
}

/** The state comes from the game page (one set of requests, shared with the Memories timeline). */
export function AchievementsSection({ gameId, title, state }: { gameId: string; title: string; state: AchievementsState }) {
  const [wanted, setWanted] = useState<AchievementProvider | null>(null)
  const [linkingSteam, setLinkingSteam] = useState(false)
  const closeSteam = useCallback(() => setLinkingSteam(false), [])
  const provider = pickProvider(wanted, state.providers)
  const current = provider ? state.states[provider] : undefined
  const view = current?.view ?? null
  const switcher = showProviderSwitch(state.providers) && <div className="segmented ach-providers" role="group" aria-label="Achievements from">
    {state.providers.map(id => <button key={id} type="button" className={id === provider ? 'active' : ''} aria-pressed={id === provider} onClick={() => setWanted(id)}><ProviderIcon provider={id} size={14} /> {providerName(id)}</button>)}
  </div>

  if (!provider || !current || !view) return <section className="ach" aria-labelledby="ach-title">
    <div className="gp-activity-head"><h2 id="ach-title">Achievements</h2>{switcher}</div>
    <div className="ach-quiet" role="status">{(current ?? state.primary).error || 'Loading achievements\u2026'}</div>
  </section>

  const canRefresh = provider === 'retroachievements' ? retroStage(view) === 'matched' : !!view.source
  const name = providerName(provider)
  const refreshButton = canRefresh && <button type="button" className="secondary-button ach-refresh" disabled={current.busy} aria-label="Refresh achievements" title={'Ask ' + name + ' for the latest'} onClick={() => void current.refresh(true)}><RefreshCw size={16} className={current.busy ? 'ach-spin' : undefined} aria-hidden="true" /> Refresh</button>

  return <section className="ach" aria-labelledby="ach-title">
    <div className="gp-activity-head">
      <h2 id="ach-title">Achievements</h2>
      {switcher ? <div className="ach-head-tools">{switcher}{refreshButton}</div> : refreshButton}
    </div>
    {provider === 'retroachievements'
      ? <RetroPanel key="retroachievements" gameId={gameId} title={title} view={view} state={current} />
      : <StorePanel key={provider} gameId={gameId} title={title} view={view} state={current} />}
    {!state.providers.includes('steam') && <div className="ach-foot"><button type="button" className="link-button" onClick={() => setLinkingSteam(true)}>Show Steam achievements for this game</button></div>}
    {linkingSteam && <LinkDialog gameId={gameId} title={title} view={{ ...view, source: null }} onClose={closeSteam} onSaved={() => { setLinkingSteam(false); setWanted('steam'); void state.primary.refresh(false) }} />}
  </section>
}
