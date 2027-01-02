// The game page: routes, Play, launch options, stats and the sections below the hero.
// Steam's untracked hours are one read-only entry, never a session.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, ChevronDown, FolderOpen, Heart, MoreHorizontal, Pencil, Play, SlidersHorizontal, Unlink } from 'lucide-react'
import { LauncherIcon, RouteIcon } from './launcher-icon'
import { t } from '../shared/i18n'
import { T } from './language'
import { CustomizePanel, useLogoLayout } from './customize-page'
import { coverUrl } from './lobby-api'
import { defaultGamePageCustom } from '../shared/defaults'
import { coverLayerStyle, coverStyle } from './cover'
import { CoverLayer, useCover } from './poster'
import { FadeImg } from './loading-image'
import { zoomIn, type ZoomOrigin } from './zoom'
import { GenreBlock, IgdbAbout, IgdbLinks, IgdbPicker, IgdbRatings, useIgdb } from './igdb-details'
import { ImageCredit, WikiPicker, useWikimedia } from './wiki-details'
import { creditFor } from '../shared/about'
import { argsSupport, argsText, defaultRoute as defaultRouteOf, isEmulatorRoute, routeLabel, routeTitle, withRouteName } from '../shared/routes'
import { launcherOfRoute, playLauncher } from '../shared/launchers'
import { ShortcutControls } from './game-shortcuts'
import { LauncherBlock } from './launcher-assign'
import { ImageWall, useScreenshots } from './image-wall'
import { Fold, FoldHead, useFold } from './fold'
import { folderName } from '../shared/save-backups'
import { YourReview } from './your-review'
import { TimeToBeat } from './time-to-beat'
import { GameNotesSection, YourScore } from './game-notes'
import { ControllerBadge, ControllerBlock, useGameInput } from './controller-info'
import { AchievementsSection, timelineSets, useAchievements } from './achievements'
import { SessionHistory } from './session-history'
import { SaveBackupsSection } from './save-backups'
import { BackloggdGameRow, useBackloggdGame, type Backloggd } from './backloggd'
import { useStatusOffer } from './backloggd-fields'
import { GameCollections } from './collections'
import { CompletionHistory, StatusBlock, useGameBacklog } from './backlog'
import { formatRange } from '../shared/sessions'
import { addedTooltip, additionOf, mergeActivity } from '../shared/store-time'
import { SteamAddedText, SteamTag } from './steam-added'
import { elapsedSeconds, formatClock, formatDate, formatSession, formatTime, formatTotal, useNow } from './format'
import { LaunchOptionsDialog, RouteToolPanel, type RouteTool } from './route-tools'
import type { Completion } from '../shared/backlog'
import type { ArgsPreview, BackloggdStatus, Collection, CustomLauncher, EmulatorCatalog, EmulatorProfile, Game, GamePageArt, GameRoute, PlaySession, PlayStats, RunningGame, Settings, UnlinkPreview } from '../shared/types'

export interface GamePageActions {
  back(): void
  play(game: Game, route: number): void
  edit(game: Game): void
  setCover(game: Game): void
  findCover(game: Game): void
  link(game: Game): void
  toggleHidden(game: Game): void
  toggleFavorite(game: Game): void
  openFolder(game: Game): void
  remove(game: Game): void
  setEmulator(game: Game, routeIndex: number, emulatorId: string | null): Promise<void>
  linkLauncher(game: Game): void
  editCollections(game: Game): void
  unassignLauncher(game: Game, launcherId: string): Promise<void>
  renameRoute(game: Game, routeIndex: number, name: string): Promise<void>
  setRouteArgs(game: Game, routeIndex: number, args: string): Promise<void>
  routeArgsPending(game: Game, routeIndex: number): Promise<boolean>
  routeArgsCheck(game: Game, routeIndex: number, args: string): Promise<ArgsPreview>
  unlinkPreview(game: Game, routeIndex: number): Promise<UnlinkPreview>
  unlink(game: Game, routeIndex: number): Promise<void>
}

const noCompletions: Completion[] = []
const emptyArt: GamePageArt = { hero: [], logo: [], custom: defaultGamePageCustom }

export function GamePage({ backTo, collections, game, index, settings, launchers, running, libraryVersion, actions, origin, backloggd, backloggdConnected, onBackloggdAdded }: { backTo?: string; collections: Collection[]; origin?: ZoomOrigin | null;  onBackloggdAdded(status: BackloggdStatus, days: number): void;  backloggd: Backloggd; backloggdConnected: boolean; game: Game; index: number; settings: Settings; launchers: CustomLauncher[]; running?: RunningGame; libraryVersion: number; actions: GamePageActions }) {
  const pageRef = useRef<HTMLDivElement>(null)
  const openedFrom = useRef(origin ?? null)
  useLayoutEffect(() => (pageRef.current ? zoomIn(pageRef.current, openedFrom.current) : undefined), [])
  const [art, setArt] = useState<GamePageArt>(emptyArt)
  const [heroIdx, setHeroIdx] = useState(0)
  const [logoIdx, setLogoIdx] = useState(0)
  const [sessions, setSessions] = useState<PlaySession[]>([])
  const [stats, setStats] = useState<PlayStats | null>(null)
  const [routeIdx, setRouteIdx] = useState(0)
  const [menuOpen, setMenuOpen] = useState(false)
  const [emulators, setEmulators] = useState<EmulatorProfile[]>([])
  const [catalog, setCatalog] = useState<EmulatorCatalog | null>(null)
  const [emuError, setEmuError] = useState('')
  const [customizing, setCustomizing] = useState(false)
  const [igdbPicking, setIgdbPicking] = useState(false)
  const [wikiPicking, setWikiPicking] = useState(false)
  const [historyOpen, setHistoryOpen] = useState(false)
  const activityFold = useFold('activity')
  const [tool, setTool] = useState<{ index: number; tool: RouteTool } | null>(null)
  const [optionsOpen, setOptionsOpen] = useState(false)
  const [argsPending, setArgsPending] = useState(false)
  const [argsError, setArgsError] = useState('')
  const [argsBusy, setArgsBusy] = useState(false)
  const toggleTool = (index: number, next: RouteTool) => setTool(current => current && current.index === index && current.tool === next ? null : { index, tool: next })
  const { view: igdb, setView: setIgdb } = useIgdb(game.id)
  const { view: wiki, setView: setWiki } = useWikimedia(game.id)
  const { shots, setShots } = useScreenshots(game.id)
  const backlog = useGameBacklog(game.id, libraryVersion)
  const completions = backlog.data?.completions ?? noCompletions
  const tracked = !settings.trackingExcludedGameIds.includes(game.id)
  const onBackloggd = useBackloggdGame(game.id, backloggdConnected)
  const canAdd = backloggdConnected && !game.hidden && tracked && !onBackloggd.game?.excluded
  const sends = backloggd.status?.sends ?? []
  const statusOffer = useStatusOffer(game.id, backlog.data, sends)
  const inputState = useGameInput(game.id, libraryVersion)
  const achievementsState = useAchievements(game.id, game.routes.filter(item => ['steam', 'gog-galaxy', 'gog-account'].includes(item.sourceId)).map(item => item.sourceId + ':' + (item.appId ?? '')).join(','))
  const steamView = achievementsState.states.steam?.view
  const gogView = achievementsState.states.gog?.view
  const retroView = achievementsState.states.retroachievements?.view
  const achievementSets = useMemo(() => timelineSets(achievementsState), [steamView, gogView, retroView, achievementsState.providers.join(',')])
  const { layout, change: changeLayout, flush: flushLayout } = useLogoLayout(game.id, art.custom)
  const now = useNow(!!running || sessions.some(session => !session.endedAt))

  const routesKey = game.routes.map(route => route.sourceId + '|' + route.launchTarget).join('\n')
  const defaultRoute = useMemo(() => defaultRouteOf(game.routes), [game.id, routesKey]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { setMenuOpen(false); setCustomizing(false); setIgdbPicking(false); setWikiPicking(false) }, [game.id])
  useEffect(() => { setRouteIdx(defaultRoute); setTool(null) }, [game.id, routesKey, defaultRoute])
  const chosen = game.routes[routeIdx]
  useEffect(() => {
    setArgsError('')
    if (!chosen?.launchArgs) { setArgsPending(false); return }
    let live = true
    actions.routeArgsPending(game, routeIdx).then(next => { if (live) setArgsPending(next) }).catch(() => { if (live) setArgsPending(false) })
    return () => { live = false }
  }, [game.id, routeIdx, chosen?.sourceId, chosen?.launchTarget, chosen?.launchArgs, launchers, libraryVersion]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { setOptionsOpen(false) }, [game.id, routeIdx])
  const confirmArgs = async () => {
    if (!chosen) return
    setArgsBusy(true); setArgsError('')
    try { await actions.setRouteArgs(game, routeIdx, argsText(chosen.launchArgs)); setArgsPending(false) }
    catch (caught) { setArgsError(caught instanceof Error ? caught.message : t('game.launchOptionsFailed')) }
    finally { setArgsBusy(false) }
  }

  useEffect(() => {
    let live = true
    setArt(emptyArt); setHeroIdx(0); setLogoIdx(0)
    const load = () => window.lobby.art.get(game.id).then(next => { if (live) setArt(next) }).catch(() => {})
    load()
    const off = window.lobby.art.onChanged(event => { if (event.gameId === game.id) { setHeroIdx(0); setLogoIdx(0); void load() } })
    return () => { live = false; off() }
  }, [game.id])
  const hasEmulatorRoute = game.routes.some(isEmulatorRoute)
  useEffect(() => {
    if (!hasEmulatorRoute) return
    let live = true
    window.lobby.emulators.list().then(next => { if (live) setEmulators(next) }).catch(() => {})
    if (!catalog) window.lobby.emulators.catalog().then(next => { if (live) setCatalog(next) }).catch(() => {})
    return () => { live = false }
  }, [game.id, hasEmulatorRoute, libraryVersion]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => { setEmuError('') }, [game.id])
  const changeEmulator = (index: number, value: string) => {
    setEmuError('')
    actions.setEmulator(game, index, value === '' ? null : value).catch(error => setEmuError(error instanceof Error ? error.message : t('game.emulatorFailed')))
  }
  const closeCustomize = useCallback(() => { flushLayout(); setCustomizing(false) }, [flushLayout])
  const closeIgdb = useCallback(() => setIgdbPicking(false), [])
  const closeWiki = useCallback(() => setWikiPicking(false), [])

  const runKey = running ? running.state + ':' + running.startedAt : 'idle'
  useEffect(() => {
    let live = true
    Promise.all([window.lobby.tracking.sessions(game.id, 50), window.lobby.tracking.stats(game.id)])
      .then(([nextSessions, nextStats]) => { if (live) { setSessions(nextSessions); setStats(nextStats) } })
      .catch(() => {})
    return () => { live = false }
  }, [game.id, libraryVersion, runKey])

  const heroSrc = art.hero[heroIdx] ? coverUrl(art.hero[heroIdx]) : undefined
  const logoSrc = art.logo[logoIdx] ? coverUrl(art.logo[logoIdx]) : undefined
  const logoCredit = creditFor(art.credits, art.logo[logoIdx])
  const heroCredit = creditFor(art.credits, art.hero[heroIdx])
  const cover = useCover(game)
  const route = game.routes[routeIdx]
  const playVia = playLauncher(route, launchers)
  const label = (item: GameRoute) => {
    const launcher = launcherOfRoute(item, launchers)
    if (!launcher) return routeLabel(item, game.routes)
    if (item.name) return withRouteName(launcher.name, item)
    const several = game.routes.filter(other => launcherOfRoute(other, launchers)?.id === launcher.id).length > 1
    const file = item.launchTarget.split(/[\\/]/).filter(Boolean).pop()
    return several && file ? launcher.name + ' · ' + file : launcher.name
  }
  const labelTitle = (item: GameRoute) => { const launcher = launcherOfRoute(item, launchers); return launcher ? withRouteName(launcher.name, item) + ' · ' + item.launchTarget : routeTitle(item, game.routes, systemLabel(item)) }
  const systemLabel = (item: GameRoute) => item.system ? catalog?.systems.find(system => system.id === item.system)?.name ?? item.system : undefined
  const launching = running?.state === 'launching'
  const isRunning = running?.state === 'running'
  const totalSeconds = stats?.totalSeconds ?? game.playtimeSeconds ?? game.playtimeMinutes * 60
  const lastPlayed = stats?.lastPlayed ?? game.lastPlayed
  const installFolder = game.routes.find(item => item.installPath)?.installPath
  const sourceLabel = (source: string) => source === 'launch' ? t('game.launchedFrom') : t('game.detected')
  const hasLiveRow = sessions.some(item => !item.endedAt)
  const steamEntry = additionOf(game, stats?.store)
  const activityRows = mergeActivity(sessions, steamEntry ? [steamEntry] : [])
  const liveOnTop = !!running && isRunning && !hasLiveRow
  const hasActivity = activityRows.length > 0 || isRunning
  const shownRows = activityFold.open ? activityRows : activityRows.slice(0, liveOnTop ? 0 : 1)
  const menuItems: Array<[string, () => void]> = [
    [t('game.menuEdit'), () => actions.edit(game)],
    [t('game.menuCustomize'), () => setCustomizing(true)],
    [t('game.menuSetCover'), () => actions.setCover(game)],
    [t('game.menuFindCover'), () => actions.findCover(game)],
    [t('game.menuFindIgdb'), () => setIgdbPicking(true)],
    [t('game.menuFindWiki'), () => setWikiPicking(true)],
    [t('game.menuLink'), () => actions.link(game)],
    ...(launchers.length > 0 ? [[t('game.menuLinkLauncher'), () => actions.linkLauncher(game)] as [string, () => void]] : []),
    [t('game.menuCollection'), () => actions.editCollections(game)],
    [game.hidden ? t('game.menuUnhide') : t('game.menuHide'), () => actions.toggleHidden(game)],
    [t('game.menuOpenFolder'), () => actions.openFolder(game)],
    [t('game.menuRemove'), () => actions.remove(game)]
  ]

  return <div className="game-page" ref={pageRef}>
    <div className="gp-hero">
      {heroSrc
        ? <FadeImg key={heroSrc} className="gp-hero-img" src={heroSrc} alt="" onError={() => setHeroIdx(value => value + 1)} />
        : <div className="gp-hero-fallback" style={cover.src && cover.status === 'loaded' ? coverLayerStyle(cover.src) : coverStyle(game, index)} />}
      <div className="gp-hero-fade" />
      <div className="gp-drag" data-tauri-drag-region />
      <button className="gp-back" onClick={actions.back}><ArrowLeft size={16} /> {backTo ?? t('game.library')}</button>
      <button className="gp-customize" onClick={() => setCustomizing(true)} aria-haspopup="dialog" title={t('game.customizeTitle')}><Pencil size={16} /> {t('game.customize')}</button>
      <div className={'gp-logo-wrap pos-' + layout.position} style={{ '--logo-scale': layout.scale } as React.CSSProperties}>
        {logoSrc
          ? <FadeImg key={logoSrc} className="gp-logo" src={logoSrc} alt={game.title} onError={() => setLogoIdx(value => value + 1)} />
          : <h1 className="gp-title">{game.title}</h1>}
      </div>
      {(heroSrc && heroCredit || logoSrc && logoCredit) && <div className="gp-art-credits">
        {heroSrc && heroCredit && <ImageCredit image={heroCredit} />}
        {logoSrc && logoCredit && <ImageCredit image={logoCredit} />}
      </div>}
    </div>

    {wikiPicking && <WikiPicker game={game} view={wiki} onClose={closeWiki} onChosen={next => { setWiki(next); setWikiPicking(false) }} />}
    {igdbPicking && <IgdbPicker game={game} view={igdb} onClose={closeIgdb} onChosen={next => { setIgdb(next); setIgdbPicking(false) }} />}
    {customizing && <CustomizePanel game={game} custom={art.custom} heroSrc={heroSrc} logoSrc={logoSrc} layout={layout} onLayout={changeLayout} onClose={closeCustomize} wiki={wiki} sgdbSettingsKey={JSON.stringify([settings.steamGridDbAnimated, settings.steamGridDbNsfw, settings.steamGridDbHumor])} animated={settings.steamGridDbAnimated} />}

    <div className="gp-bar">
      {launching
        ? <button className="gp-play" disabled><Play size={16} fill="currentColor" /> {t('game.launching')}</button>
        : isRunning
          ? <button className="gp-play running" disabled><span className="gp-live-dot" /> {t('game.running')} <span className="gp-clock">{formatClock(elapsedSeconds(running.startedAt, now))}</span></button>
          : <button className="gp-play" onClick={() => actions.play(game, routeIdx)} title={route ? t('game.playFrom', { route: labelTitle(route) }) : undefined}><Play size={16} fill="currentColor" /> {t('game.play')}{playVia
            ? <span className="gp-play-via"><LauncherIcon launcher={playVia} size={12} /> {route ? label(route) : playVia.name}</span>
            : route && (game.routes.length > 1 || route.name) && <span className="gp-play-via">{label(route)}</span>}</button>}
      {game.routes.length > 0 && <div className="gp-route">
        <label className="gp-route-pick">
          <span className="gp-route-label">{t('game.playFromLabel')}</span>
          <span className="gp-route-select">
            {route && <RouteIcon route={route} launchers={launchers} size={14} />}
            <select value={routeIdx} onChange={event => setRouteIdx(Number(event.target.value))} aria-label={t('game.playFromLabel')}>
              {game.routes.map((item, i) => <option key={item.sourceId + '-' + i} value={i} title={labelTitle(item)}>{item.installed ? label(item) : t('game.routeNotInstalled', { label: label(item) })}</option>)}
            </select>
            <ChevronDown size={16} />
          </span>
        </label>
        {route && argsSupport(route, launchers).ok && <div className="gp-route-options">
          {route.launchArgs
            ? <span className="gp-options-text" title={argsText(route.launchArgs)}><T id="game.options" values={{ args: argsText(route.launchArgs) }} tags={{ code: text => <code>{text}</code> }} /></span>
            : null}
          {route.launchArgs && argsPending && <><span className="gp-options-pending">{t('game.needsConfirmation')}</span><button type="button" className="gp-options-button strong" disabled={argsBusy} onClick={() => void confirmArgs()}>{t('game.confirm')}</button></>}
          <button type="button" className="gp-options-button" onClick={() => setOptionsOpen(true)}>{route.launchArgs ? t('common.edit') : <><SlidersHorizontal size={16} /> {t('game.launchOptions')}</>}</button>
        </div>}
        {argsError && <div className="gp-options-error" role="alert">{argsError}</div>}
      </div>}
      {route && (route.sourceId === 'local' || route.sourceId.startsWith('launcher:')) &&
        <ShortcutControls key={JSON.stringify([game.id, routeIdx, route.sourceId, route.launchTarget])}
          gameId={game.id} route={route} index={routeIdx} running={!!running} libraryVersion={libraryVersion} />}
      {optionsOpen && route && (() => {
        const support = argsSupport(route, launchers)
        return support.ok && <LaunchOptionsDialog key={routeIdx + '|' + route.launchTarget} title={game.title} routeLabel={label(route)} route={route} support={support} pending={argsPending}
          onSave={args => actions.setRouteArgs(game, routeIdx, args)} onCheck={args => actions.routeArgsCheck(game, routeIdx, args)} onClose={() => setOptionsOpen(false)} />
      })()}
      <div className="gp-stats">
        <div className="gp-stat"><span>{t('game.lastPlayed')}</span><b>{formatDate(lastPlayed)}</b></div>
        <div className="gp-stat"><span>{t('game.playTime')}</span><b>{formatTotal(totalSeconds)}</b></div>
        <div className="gp-stat"><span>{t('game.lastTwoWeeks')}</span><b>{formatTotal(stats?.lastTwoWeeksSeconds ?? 0)}</b></div>
      </div>
      <div className="gp-tail">
      <div className={'gp-track' + (!settings.tracking ? ' off' : running ? ' on' : '')}
        title={running ? (running.exe ? t('game.trackingExe', { exe: running.exe }) + ' · ' : '') + (running.source === 'detected' ? t('game.detectedRunning') : t('game.launchedFromLower')) : undefined}>
        {settings.tracking && running ? <span className="gp-live-dot" /> : <span className="gp-dot-off" />}
        {!settings.tracking ? t('game.trackingOff') : running ? t('game.tracking') : t('game.notRunning')}
      </div>
      <ControllerBadge input={inputState.input} />
      <button className={'gp-icon' + (game.favorite ? ' active' : '')} aria-pressed={game.favorite} title={game.favorite ? t('game.removeFavorite') : t('game.addFavorite')} onClick={() => actions.toggleFavorite(game)}><Heart size={16} fill={game.favorite ? 'currentColor' : 'none'} /></button>
      <div className="gp-more">
        <button className="gp-icon" title={t('game.moreActions')} aria-haspopup="menu" aria-expanded={menuOpen} onClick={() => setMenuOpen(value => !value)}><MoreHorizontal size={16} /></button>
        {menuOpen && <>
          <div className="menu-dismiss gp-dismiss" onMouseDown={() => setMenuOpen(false)} />
          <div className="context-menu gp-menu" role="menu">
            {menuItems.map(([label, run]) => <button key={label} role="menuitem" className={label === t('game.menuRemove') ? 'danger' : ''} onClick={() => { setMenuOpen(false); run() }}>{label}</button>)}
          </div>
        </>}
      </div>
      </div>
    </div>

    <div className="gp-body">
      <section className="gp-activity">
        {hasActivity
          ? <FoldHead title={t('game.activity')} summary={activityFold.open ? '' : t('game.latest')} open={activityFold.open} onToggle={activityFold.toggle} controls="gp-activity-list">{activityFold.open && <button type="button" className="secondary-button" onClick={() => setHistoryOpen(true)}>{t('game.allSessions')}</button>}</FoldHead>
          : <div className="gp-activity-head"><h2>{t('game.activity')}</h2></div>}
        {historyOpen && <SessionHistory gameId={game.id} title={game.title} running={running ? [running] : []} onClose={() => setHistoryOpen(false)} />}
        {!hasActivity
          ? <div className="gp-empty">{settings.tracking ? t('game.noSessions') : t('game.noSessionsTrackingOff')}</div>
          : <ul className="gp-sessions" id="gp-activity-list">
            {running && liveOnTop && <li className="live">
              <div><b>{formatDate(running.startedAt)}</b><small>{formatTime(running.startedAt)}</small></div>
              <span className="gp-tag">{sourceLabel(running.source)}</span>
              <span className="gp-dur"><span className="gp-live-dot" /> {formatClock(elapsedSeconds(running.startedAt, now))}</span>
            </li>}
            {shownRows.map(row => {
              if (row.kind === 'steam') return <li key="steam-added" className="gp-steam-row" title={addedTooltip(row.entry)}>
                <SteamAddedText entry={row.entry} />
                <SteamTag source={row.entry.source} />
                <span className="gp-dur" />
              </li>
              const session = row.session
              const inProgress = !session.endedAt
              const live = inProgress && isRunning
              return <li key={session.id} className={inProgress ? 'live' : ''}>
                <div><b>{formatDate(session.startedAt)}</b><small>{formatRange(session.startedAt, session.endedAt, formatTime)}{session.interrupted ? ' · ' + t('game.interrupted') : ''}{session.edited ? ' · ' + t('game.edited') : ''}</small></div>
                <span className="gp-tag">{sourceLabel(session.source)}</span>
                <span className="gp-dur">{live ? <><span className="gp-live-dot" /> {formatClock(elapsedSeconds(session.startedAt, now))}</> : formatSession(session.seconds)}</span>
              </li>
            })}
          </ul>}
        {hasActivity && activityFold.open && <div className="gp-summary">
          <div><span>{t('game.sessions')}</span><b>{stats?.sessionCount ?? 0}</b></div>
          <div><span>{t('game.firstPlayed')}</span><b>{formatDate(stats?.firstPlayed)}</b></div>
        </div>}
        <IgdbAbout view={igdb} wiki={wiki} onSearch={() => setIgdbPicking(true)} onWikiSearch={() => setWikiPicking(true)} />
        <TimeToBeat key={game.id} gameId={game.id} libraryVersion={libraryVersion} title={igdb.metadata?.name || game.title} igdb={igdb.timeToBeat} />
        <div className="gp-folds">
          <GameNotesSection gameId={game.id} libraryVersion={libraryVersion} shots={shots} sets={achievementSets} completions={completions} />
          <SaveBackupsSection key={game.id} gameId={game.id} title={game.title} />
        </div>
      </section>

      <div className="gp-wall-col">
        <ImageWall game={game} igdb={igdb} shots={shots} onShots={setShots} />
        <AchievementsSection key={game.id} gameId={game.id} title={game.title} state={achievementsState} />
        <div className="gp-folds"><YourReview gameId={game.id} libraryVersion={libraryVersion} backloggd={canAdd && onBackloggd.game?.page ? { page: onBackloggd.game.page, status: backloggd.status } : null} /></div>
      </div>

      <aside className="gp-side">
        <div className={'gp-poster cover-' + cover.status} style={coverStyle(game, index)}><CoverLayer src={cover.src} status={cover.status} />{cover.status !== 'loaded' && <span>{game.title}</span>}</div>
        {wiki.coverCredit && <ImageCredit image={wiki.coverCredit} className="gp-cover-credit" />}
        <div className="gp-side-block"><div className="detail-label">{t('game.status')}</div><StatusBlock gameId={game.id} title={game.title} backlog={backlog} canAdd={canAdd} offer={canAdd ? statusOffer : null} /></div>
        <CompletionHistory gameId={game.id} backlog={backlog} />
        <div className="gp-side-block"><div className="detail-label">{t('game.stores')}</div>
          {game.routes.length === 0 && <div className="muted-text">{t('game.noRoutes')}</div>}
          {game.routes.map((item, i) => <div key={item.sourceId + '-' + i}>
            <div className="gp-route-row">
              <span className="store-badge small"><RouteIcon route={item} launchers={launchers} /></span>
              <span className="route-name"><span className="route-label" title={labelTitle(item)}>{label(item)}</span><small>{item.installed ? t('game.installed') : item.owned ? t('game.ownedNotInstalled') : t('game.launchRoute')}{item.launchArgs ? ' · ' + t('game.launchOptionsNote') : ''}</small></span>
              <span className="gp-route-actions">
                <button type="button" title={t('game.nameRoute')} aria-label={t('game.renameRoute', { name: label(item) })} onClick={() => toggleTool(i, 'name')}><Pencil size={16} /></button>
                <button type="button" title={t('game.launchOptions')} aria-label={t('game.launchOptionsFor', { name: label(item) })} onClick={() => toggleTool(i, 'args')}><SlidersHorizontal size={16} /></button>
                {game.routes.length > 1 && <button type="button" title={t('game.unlinkTitle')} aria-label={t('game.unlinkRoute', { name: label(item) })} onClick={() => toggleTool(i, 'unlink')}><Unlink size={16} /></button>}
              </span>
            </div>
            {tool && tool.index === i && <RouteToolPanel key={tool.tool + i} tool={tool.tool} route={item} launchers={launchers} canUnlink={game.routes.length > 1}
              onRename={name => actions.renameRoute(game, i, name)} onArgs={args => actions.setRouteArgs(game, i, args)} onArgsPending={() => actions.routeArgsPending(game, i)} onArgsCheck={args => actions.routeArgsCheck(game, i, args)}
              onUnlinkPreview={() => actions.unlinkPreview(game, i)} onUnlink={() => actions.unlink(game, i)} onClose={() => setTool(null)} />}
          </div>)}
          {game.routes.map((item, i) => {
            if (!isEmulatorRoute(item)) return null
            const systemName = item.system ? catalog?.systems.find(system => system.id === item.system)?.name ?? item.system : t('game.unknownSystem')
            const candidates = emulators.filter(profile => profile.enabled !== false && !!item.system && (profile.systems ?? []).includes(item.system))
            const assigned = item.emulatorId ? emulators.find(profile => profile.id === item.emulatorId) : undefined
            const options = assigned && !candidates.some(profile => profile.id === assigned.id) ? [...candidates, assigned] : candidates
            return <div className="gp-emulator" key={'emu-' + item.sourceId + '-' + i}>
              <label>
                <span className="detail-label">{t('game.emulatorSystem', { system: systemName })}</span>
                <select aria-label={t('game.emulatorFor', { system: systemName })} value={assigned ? assigned.id : ''} onChange={event => changeEmulator(i, event.target.value)}>
                  <option value="">{t('game.emulatorDefault')}</option>
                  {options.map(profile => <option key={profile.id} value={profile.id}>{profile.enabled === false ? t('game.emulatorDisabled', { name: profile.name }) : profile.available === false ? t('game.emulatorNotFound', { name: profile.name }) : profile.needsConfiguration ? t('game.emulatorNeedsSetup', { name: profile.name }) : profile.name}</option>)}
                </select>
              </label>
              {!item.system && <div className="inline-warning">{t('game.systemUnknown')}</div>}
              {item.system && candidates.length === 0 && <div className="inline-warning">{t('game.noEmulator', { system: systemName })}</div>}
            </div>
          })}
          {emuError && <div className="form-error" role="alert">{emuError}</div>}
        </div>
        <LauncherBlock game={game} launchers={launchers} libraryVersion={libraryVersion} onOpenLink={() => actions.linkLauncher(game)} onUnassign={launcherId => actions.unassignLauncher(game, launcherId)} />
        <GenreBlock game={game} view={igdb} wiki={wiki} />
        <GameCollections game={game} collections={collections} onEdit={() => actions.editCollections(game)} />
        <YourScore gameId={game.id} libraryVersion={libraryVersion} />
        <IgdbRatings view={igdb} />
        <ControllerBlock gameId={game.id} state={inputState} />
        <BackloggdGameRow gameId={game.id} title={game.title} onAdded={onBackloggdAdded} hidden={game.hidden} tracked={tracked} connected={backloggdConnected} page={onBackloggd} backloggd={backloggd} />
        <Fold side name="folder" title={t('game.installFolder')} summary={installFolder ? folderName(installFolder) : t('common.unknown')}>
          <div className="muted-text gp-path">{installFolder || t('common.unknown')}</div>
          <button className="secondary-button gp-folder" onClick={() => actions.openFolder(game)}><FolderOpen size={16} /> {t('game.openFolder')}</button>
        </Fold>
      </aside>
    </div>
    <IgdbLinks view={igdb} wiki={wiki} onSearch={() => setIgdbPicking(true)} onWikiSearch={() => setWikiPicking(true)} />
  </div>
}
