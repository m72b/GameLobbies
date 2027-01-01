// The Achievements overview (side menu): every game with achievements from Steam, GOG and
// RetroAchievements, with filters, totals and recent unlocks, from the backend's caches.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, RefreshCw } from 'lucide-react'
import type { AchievementsDashboard, DashboardGame, DashboardUnlock } from '../shared/types'
import { PROVIDERS, RECENT_PAGE, dashboardTotals, emptyText, filterGames, fixedInSettings, gameBarPercent, gameProgressText, openTarget, otherAccountText, pointsLabel, providerFilters, providerName, providerNote, recentUnlocks, retroSignature, settingsPage, stateFilters, unlockTarget, visibleProviders, type OpenTarget, type ProviderFilter, type StateFilter } from '../shared/achievements'
import { coverSrc, cssUrl } from './cover'
import { formatDate, formatTime } from './format'
import { Icon, HardcoreMark, errorText } from './achievement-parts'
import { ProviderIcon } from './store-icons'
import { formatNumber, t } from '../shared/i18n'
import './achievements.css'

const GAME_PAGE = 200

function Tile({ label, value, note }: { label: string; value: string; note?: string }) {
  return <div className="stat-tile"><div className="stat-label">{label}</div><div className="stat-value">{value}</div>{note && <div className="stat-note">{note}</div>}</div>
}

function Entry({ target, label, className, onOpen, children }: { target: OpenTarget | null; label: string; className: string; onOpen(gameId: string): void; children: React.ReactNode }) {
  if (target?.kind === 'library') return <button type="button" className={className} aria-label={label} onClick={() => onOpen(target.gameId)}>{children}</button>
  if (target?.kind === 'external') return <a className={className} href={target.url} aria-label={t('stats.onRetroSite', { label })}>{children}</a>
  return <div className={className + ' static'}>{children}</div>
}

function GameRow({ game, onOpen }: { game: DashboardGame; onOpen(gameId: string): void }) {
  const src = coverSrc(game.cover ?? undefined) ?? coverSrc(game.icon ?? undefined)
  const percent = gameBarPercent(game)
  return <li>
    <Entry target={openTarget(game)} label={t('stats.openTitle', { title: game.title })} className="ach-dash-open" onOpen={onOpen}>
      <span className={'ach-dash-cover' + (game.cover ? '' : ' square')} style={src ? { backgroundImage: cssUrl(src), backgroundSize: 'cover', backgroundPosition: 'center' } : undefined} aria-hidden="true">{!src && <ProviderIcon provider={game.provider} size={16} />}</span>
      <span className="ach-dash-main">
        <span className="ach-dash-title" title={game.title}>{game.title}</span>
        <span className="ach-dash-meta"><span><ProviderIcon provider={game.provider} size={12} /> {providerName(game.provider)}</span>{game.consoleName && <span>{game.consoleName}</span>}{game.otherAccount && <span>{otherAccountText()}</span>}</span>
        <span className="ach-dash-progress">
          {percent !== null && <span className="ach-bar" role="progressbar" aria-label={t('stats.progressIn', { title: game.title })} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={gameProgressText(game)}><span style={{ width: percent + '%' }} /></span>}
          <span>{gameProgressText(game)}</span>
        </span>
      </span>
      <span className="ach-dash-side">
        {game.points && game.state !== 'unknown' && <span className="ach-points">{t('stats.pointsOf', { earned: String(game.points.earned), total: String(game.points.total) })}</span>}
        {game.lastUnlockAt ? <span>{t('stats.lastUnlock', { date: formatDate(game.lastUnlockAt) })}</span> : game.state !== 'unknown' ? <span>{t('stats.noUnlocks')}</span> : null}
      </span>
    </Entry>
  </li>
}

function UnlockRow({ item, onOpen }: { item: DashboardUnlock; onOpen(gameId: string): void }) {
  return <li>
    <Entry target={unlockTarget(item)} label={t('stats.nameInGame', { name: item.name, game: item.gameTitle })} className="ach-dash-open" onOpen={onOpen}>
      <Icon src={item.icon} locked={false} masked={false} />
      <span className="ach-dash-main">
        <span className="ach-dash-title" title={item.name}>{item.name}</span>
        {item.description && <span className="ach-recent-detail" title={item.description}>{item.description}</span>}
        <span className="ach-dash-meta"><span>{item.gameTitle}</span><span><ProviderIcon provider={item.provider} size={12} /> {providerName(item.provider)}</span></span>
      </span>
      <span className="ach-dash-side">
        <span>{formatDate(item.unlockedAt)}, {formatTime(item.unlockedAt)}</span>
        {item.points !== null && item.points > 0 && <span className="ach-points">{pointsLabel(item.points)}</span>}
        {item.hardcore && <HardcoreMark />}
      </span>
    </Entry>
  </li>
}

export function AchievementsDashboardView({ onClose, onOpenGame }: { onClose(): void; onOpenGame(gameId: string): void }) {
  const [data, setData] = useState<AchievementsDashboard | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [provider, setProvider] = useState<ProviderFilter>('all')
  const [state, setState] = useState<StateFilter>('all')
  const [shown, setShown] = useState(GAME_PAGE)
  const [recentShown, setRecentShown] = useState(RECENT_PAGE)
  const live = useRef(true)
  const seq = useRef(0)

  const load = useCallback((refresh: boolean) => {
    const mine = ++seq.current
    if (refresh) setBusy(true)
    return window.lobby.achievements.dashboard(refresh)
      .then(next => { if (live.current && mine === seq.current) { setData(next); setError('') } })
      .catch(reason => { if (live.current && mine === seq.current) setError(errorText(reason, t('stats.loadFailed'))) })
      .finally(() => { if (live.current && mine === seq.current) setBusy(false) })
  }, [])

  useEffect(() => {
    live.current = true
    void load(false)
    let timer: number | undefined
    const later = () => { window.clearTimeout(timer); timer = window.setTimeout(() => void load(false), 600) }
    const offChanged = window.lobby.achievements.onChanged(later)
    let signature: string | undefined
    const offRetro = window.lobby.retro.onChanged(status => { const next = retroSignature(status); if (next !== signature) { signature = next; later() } })
    const offDone = window.lobby.achievements.onDashboard(() => void load(false))
    const offLibrary = window.lobby.library.onChanged(later)
    return () => { live.current = false; window.clearTimeout(timer); offChanged(); offRetro(); offDone(); offLibrary() }
  }, [load])

  useEffect(() => { setShown(GAME_PAGE); setRecentShown(RECENT_PAGE) }, [provider, state])

  const inProvider = useMemo(() => data ? filterGames(data.games, provider, 'all') : [], [data, provider])
  const totals = useMemo(() => dashboardTotals(inProvider), [inProvider])
  const games = useMemo(() => data ? filterGames(data.games, provider, state) : [], [data, provider, state])
  const unlocks = useMemo(() => data ? recentUnlocks(data.recent, provider) : [], [data, provider])
  const providers = useMemo(() => data ? visibleProviders(data, provider) : [], [data, provider])
  const notes = providers.map(item => ({ item, note: providerNote(item) })).filter(entry => entry.note)
  const recent = state === 'recent'
  const refreshing = busy || !!data?.refreshing
  const count = recent ? unlocks.length : games.length

  const body = () => {
    if (!data) return error
      ? <div className="ach-note" role="alert"><span>{error}</span></div>
      : <div className="stats-loading" role="status">{t('stats.loading')}</div>
    return <>
      <div className="stat-tiles">
        <Tile label={t('stats.gamesWithProgress')} value={totals.games ? formatNumber(totals.games) : t('stats.noData')} note={totals.unknown ? t('stats.notLoadedCount', { count: formatNumber(totals.unknown) }) : undefined} />
        <Tile label={t('stats.achievementsUnlocked')} value={totals.total ? formatNumber(totals.unlocked) : t('stats.noData')} note={totals.total ? t('stats.ofTotal', { total: formatNumber(totals.total) }) + (totals.percent !== null ? ' \u00b7 ' + totals.percent + '%' : '') : undefined} />
        <Tile label={t('stats.completedGames')} value={totals.games ? formatNumber(totals.completed) : t('stats.noData')} note={totals.inProgress ? t('stats.inProgressCount', { count: formatNumber(totals.inProgress) }) : undefined} />
        <Tile label={t('stats.pointsEarned')} value={totals.points !== null ? formatNumber(totals.points) : t('stats.noData')} note={t('stats.onlyProvider', { name: PROVIDERS.retroachievements.name })} />
      </div>
      <div className="ach-dash-filters">
        <div className="segmented" role="group" aria-label={t('stats.provider')}>
          {providerFilters().map(([id, label]) => <button key={id} type="button" className={provider === id ? 'active' : ''} aria-pressed={provider === id} onClick={() => setProvider(id)}>{id !== 'all' && <ProviderIcon provider={id} size={14} />}{label}</button>)}
        </div>
        <div className="segmented" role="group" aria-label={t('stats.show')}>
          {stateFilters().map(([id, label]) => <button key={id} type="button" className={state === id ? 'active' : ''} aria-pressed={state === id} onClick={() => setState(id)}>{label}</button>)}
        </div>
      </div>
      {error && <div className="ach-note" role="alert"><span>{error}</span><span className="ach-note-sub">{t('stats.lastLoaded')}</span></div>}
      {notes.length > 0 && <div className="ach-dash-notes">{notes.map(({ item, note }) => <div className="ach-note" key={item.provider} role={note?.problem?.kind === 'rejected' ? 'alert' : 'status'}>
        <span className="ach-note-title"><ProviderIcon provider={item.provider} size={14} /> {providerName(item.provider)}</span>
        <span>{note?.message}</span>
        {item.provider !== 'steam' && (note?.kind === 'notReady' || (note?.problem && fixedInSettings(note.problem.kind))) && <button type="button" className="secondary-button ach-note-button" onClick={() => void window.lobby.settings.open(settingsPage(item.provider).section)}>{settingsPage(item.provider).label}</button>}
      </div>)}</div>}
      {count === 0
        ? <div className="ach-quiet" role="status">{emptyText(provider, state, providers)}</div>
        : recent
          ? <>
            <ul className="ach-dash-list" aria-label={t('stats.recentlyUnlocked')}>{unlocks.slice(0, recentShown).map(item => <UnlockRow key={item.provider + '|' + item.externalId + '|' + item.id + '|' + item.hardcore} item={item} onOpen={onOpenGame} />)}</ul>
            {unlocks.length > recentShown && <button type="button" className="secondary-button ach-dash-more" onClick={() => setRecentShown(value => value + RECENT_PAGE)}>{t('stats.showMore', { count: String(Math.min(RECENT_PAGE, unlocks.length - recentShown)) })}</button>}
          </>
          : <>
            <ul className="ach-dash-list" aria-label={t('stats.gamesWithAchievements')}>{games.slice(0, shown).map(game => <GameRow key={game.provider + '|' + game.externalId} game={game} onOpen={onOpenGame} />)}</ul>
            {games.length > shown && <button type="button" className="secondary-button ach-dash-more" onClick={() => setShown(value => value + GAME_PAGE)}>{t('stats.showMoreOf', { count: String(Math.min(GAME_PAGE, games.length - shown)), rest: String(games.length - shown) })}</button>}
          </>}
    </>
  }

  return <div className="settings-view stats-view">
    <header className="settings-head" data-tauri-drag-region="deep">
      <button className="back-button" onClick={onClose} aria-label={t('stats.backToLibrary')} title={t('stats.backEsc')}><ArrowLeft size={16} /></button>
      <span className="meta-spacer" />
      <button type="button" className="secondary-button ach-refresh" disabled={refreshing} aria-label={t('stats.refreshAchievements')} title={t('stats.askProgress')} onClick={() => void load(true)}><RefreshCw size={16} className={refreshing ? 'ach-spin' : undefined} aria-hidden="true" /> {t('common.refresh')}</button>
    </header>
    <div className="stats-body">
      <h1>{t('stats.achievements')}</h1>
      <div aria-busy={refreshing}>{body()}</div>
    </div>
  </div>
}
