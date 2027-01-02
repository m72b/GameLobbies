// Root component: library, game page and the other views, with the app-wide state.
// Saves from the UI leave launch routes alone: scans and the native pickers own them.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent, type ReactNode } from 'react'
import Fuse from 'fuse.js'
import { useVirtualizer } from '@tanstack/react-virtual'
import { Archive, Ban, BarChart3, ChevronDown, CircleUserRound, CloudDownload, EyeOff, Flag, Gamepad2, HardDrive, Heart, History, Inbox, Library, Minus, MoreHorizontal, PanelLeftClose, Play, Plus, Search, Settings as SettingsGear, Square, Trophy, X, type LucideIcon } from 'lucide-react'
import { StoreIcon } from './store-icons'
import { GlMark } from './gl-mark'
import type { CustomLauncher, Game, LauncherTargetKind, RunningGame, Settings, SetupInfo, Store as StoreName, SteamGridDbCover, StoreTime, UpdateInfo } from '../shared/types'
import { effectiveLastPlayed, effectiveSeconds } from '../shared/store-time'
import { defaultSettings } from '../shared/defaults'
import { applyTheme, effectiveTheme } from './theme'
import { applyLanguage, T, useLanguage } from './language'
import { isRtl, t } from '../shared/i18n'
import { coverSrc, coverStyle } from './cover'
import { CoverLayer, useCover } from './poster'
import { CoverTiles, LoadMore, pickerCovers, useSgdbPages } from './cover-picker'
import { StorageView } from './storage-view'
import { StatsView } from './stats-view'
import { AchievementsDashboardView } from './achievements-dashboard'
import { UnlockNotices } from './unlock-notices'
import { SaveBackupNotices } from './save-backup-notices'
import { formatBytes } from '../shared/storage'
import { removeBackupsPrompt } from '../shared/save-backups'
import { RecentShelf } from './recent-shelf'
import { GamePage, type GamePageActions } from './game-page'
import { SettingsView, anchorFor, defaultPage, sectionFor, type SettingsPage } from './settings-view'
import { ApiKeysSheet, KeysUiContext, useApiKeys } from './api-keys'
import { useAccounts } from './accounts'
import { BackloggdNotice, useBackloggd } from './backloggd'
import { pastAddedText } from '../shared/backloggd'
import { SetupView } from './setup-view'
import type { KeyId } from '../shared/api-keys'
import { applyMotion, currentMotion, durationFor, play } from './motion'
import { beginClose, captureLibrary, fadeIn, originOf, zoomOut, type ZoomOrigin } from './zoom'
import { estimateRowHeight, gridColumns, gridMetrics } from '../shared/density'
import { gridKey, isRectVisible, rectOf, type Rect } from '../shared/motion'
import { LinkReview } from './link-review'
import { UnknownGameNotice } from './unknown-game-notice'
import { defaultRoute, routeRef } from '../shared/routes'
import { DuplicatesBanner, DuplicatesDialog, useDuplicates } from './duplicates'
import { parseOrder, placeInOrder, sortByOrder } from '../shared/custom-order'
import { useCardDrag } from './use-card-drag'
import { SessionHistory } from './session-history'
import { elapsedSeconds, formatClock, useNow } from './format'
import { LauncherIcon, useLaunchers } from './launcher-icon'
import { CollectionsDialog, useCollections } from './collections'
import { RemoveDialog, type RemoveChoice } from './remove-dialog'
import { StatusDialog, useStatuses } from './backlog'
import { STATUS_NAMES, filterStatus, statusCounts, statusFilter, type GameStatus } from '../shared/backlog'
import { collectionFilter, collectionInitial, countShown, filterCollectionId } from '../shared/collections'
import { LauncherWaitDialog, LinkLauncherDialog, type WaitingLaunch } from './launcher-assign'
import { displayStore, filterLauncherId, gameLauncher, gameMatchesFilter, identifierProblem, isLabelOnly, kindLabel, launcherFilter, launcherKinds } from '../shared/launchers'

type View = 'All Games' | 'Favorites' | 'Hidden'
type SortBy = 'title' | 'lastPlayed' | 'playtime' | 'library' | 'custom'
const sortOptions: SortBy[] = ['title', 'lastPlayed', 'playtime', 'library', 'custom']
const SORT_KEY = 'gameLobby.sortBy'
const ORDER_KEY = 'gameLobby.customOrder'
function storedOrder(): string[] {
  try { return parseOrder(window.localStorage.getItem(ORDER_KEY)) } catch { return [] }
}
function storedSort(): SortBy {
  try {
    const value = window.localStorage.getItem(SORT_KEY)
    return sortOptions.includes(value as SortBy) ? value as SortBy : 'title'
  } catch { return 'title' }
}
function rememberSort(value: SortBy) {
  try { window.localStorage.setItem(SORT_KEY, value) } catch {  }
}
const STATUS_ICONS: Record<GameStatus, LucideIcon> = { playing: Gamepad2, backlog: Inbox, completed: Flag, shelved: Archive, abandoned: Ban }
type MenuAction = 'Play' | 'Edit metadata' | 'Set custom cover' | 'Find cover on SteamGridDB' | 'Hide' | 'Unhide' | 'Add to collection' | 'Status' | 'Link another game' | 'Link to launcher' | 'Open install folder' | 'Remove'

const withoutRoutes = ({ routes: _routes, ...game }: Game): Omit<Game, 'routes'> => game
const isInstalled = (game: Game) => game.routes.some(route => route.installed === true)
const stores: StoreName[] = ['Steam', 'Epic Games', 'GOG', 'EA app', 'Battle.net', 'Xbox', 'PlayStation', 'Ubisoft', 'Emulator', 'itch.io', 'Amazon Games', 'Humble', 'Rockstar Games', 'Riot Games', 'HoYoPlay', 'Wargaming', 'IndieGala', 'Legacy Games', 'Big Fish Games', 'Game Jolt', 'Meta Quest', 'Google Play Games', 'Custom'] // i18n-same

export default function App() {
  const [games, setGames] = useState<Game[]>([])
  const [storeTimes, setStoreTimes] = useState<Record<string, StoreTime>>({})
  const [settings, setSettings] = useState<Settings>(defaultSettings)
  useLanguage()
  useEffect(() => { if (settings !== defaultSettings) void applyLanguage(settings.language).catch(() => undefined) }, [settings])
  const [query, setQuery] = useState('')
  const [store, setStore] = useState('All Games') // i18n-same
  const [view, setView] = useState<View>('All Games') // i18n-same
  const [sortBy, setSortByState] = useState<SortBy>(storedSort)
  const setSortBy = (value: SortBy) => { setSortByState(value); rememberSort(value) }
  const [customOrder, setCustomOrder] = useState<string[]>(storedOrder)
  const [openId, setOpenId] = useState<string | null>(null)
  const [storageOpen, setStorageOpen] = useState(false)
  const [statsOpen, setStatsOpen] = useState(false)
  const backToStats = useRef(false)
  const [achOpen, setAchOpen] = useState(false)
  const [running, setRunning] = useState<RunningGame[]>([])
  const [libraryVersion, setLibraryVersion] = useState(0)
  const savedScroll = useRef(0)
  const [linkingGame, setLinkingGame] = useState<Game | null>(null)
  const [linkQuery, setLinkQuery] = useState('')
  const [linkPicked, setLinkPicked] = useState<string[]>([])
  const [linkReview, setLinkReview] = useState<string[] | null>(null)
  const [menu, setMenu] = useState<{ x: number; y: number; game: Game } | null>(null)
  const [launcherLinkId, setLauncherLinkId] = useState<string | null>(null)
  const [scanBusy, setScanBusy] = useState(false)
  const [localBusy, setLocalBusy] = useState(false)
  const [toast, setToast] = useState('')
  const [updateNotice, setUpdateNotice] = useState<UpdateInfo | null>(null)
  const [adding, setAdding] = useState(false)
  const [addSource, setAddSource] = useState('')
  const [addIdentifier, setAddIdentifier] = useState('')
  const [addKind, setAddKind] = useState<LauncherTargetKind | ''>('')
  const [addBusy, setAddBusy] = useState(false)
  const launchers = useLaunchers()
  const collections = useCollections()
  const reloadCollections = collections.reload
  const statuses = useStatuses()
  const reloadStatuses = statuses.reload
  const [statusGameId, setStatusGameId] = useState<string | null>(null)
  const [removing, setRemoving] = useState<Game | null>(null)
  const [collectionDialog, setCollectionDialog] = useState<{ game: Game | null } | null>(null)
  const playedSeconds = useCallback((game: Game) => effectiveSeconds(game, storeTimes), [storeTimes])
  const duplicates = useDuplicates(games, playedSeconds)
  const [duplicatesOpen, setDuplicatesOpen] = useState(false)
  const [waiting, setWaiting] = useState<WaitingLaunch | null>(null)
  const [editingGame, setEditingGame] = useState<Game | null>(null)
  const [editTitle, setEditTitle] = useState('')
  const [editGenre, setEditGenre] = useState('')
  const [editFavorite, setEditFavorite] = useState(false)
  const [sgdbGame, setSgdbGame] = useState<Game | null>(null)
  const [sgdbApplying, setSgdbApplying] = useState(false)
  const [manualCollapsed, setManualCollapsed] = useState(false)
  const [narrow, setNarrow] = useState(() => window.matchMedia('(max-width: 1099px)').matches)
  const collapsed = manualCollapsed || narrow
  useEffect(() => {
    const query = window.matchMedia('(max-width: 1099px)')
    const change = () => setNarrow(query.matches)
    change()
    query.addEventListener('change', change)
    return () => query.removeEventListener('change', change)
  }, [])
  const [addMenu, setAddMenu] = useState(false)
  const [gridWidth, setGridWidth] = useState(1200)
  const [focusedId, setFocusedId] = useState<string | null>(null)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [settingsPage, setSettingsPage] = useState<SettingsPage>(defaultPage)
  const [settingsAnchor, setSettingsAnchor] = useState<string | undefined>()
  const [sheet, setSheet] = useState<{ open: boolean; focus?: KeyId }>({ open: false })
  const [setupInfo, setSetupInfo] = useState<SetupInfo | null>(null)
  const [setupOpen, setSetupOpen] = useState(false)
  const zoomRef = useRef<ZoomOrigin | null>(null)
  const closingRef = useRef<{ id: string; rect: Rect; src?: string } | null>(null)
  const mainRef = useRef<HTMLElement>(null)
  const virtualRef = useRef<HTMLDivElement>(null)
  const openSettingsRef = useRef<(id?: string | null) => void>(() => {})
  const scrollRef = useRef<HTMLDivElement>(null)
  const searchRef = useRef<HTMLInputElement>(null)
  const filteredRef = useRef<Game[]>([])
  const focusedIdRef = useRef<string | null>(null)
  const colsRef = useRef(6)
  const scrollToRowRef = useRef<(row: number) => void>(() => {})
  const moveGameRef = useRef<(from: number, to: number) => void>(() => {})

  const refresh = async () => {
    const [nextGames, nextSettings, nextTimes] = await Promise.all([window.lobby.library.list(), window.lobby.settings.get(), window.lobby.stats.storeTimes().catch(() => ({}) as Record<string, StoreTime>)])
    setGames(nextGames)
    setStoreTimes(nextTimes)
    setSettings(nextSettings)
    void reloadCollections()
    void reloadStatuses()
  }
  const notice = (message: string) => {
    setToast(message)
    window.setTimeout(() => setToast(''), message.length > 60 ? 6000 : 2500)
  }
  const launch = async (game: Game, route = defaultRoute(game.routes)) => {
    try {
      const outcome = await window.lobby.library.launch(game.id, route)
      if (outcome?.status === 'waiting') {
        setWaiting({ game, pendingId: outcome.pendingId, launcherName: outcome.launcherName })
        return
      }
      await refresh()
      notice(t('app.launching', { title: game.title }))
    } catch (error) {
      notice(error instanceof Error ? error.message : t('app.couldNotLaunch'))
    }
  }
  const keys = useApiKeys(notice)
  const accounts = useAccounts(notice, () => void keys.reload())
  const backloggd = useBackloggd(notice)
  const backloggdConnected = backloggd.status?.state === 'connected' || backloggd.status?.state === 'needsYou'
  useEffect(() => {
    void window.lobby.setup.get().then(info => { setSetupInfo(info); if (info.show) setSetupOpen(true) }).catch(() => undefined)
  }, [])
  const openSetup = async () => {
    try { setSetupInfo(await window.lobby.setup.get()) } catch {  }
    setOpenId(null); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false)
    setSetupOpen(true)
  }
  const closeSetup = (scanNow: boolean) => {
    setSetupOpen(false)
    setSetupInfo(current => current ? { ...current, show: false, banner: false } : current)
    if (scanNow) void scan()
  }
  const dismissSetupBanner = async () => {
    setSetupInfo(current => current ? { ...current, banner: false } : current)
    try { await window.lobby.setup.save({ skipped: true }) } catch (error) { notice(error instanceof Error ? error.message : t('app.couldNotSave')) }
  }
  const openGame = (game: Game, from?: Element | null) => {
    backToStats.current = false
    if (!settingsOpen && !openId) savedScroll.current = scrollRef.current?.scrollTop ?? savedScroll.current
    zoomRef.current = originOf(from, coverSrc(game.cover))
    if (zoomRef.current && !openId && !settingsOpen && !storageOpen && !statsOpen && !achOpen) captureLibrary(mainRef.current)
    setSettingsOpen(false)
    setStatsOpen(false)
    setAchOpen(false)
    setSetupOpen(false)
    setOpenId(game.id)
    setMenu(null)
  }
  const closeGame = () => {
    const current = openId ? games.find(game => game.id === openId) : undefined
    const hero = document.querySelector('.gp-hero')
    const heroImage = document.querySelector<HTMLImageElement>('.gp-hero-img.ready')
    closingRef.current = current && hero ? { id: current.id, rect: rectOf(hero.getBoundingClientRect()), src: heroImage?.currentSrc || coverSrc(current.cover) } : null
    beginClose(document.querySelector<HTMLElement>('.game-page'))
    zoomRef.current = null
    setOpenId(null)
    if (backToStats.current) { backToStats.current = false; setStatsOpen(true) }
  }
  const openSettings = (id?: string | null) => {
    const page = sectionFor(id ?? null)
    if (!settingsOpen && !openId) savedScroll.current = scrollRef.current?.scrollTop ?? savedScroll.current
    setOpenId(null)
    setStorageOpen(false)
    setStatsOpen(false)
    setAchOpen(false)
    if (page) { setSettingsPage(page); setSettingsAnchor(anchorFor(id ?? null)) }
    setSetupOpen(false)
    setSettingsOpen(true)
  }
  openSettingsRef.current = openSettings
  const closeSettings = () => setSettingsOpen(false)
  const openBackloggd = () => { openSettings('accounts'); setSettingsAnchor('settings-backloggd') }
  const openStats = () => {
    if (!settingsOpen && !openId && !statsOpen) savedScroll.current = scrollRef.current?.scrollTop ?? savedScroll.current
    setOpenId(null)
    setSettingsOpen(false)
    setStorageOpen(false)
    setSetupOpen(false)
    setAchOpen(false)
    setStatsOpen(true)
  }
  const closeStats = () => setStatsOpen(false)
  const openAch = () => {
    if (!settingsOpen && !openId && !statsOpen && !achOpen) savedScroll.current = scrollRef.current?.scrollTop ?? savedScroll.current
    setOpenId(null)
    setSettingsOpen(false)
    setStorageOpen(false)
    setSetupOpen(false)
    setStatsOpen(false)
    setAchOpen(true)
  }
  const closeAch = () => setAchOpen(false)
  const openSheet = (focus?: KeyId) => setSheet({ open: true, focus })
  const closeSheet = () => setSheet(current => ({ ...current, open: false }))
  const beginEdit = (game: Game) => {
    setEditingGame(game)
    setEditTitle(game.title)
    setEditGenre(game.genre || '')
    setEditFavorite(game.favorite)
    setMenu(null)
  }
  const saveEdit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    if (!editingGame || !editTitle.trim()) return
    try {
      await window.lobby.library.save({ ...withoutRoutes(editingGame), title: editTitle.trim(), genre: editGenre.trim() || undefined, favorite: editFavorite })
      const nextGames = await window.lobby.library.list()
      setGames(nextGames)
      setEditingGame(null)
      notice(t('app.gameDetailsSaved'))
    } catch (error) {
      notice(error instanceof Error ? error.message : t('app.couldNotSaveDetails'))
    }
  }
  const setCover = async (game: Game) => {
    await window.lobby.library.chooseCover(game.id)
    await refresh()
  }
  const sgdbSettingsKey = JSON.stringify([settings.steamGridDbStyles, settings.steamGridDbAnimated, settings.steamGridDbNsfw, settings.steamGridDbHumor])
  const sgdbPages = useSgdbPages('grid', sgdbGame?.id ?? '', sgdbSettingsKey)
  const sgdbCovers = useMemo(() => pickerCovers(sgdbPages.covers, settings.steamGridDbAnimated), [sgdbPages.covers, settings.steamGridDbAnimated])
  const startSgdb = sgdbPages.start
  const resetSgdb = sgdbPages.reset
  useEffect(() => { if (sgdbGame) void startSgdb(); else resetSgdb() }, [sgdbGame, startSgdb, resetSgdb])
  const findCover = async (game: Game) => {
    setMenu(null)
    setSgdbApplying(false)
    setSgdbGame(game)
  }
  const closeFindCover = () => { setSgdbGame(null); setSgdbApplying(false) }
  const applySgdbCover = async (cover: SteamGridDbCover) => {
    if (!sgdbGame || sgdbApplying) return
    const game = sgdbGame
    setSgdbApplying(true)
    try {
      const nextGames = await window.lobby.steamGridDb.apply(game.id, cover.url)
      setGames(nextGames)
      closeFindCover()
      notice(t('app.coverUpdated'))
    } catch (error) {
      setSgdbApplying(false)
      notice(error instanceof Error ? error.message : t('app.couldNotApplyCover'))
    }
  }
  const linkAnotherGame = (game: Game) => {
    setLinkingGame(game)
    setLinkQuery('')
    setLinkPicked([])
    setMenu(null)
  }
  const toggleLinkPick = (id: string) => setLinkPicked(current => current.includes(id) ? current.filter(other => other !== id) : [...current, id])
  const linked = (nextGames: Game[], keptId: string) => {
    setGames(nextGames)
    setLinkReview(null)
    setLinkingGame(null)
    if (openId && !nextGames.some(game => game.id === openId)) setOpenId(keptId)
    notice(t('app.gamesLinked'))
  }
  const menuAction = async (action: MenuAction, game: Game) => {
    setMenu(null)
    if (action === 'Play') return launch(game)
    if (action === 'Edit metadata') return beginEdit(game)
    if (action === 'Set custom cover') return setCover(game)
    if (action === 'Find cover on SteamGridDB') return findCover(game)
    if (action === 'Link another game') return linkAnotherGame(game)
    if (action === 'Link to launcher') return setLauncherLinkId(game.id)
    if (action === 'Status') return setStatusGameId(game.id)
    if (action === 'Add to collection') return setCollectionDialog({ game })
    if (action === 'Hide' || action === 'Unhide') {
      const nextGames = await window.lobby.library.save({ ...withoutRoutes(game), hidden: action === 'Hide' })
      setGames(nextGames)
      return
    }
    if (action === 'Open install folder') return window.lobby.library.chooseInstallFolder(game.id)
    if (action === 'Remove') setRemoving(game)
  }
  const removeGame = async (game: Game, choice: RemoveChoice) => {
    setRemoving(null)
    let deleteBackups = false
    try {
      const saves = await window.lobby.saveBackups.get(game.id)
      deleteBackups = saves.snapshots.length > 0 && window.confirm(removeBackupsPrompt(game.title, saves.snapshots.length, formatBytes(saves.totalBytes)))
    } catch (error) {
      notice(t('app.backupsCheckFailed', { reason: error instanceof Error ? error.message : t('app.unknownError') }))
    }
    try { await window.lobby.library.remove(game.id, choice === 'block') }
    catch (error) { notice(error instanceof Error ? error.message : t('app.unknownError')); return }
    setOpenId(current => current === game.id ? null : current)
    await refresh()
    if (choice === 'block') notice(t('app.removedBlocked', { title: game.title }))
    if (deleteBackups) {
      try { await window.lobby.saveBackups.deleteGame(game.id); notice(t('app.removedWithBackups', { title: game.title })) }
      catch (error) { notice(t('app.removedBackupsKept', { title: game.title, reason: error instanceof Error ? error.message : t('app.unknownError') })) }
    }
  }
  const scan = async () => {
    setScanBusy(true)
    try {
      const result = await window.lobby.library.scan()
      await refresh()
      notice(result.errors?.length ? t('app.importedRecords', { count: String(result.imported || 0), error: result.errors[0] }) : t('app.libraryUpdated', { count: String(result.total) }))
    } catch (error) {
      notice(error instanceof Error ? error.message : t('app.libraryScanFailed'))
    } finally {
      setScanBusy(false)
    }
  }
  const addLocalGame = async () => {
    setLocalBusy(true)
    try {
      const result = await window.lobby.library.addLocalGame()
      if (!result) return
      setGames(result.games)
      const added = result.games.find(game => game.id === result.gameId)
      if (added) openGame(added)
      notice(added ? t('app.addedTitle', { title: added.title }) : t('app.gameAdded'))
    } catch (error) {
      notice(error instanceof Error ? error.message : t('app.couldNotAddGame'))
    } finally {
      setLocalBusy(false)
    }
  }
  const openAdd = (source = '') => {
    setAddSource(source)
    setAddIdentifier('')
    setAddKind('')
    setAdding(true)
  }
  const kindFor = (launcher: CustomLauncher): LauncherTargetKind => {
    const kinds = launcherKinds(launcher)
    return addKind && kinds.includes(addKind) ? addKind : kinds[0]
  }
  const addGame = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault()
    const data = new FormData(event.currentTarget)
    const launcher = launchers.find(item => item.id === addSource)
    if (launcher) {
      const kind = kindFor(launcher)
      const typed = kind === 'identifier' && !isLabelOnly(launcher)
      if (typed && identifierProblem(addIdentifier)) return
      setAddBusy(true)
      try {
        const result = await window.lobby.launchers.addGame(launcher.id, String(data.get('title') ?? ''), typed ? addIdentifier : null, isLabelOnly(launcher) ? undefined : kind)
        if (!result) return
        setGames(result.games)
        setAdding(false)
        const added = result.games.find(game => game.id === result.gameId)
        if (added) openGame(added)
        notice(added ? t('app.addedTitleTo', { title: added.title, name: launcher.name }) : t('app.gameAdded'))
      } catch (error) {
        notice(error instanceof Error ? error.message : t('app.couldNotAddGame'))
      } finally {
        setAddBusy(false)
      }
      return
    }
    try {
      await window.lobby.library.add(String(data.get('title')), String(data.get('target')))
      setAdding(false)
      await refresh()
      notice(t('app.gameAdded'))
    } catch (error) {
      notice(error instanceof Error ? error.message : t('app.couldNotAddGame'))
    }
  }

  useEffect(() => {
    void refresh()
    const offLibrary = window.lobby.library.onChanged(() => { setLibraryVersion(value => value + 1); void refresh() })
    void window.lobby.tracking.status().then(setRunning).catch(() => {})
    const offTracking = window.lobby.tracking.onChanged(setRunning)
    const offSettings = window.lobby.settings.onChanged(setSettings)
    const offOpen = window.lobby.settings.onOpen(id => openSettingsRef.current(id))
    const offTrayHint = window.lobby.app.onTrayHint(() => notice(t('app.trayHint')))
    const offSgdb = window.lobby.steamGridDb.onFetched(summary => { if (summary.updated > 0) notice(t('app.coversAdded', { count: summary.updated })) })
    const resize = () => setGridWidth(scrollRef.current?.clientWidth || window.innerWidth - 90)
    const observer = new ResizeObserver(resize)
    if (scrollRef.current) observer.observe(scrollRef.current)
    resize()
    const key = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement
      const typing = ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName) || target.isContentEditable
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        searchRef.current?.focus()
        return
      }
      if ((event.ctrlKey || event.metaKey) && event.key === ',') {
        event.preventDefault()
        openSettings()
        return
      }
      if (event.key === 'Escape') {
        if (sheet.open) return
        const dialogOpen = !!(menu || addMenu || adding || editingGame || sgdbGame || linkingGame || linkReview || launcherLinkId || collectionDialog || statusGameId || removing || document.querySelector('.modal-scrim'))
        if (settingsOpen && !dialogOpen) {
          if (typing) target.blur(); else closeSettings()
          return
        }
        if (statsOpen && !dialogOpen && !openId) {
          if (typing) target.blur(); else closeStats()
          return
        }
        if (achOpen && !dialogOpen && !openId) {
          if (typing) target.blur(); else closeAch()
          return
        }
        if (!dialogOpen && openId) closeGame()
        setMenu(null)
        setAddMenu(false)
        setLauncherLinkId(null)
        setAdding(false)
        setEditingGame(null)
        setSgdbGame(null)
        return
      }
      if (!typing && !openId && ['ArrowRight', 'ArrowLeft', 'ArrowDown', 'ArrowUp'].includes(event.key)) {
        event.preventDefault()
        const list = filteredRef.current
        if (!list.length) return
        let index = list.findIndex(game => game.id === focusedIdRef.current)
        if (index < 0) index = 0
        else {
          const delta = event.key === (isRtl() ? 'ArrowLeft' : 'ArrowRight') ? 1 : event.key === (isRtl() ? 'ArrowRight' : 'ArrowLeft') ? -1 : event.key === 'ArrowDown' ? colsRef.current : -colsRef.current
          const from = index
          index = Math.max(0, Math.min(list.length - 1, index + delta))
          if (event.ctrlKey) {
            moveGameRef.current(from, index)
            scrollToRowRef.current(Math.floor(index / colsRef.current))
            return
          }
        }
        const next = list[index]
        setFocusedId(next.id)
        scrollToRowRef.current(Math.floor(index / colsRef.current))
        return
      }
      if (event.key === 'Enter' && !typing) {
        const game = filteredRef.current.find(item => item.id === focusedIdRef.current)
        if (game && !openId && !menu && !adding && !editingGame && !target.closest('button')) {
          event.preventDefault()
          openGame(game, scrollRef.current?.querySelector('[data-game-id="' + CSS.escape(game.id) + '"]'))
        }
      }
    }
    window.addEventListener('keydown', key)
    return () => {
      offLibrary()
      offTracking()
      offSettings()
      offOpen()
      offSgdb()
      offTrayHint()
      observer.disconnect()
      window.removeEventListener('keydown', key)
    }
  }, [openId, menu, addMenu, adding, editingGame, sgdbGame, linkingGame, linkReview, launcherLinkId, collectionDialog, statusGameId, removing, settingsOpen, statsOpen, achOpen, sheet.open])

  useEffect(() => { applyTheme(settings.theme, settings); return applyMotion(settings.motion, settings.animations) }, [settings])
  useEffect(() => {
    const timer = window.setTimeout(() => {
      void window.lobby.updates.autoCheck().then(info => { if (info?.available) setUpdateNotice(info) }).catch(() => undefined)
    }, 10_000)
    return () => window.clearTimeout(timer)
  }, [])
  const openGameData = openId ? games.find(game => game.id === openId) : undefined
  const pageOpen = !!openGameData && !settingsOpen
  const awayFromLibrary = pageOpen || settingsOpen || statsOpen || achOpen || setupOpen
  const libActive = !statsOpen && !achOpen && !storageOpen && !settingsOpen && !setupOpen
  const wasAway = useRef(false)
  useLayoutEffect(() => {
    if (wasAway.current && !awayFromLibrary && scrollRef.current) {
      const top = savedScroll.current
      scrollRef.current.scrollTop = top
      requestAnimationFrame(() => { if (scrollRef.current) scrollRef.current.scrollTop = top })
      const closing = closingRef.current
      closingRef.current = null
      if (closing) {
        const find = () => {
          const poster = scrollRef.current?.querySelector('[data-game-id="' + CSS.escape(closing.id) + '"] .poster')
          const grid = scrollRef.current?.getBoundingClientRect()
          const box = poster?.getBoundingClientRect()
          if (!poster || !grid || !box || !isRectVisible(rectOf(box), rectOf(grid))) return null
          return { rect: rectOf(box), radius: Number.parseFloat(getComputedStyle(poster).borderTopLeftRadius) || 12 }
        }
        const parts = mainRef.current ? Array.from(mainRef.current.children) : []
        requestAnimationFrame(() => requestAnimationFrame(() => {
          const grid = scrollRef.current?.getBoundingClientRect()
          zoomOut(closing.rect, closing.src, find(), parts, grid ? { x: grid.left + grid.width / 2, y: grid.top + grid.height / 2 } : undefined)
        }))
      } else if (mainRef.current && !pageOpen) {
        fadeIn(Array.from(mainRef.current.children), 160)
      }
    }
    wasAway.current = awayFromLibrary
  }, [awayFromLibrary, pageOpen])
  useEffect(() => {
    const resize = () => setGridWidth(scrollRef.current?.clientWidth || window.innerWidth - 90)
    if (!scrollRef.current) return
    const observer = new ResizeObserver(resize)
    observer.observe(scrollRef.current)
    resize()
    return () => observer.disconnect()
  }, [awayFromLibrary])
  const tintOf = useMemo(() => new Map(games.map((game, index) => [game.id, index])), [games])
  const runningById = useMemo(() => new Map(running.map(item => [item.gameId, item])), [running])
  const nowPlaying = useMemo(() => {
    const item = running.find(entry => entry.state === 'running') || running[0]
    const game = item && games.find(entry => entry.id === item.gameId)
    return item && game ? { item, game } : null
  }, [running, games])

  const setInstalledFilter = async (value: boolean) => {
    try { setSettings(await window.lobby.settings.save({ showOnlyInstalled: value })) }
    catch (error) { notice(error instanceof Error ? error.message : t('app.settingsNotSaved')) }
  }
  const fuzzy = useMemo(() => new Fuse(games, { keys: ['title', 'genre', 'store'], threshold: 0.38, ignoreLocation: true }), [games])
  const onlyInstalled = settings.showOnlyInstalled
  const activeCollection = useMemo(() => { const id = filterCollectionId(store); return id ? collections.list.find(item => item.id === id) : undefined }, [store, collections.list])
  const activeStatus = filterStatus(store)
  const inSource = useMemo(() => {
    if (activeStatus) {
      const ids = new Set(statuses.list.filter(item => item.status === activeStatus).map(item => item.gameId))
      return (game: Game) => ids.has(game.id)
    }
    if (!activeCollection) return (game: Game) => gameMatchesFilter(game, store)
    const members = new Set(activeCollection.gameIds)
    return (game: Game) => members.has(game.id)
  }, [activeCollection, activeStatus, statuses.list, store])
  const filtered = useMemo(() => {
    const candidates = query.trim() ? fuzzy.search(query).map(result => result.item) : games
    return candidates.filter(game =>
      (!onlyInstalled || isInstalled(game)) &&
      (view === 'Hidden' ? game.hidden : !game.hidden) &&
      inSource(game) &&
      (view !== 'Favorites' || game.favorite)
    )
  }, [games, query, inSource, view, fuzzy, onlyInstalled])
  const railStores = useMemo(() => stores.filter(item => item === store || games.some(game => game.store === item && !game.hidden && (!onlyInstalled || isInstalled(game)))), [games, store, onlyInstalled])
  const counts = useMemo(() => {
    const shown = games.filter(game => !onlyInstalled || isInstalled(game))
    const visible = shown.filter(game => !game.hidden)
    const per = (filter: string) => visible.filter(game => gameMatchesFilter(game, filter)).length
    return { all: visible.length, favorites: visible.filter(game => game.favorite).length, hidden: shown.length - visible.length, per }
  }, [games, onlyInstalled])
  const activeLauncher = useMemo(() => { const id = filterLauncherId(store); return id ? launchers.find(item => item.id === id) : undefined }, [store, launchers])
  useEffect(() => { if (filterLauncherId(store) && !activeLauncher) setStore('All Games') }, [store, activeLauncher]) // i18n-same
  useEffect(() => { if (filterCollectionId(store) && !activeCollection) setStore('All Games') }, [store, activeCollection]) // i18n-same
  const shownIds = useMemo(() => new Set(games.filter(game => !game.hidden && (!onlyInstalled || isInstalled(game))).map(game => game.id)), [games, onlyInstalled])
  const sideStatuses = useMemo(() => {
    const used = statusCounts(statuses.list, shownIds)
    return activeStatus && !used.some(item => item.status === activeStatus) ? [...used, { status: activeStatus, count: 0 }] : used
  }, [statuses.list, shownIds, activeStatus])
  const storeName = (game: Game) => displayStore(game, launchers)
  const sortGames = useCallback((list: Game[]) => {
    if (sortBy === 'custom') return sortByOrder(list, customOrder)
    const name = (game: Game) => displayStore(game, launchers)
    return [...list].sort((a, b) =>
      sortBy === 'lastPlayed' ? effectiveLastPlayed(b, storeTimes) - effectiveLastPlayed(a, storeTimes) :
        sortBy === 'playtime' ? effectiveSeconds(b, storeTimes) - effectiveSeconds(a, storeTimes) :
          sortBy === 'library' ? name(a).localeCompare(name(b)) || a.title.localeCompare(b.title) : a.title.localeCompare(b.title)
    )
  }, [sortBy, customOrder, launchers, storeTimes])
  const ordered = useMemo(() => query.trim() ? filtered : sortGames(filtered), [filtered, query, sortGames])
  const filterKey = gridKey(view, store, onlyInstalled)
  const [shownKey, setShownKey] = useState(filterKey)
  const shownGames = useRef<Game[]>([])
  const swapping = shownKey !== filterKey
  if (!swapping) shownGames.current = ordered
  const gridGames = swapping ? shownGames.current : ordered
  const density = gridMetrics(effectiveTheme(settings.theme).gap, settings.gridDensity)
  const cols = gridColumns(gridWidth, settings.posterWidth, density.gap)
  filteredRef.current = ordered
  focusedIdRef.current = focusedId
  colsRef.current = cols
  const rows = useMemo(() => Array.from({ length: Math.ceil(gridGames.length / cols) }, (_, index) => gridGames.slice(index * cols, (index + 1) * cols)), [gridGames, cols])
  const virtual = useVirtualizer({ count: rows.length, getScrollElement: () => scrollRef.current, estimateSize: () => estimateRowHeight(settings.posterWidth, density), overscan: 3 })
  scrollToRowRef.current = row => virtual.scrollToIndex(row, { align: 'auto' })
  // Another sort never overwrites an arrangement the user already made.
  const canArrange = () => {
    if (swapping) return false
    if (query.trim()) { notice(t('app.clearSearchToMove')); return false }
    if (sortBy !== 'custom' && customOrder.length > 0) { notice(t('app.setSortToMove')); return false }
    return true
  }
  const moveGame = (from: number, to: number) => {
    const next = placeInOrder(sortGames(games).map(game => game.id), ordered.map(game => game.id), from, to)
    try { window.localStorage.setItem(ORDER_KEY, JSON.stringify(next)) } catch { notice(t('app.orderNotSaved')) }
    setCustomOrder(next)
    if (sortBy !== 'custom') { setSortBy('custom'); notice(t('app.orderSaved')) }
  }
  moveGameRef.current = (from, to) => { if (from !== to && canArrange()) moveGame(from, to) }
  const cardDrag = useCardDrag({
    scroll: scrollRef, grid: virtualRef, cols, count: gridGames.length,
    rowStart: row => virtual.measurementsCache[row]?.start ?? 0,
    canDrag: canArrange, onDrop: moveGame
  })
  useEffect(() => cardDrag.cancel, [gridGames, cols, awayFromLibrary, cardDrag.cancel])
  useEffect(() => {
    if (shownKey === filterKey) return
    const target = virtualRef.current
    const ms = durationFor(140, currentMotion())
    const swap = () => { if (scrollRef.current) scrollRef.current.scrollTop = 0; setShownKey(filterKey) }
    const fade = target && ms > 0 ? play(target, [{ opacity: 1 }, { opacity: 0 }], ms, { fill: 'forwards' }) : null
    if (!fade) { swap(); return }
    let live = true
    fade.finished.then(() => { if (live) swap() }, () => { if (live) swap() })
    return () => { live = false }
  }, [filterKey, shownKey])
  const lastShown = useRef(shownKey)
  useLayoutEffect(() => {
    if (lastShown.current === shownKey) return
    lastShown.current = shownKey
    const target = virtualRef.current
    if (!target) return
    target.getAnimations().forEach(animation => animation.cancel())
    const level = currentMotion()
    play(target, level === 'full' ? [{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'none' }] : [{ opacity: 0 }, { opacity: 1 }], durationFor(200, level), { fill: 'backwards' })
  }, [shownKey])
  const visibleRowsKey = virtual.getVirtualItems().map(row => row.index).join(',')
  useEffect(() => {
    if (!focusedId) return
    const escaped = CSS.escape(focusedId)
    scrollRef.current?.querySelector<HTMLElement>('[data-game-id="' + escaped + '"]')?.focus({ preventScroll: true })
  }, [focusedId, visibleRowsKey])
  useEffect(() => {
    if (focusedId && !ordered.some(game => game.id === focusedId)) setFocusedId(null)
  }, [ordered, focusedId])

  const statusGame = statusGameId ? games.find(game => game.id === statusGameId) : undefined
  const launcherLinkGame = launcherLinkId ? games.find(game => game.id === launcherLinkId) : undefined
  const menuOptions: Array<{ action: MenuAction; label: string; disabled?: boolean }> = [
    { action: 'Play', label: t('app.play') }, // i18n-same
    { action: 'Edit metadata', label: t('app.editMetadata') }, // i18n-same
    { action: 'Set custom cover', label: t('app.setCustomCover') }, // i18n-same
    { action: 'Find cover on SteamGridDB', label: t('app.findCoverSgdb') }, // i18n-same
    { action: 'Link another game', label: t('app.linkAnotherGame') }, // i18n-same
    ...(launchers.length > 0 ? [{ action: 'Link to launcher' as const, label: t('app.linkToLauncher') }] : []), // i18n-same
    { action: menu?.game.hidden ? 'Unhide' : 'Hide', label: menu?.game.hidden ? t('app.unhide') : t('app.hide') }, // i18n-same
    { action: 'Status', label: t('app.statusMenu') }, // i18n-same
    { action: 'Add to collection', label: t('app.addToCollectionMenu') }, // i18n-same
    { action: 'Open install folder', label: t('app.openInstallFolder') }, // i18n-same
    { action: 'Remove', label: t('common.remove') } // i18n-same
  ]

  const pageActions: GamePageActions = {
    back: closeGame,
    play: (game, route) => void launch(game, route),
    edit: beginEdit,
    setCover: game => void setCover(game).catch(error => notice(error instanceof Error ? error.message : t('app.couldNotSetCover'))),
    findCover: game => void findCover(game),
    link: linkAnotherGame,
    toggleHidden: game => void menuAction(game.hidden ? 'Unhide' : 'Hide', game), // i18n-same
    toggleFavorite: game => void window.lobby.library.save({ ...withoutRoutes(game), favorite: !game.favorite }).then(setGames).catch(error => notice(error instanceof Error ? error.message : t('app.couldNotUpdateFavorite'))),
    openFolder: game => void window.lobby.library.chooseInstallFolder(game.id).catch(error => notice(error instanceof Error ? error.message : t('app.couldNotOpenFolder'))),
    remove: game => void menuAction('Remove', game), // i18n-same
    setEmulator: async (game, routeIndex, emulatorId) => { setGames(await window.lobby.library.setEmulator(game.id, routeIndex, emulatorId)) },
    linkLauncher: game => setLauncherLinkId(game.id),
    editCollections: game => setCollectionDialog({ game }),
    unassignLauncher: async (game, launcherId) => { setGames(await window.lobby.launchers.unassign(game.id, launcherId)) },
    renameRoute: async (game, index, name) => { setGames(await window.lobby.library.renameRoute(game.id, routeRef(game.routes[index], index), name)) },
    setRouteArgs: async (game, index, args) => { setGames(await window.lobby.library.setRouteArgs(game.id, routeRef(game.routes[index], index), args)) },
    routeArgsPending: (game, index) => window.lobby.library.routeArgsPending(game.id, routeRef(game.routes[index], index)),
    routeArgsCheck: (game, index, args) => window.lobby.library.routeArgsCheck(game.id, routeRef(game.routes[index], index), args),
    unlinkPreview: (game, index) => window.lobby.library.unlinkPreview(game.id, routeRef(game.routes[index], index)),
    unlink: async (game, index) => {
      const result = await window.lobby.library.unlink(game.id, routeRef(game.routes[index], index))
      setGames(result.games)
      const split = result.games.find(other => other.id === result.gameId)
      notice(split ? t('app.unlinkedOwn', { title: split.title }) : t('app.unlinked'))
    }
  }

  return <KeysUiContext.Provider value={{ keys, openSheet, openTab: () => openSettings('api-keys') }}><div className={'app-shell' + (collapsed ? ' side-compact' : '')}>
    <div className="window-controls">
      <button className="title-action" onClick={() => window.lobby.window.minimize()} aria-label={t('app.minimize')}><Minus size={16} strokeWidth={1.5} /></button>
      <button className="title-action" onClick={() => window.lobby.window.toggleMaximize()} aria-label={t('app.maximize')}><Square size={16} strokeWidth={1.5} /></button>
      <button className="title-action close" onClick={() => window.lobby.window.close()} aria-label={t('common.close')}><X size={16} strokeWidth={1.5} /></button>
    </div>
    <aside className={'sidebar' + (collapsed ? ' compact' : '')} onClickCapture={() => { if (setupOpen) setSetupOpen(false) }}>
      <div className="side-head" data-tauri-drag-region="deep">
        {!collapsed && <>
          <div className="side-brand"><span>GameLobbies</span></div>
          <button className="side-toggle" onClick={() => setManualCollapsed(true)} title={t('app.collapseSidebar')} aria-label={t('app.collapseSidebar')} aria-expanded><PanelLeftClose size={16} strokeWidth={1.5} /></button>
        </>}
        {collapsed && (narrow
          ? <GlMark size={24} className="gl-mark" />
          : <button className="side-mark-toggle" onClick={() => setManualCollapsed(false)} title={t('app.expandSidebar')} aria-label={t('app.expandSidebar')} aria-expanded={false}><GlMark size={24} className="gl-mark" /></button>)}
      </div>
      <button className="side-row side-search" onClick={() => searchRef.current?.focus()} title={t('app.searchTitle')}><Search size={16} strokeWidth={1.5} /><span className="side-text">{t('common.search')}</span><kbd>Ctrl K</kbd>{/* i18n-same */}</button>
      <div className="side-scroll">
      <div className="side-label">{t('app.library')}</div>
      <div className="side-list">
        <button className={'side-row' + (libActive && view === 'All Games' && store === 'All Games' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('All Games'); setStore('All Games') }} title={t('app.allGames')}><Library size={16} strokeWidth={1.5} /><span className="side-text">{t('app.allGames')}</span>{/* i18n-same */}<span className="side-count">{counts.all}</span></button>
        <button className={'side-row' + (libActive && view === 'Favorites' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('Favorites') }} title={t('app.favorites')}><Heart size={16} strokeWidth={1.5} /><span className="side-text">{t('app.favorites')}</span><span className="side-count">{counts.favorites}</span>{/* i18n-same */}</button>
        <button className={'side-row' + (statsOpen ? ' active' : '')} onClick={() => statsOpen ? closeStats() : openStats()} title={t('app.statistics')}><BarChart3 size={16} strokeWidth={1.5} /><span className="side-text">{t('app.statistics')}</span></button>
        <button className={'side-row' + (achOpen ? ' active' : '')} onClick={() => achOpen ? closeAch() : openAch()} title={t('app.achievements')}><Trophy size={16} strokeWidth={1.5} /><span className="side-text">{t('app.achievements')}</span></button>
        <button className={'side-row' + (libActive && view === 'Hidden' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('Hidden') }} title={t('app.hiddenGames')}><EyeOff size={16} strokeWidth={1.5} /><span className="side-text">{t('app.hidden')}</span><span className="side-count">{counts.hidden}</span>{/* i18n-same */}</button>
        <button className={'side-row' + (storageOpen ? ' active' : '')} onClick={() => { setOpenId(null); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(!storageOpen) }} title={t('app.storage')}><HardDrive size={16} strokeWidth={1.5} /><span className="side-text">{t('app.storage')}</span></button>
        <button className={'side-row' + (historyOpen ? ' active' : '')} onClick={() => setHistoryOpen(true)} title={t('app.playHistoryTitle')}><History size={16} strokeWidth={1.5} /><span className="side-text">{t('app.playHistory')}</span></button>
      </div>
      {sideStatuses.length > 0 && <><div className="side-label">{t('app.status')}</div>
      <div className="side-list">{sideStatuses.map(({ status, count }) => {
        const filter = statusFilter(status)
        const Icon = STATUS_ICONS[status]
        return <button key={status} className={'side-row' + (libActive && store === filter ? ' active' : '')} title={STATUS_NAMES[status]} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><Icon size={16} strokeWidth={1.5} /><span className="side-text">{STATUS_NAMES[status]}</span><span className="side-count">{count}</span>{/* i18n-same */}</button>
      })}</div></>}
      <div className="side-label">{t('app.collections')}</div>
      <div className="side-list">{collections.list.map(item => {
        const filter = collectionFilter(item.id)
        return <button key={item.id} className={'side-row coll-side' + (libActive && store === filter ? ' active' : '')} title={item.name} aria-label={item.name} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><span className="coll-mark" aria-hidden="true">{collectionInitial(item.name)}</span><span className="side-text">{item.name}</span><span className="side-count">{countShown(item, shownIds)}</span>{/* i18n-same */}</button>
      })}<button className="side-row" title={t('app.newCollection')} onClick={() => setCollectionDialog({ game: null })}><Plus size={16} strokeWidth={1.5} /><span className="side-text">{t('app.newCollection')}</span></button></div>
      <div className="side-label">{t('app.stores')}</div>
      <div className="side-list">{railStores.map(item =>
        <button key={item} className={'side-row' + (libActive && store === item ? ' active' : '')} title={item} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === item ? 'All Games' : item); setView('All Games') }}><StoreIcon store={item} size={16} /><span className="side-text">{item}</span><span className="side-count">{counts.per(item)}</span>{/* i18n-same */}</button>
      )}{launchers.map(item => {
        const filter = launcherFilter(item.id)
        return <button key={filter} className={'side-row' + (libActive && store === filter ? ' active' : '')} title={item.name} aria-label={item.name} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><LauncherIcon launcher={item} size={16} /><span className="side-text">{item.name}</span><span className="side-count">{counts.per(filter)}</span>{/* i18n-same */}</button>
      })}<button className="side-row" title={t('app.addSource')} onClick={() => openSettings()}><Plus size={16} strokeWidth={1.5} /><span className="side-text">{t('app.addSource')}</span></button></div>
      </div>
      <div className="side-bottom">
        {nowPlaying && !(pageOpen && openId === nowPlaying.game.id) && <NowPlaying game={nowPlaying.game} entry={nowPlaying.item} onOpen={() => openGame(nowPlaying.game)} />}
        <button className="side-row" title={t('app.exportLibrary')} onClick={() => void window.lobby.backup.export()}><CloudDownload size={16} strokeWidth={1.5} /><span className="side-text">{t('app.exportLibrary')}</span></button>
        <button className={'side-row' + (settingsOpen ? ' active' : '')} title={t('app.settingsTitle')} onClick={() => openSettings()}><SettingsGear size={16} strokeWidth={1.5} /><span className="side-text">{t('common.settings')}</span><kbd>Ctrl ,</kbd>{/* i18n-same */}</button>
        <button className="side-row" title={t('app.quit')} onClick={() => window.lobby.app.quit()}><X size={16} strokeWidth={1.5} /><span className="side-text">{t('app.quit')}</span></button>
      </div>
    </aside>
    <main ref={mainRef} className={'main' + (pageOpen ? ' page-open' : '') + (settingsOpen || setupOpen ? ' settings-open' : '') + ((statsOpen || achOpen) && !pageOpen && !settingsOpen ? ' stats-open' : '')}>
      {setupOpen && setupInfo && <SetupView info={setupInfo} settings={settings} onSettings={setSettings} accounts={accounts} keys={keys} say={notice} onDone={closeSetup} />}
      {!setupOpen && settingsOpen && <SettingsView settings={settings} onSettings={setSettings} collections={collections} say={notice} keys={keys} accounts={accounts} backloggd={backloggd} onRunSetup={() => void openSetup()} page={settingsPage} onPage={setSettingsPage} anchor={settingsAnchor} onAnchorDone={() => setSettingsAnchor(undefined)} onClose={closeSettings} />}
      {!setupOpen && pageOpen && openGameData && <GamePage backTo={backToStats.current ? t('stats.statistics') : undefined} origin={zoomRef.current} collections={collections.list} game={openGameData} index={Math.max(0, games.findIndex(game => game.id === openGameData.id))} settings={settings} launchers={launchers} running={runningById.get(openGameData.id)} libraryVersion={libraryVersion} actions={pageActions} backloggd={backloggd} backloggdConnected={backloggdConnected} onBackloggdAdded={(next, days) => { backloggd.apply(next); notice(pastAddedText(days)) }} />}
      {!setupOpen && !pageOpen && !settingsOpen && statsOpen && <StatsView say={notice} onClose={closeStats} onOpenGame={id => { const game = games.find(item => item.id === id); if (game) { openGame(game); backToStats.current = true } }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && achOpen && <AchievementsDashboardView onClose={closeAch} onOpenGame={id => { const game = games.find(item => item.id === id); if (game) openGame(game) }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && !achOpen && storageOpen && <StorageView notice={notice} onClose={() => setStorageOpen(false)} onOpen={id => { const game = games.find(item => item.id === id); if (game) { setStorageOpen(false); openGame(game) } }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && !achOpen && !storageOpen && <>
      <div className="toolbar" data-tauri-drag-region="deep">
        <h1><span className="title-text">{view === 'All Games' ? (store === 'All Games' ? t('app.allGames') : activeLauncher ? activeLauncher.name : activeCollection ? activeCollection.name : activeStatus ? STATUS_NAMES[activeStatus] : store) : view === 'Favorites' ? t('app.favorites') : t('app.hidden')}</span>{/* i18n-same */}<span className="title-count">{filtered.length}</span></h1>
        <div className="toolbar-actions">
          <label className="searchbox"><Search size={16} strokeWidth={1.5} /><input ref={searchRef} value={query} onChange={event => setQuery(event.target.value)} placeholder={t('common.search')} /><kbd>Ctrl K</kbd>{/* i18n-same */}</label>
          <button className="icon-button" title={t('app.scanLibraries')} aria-label={t('app.scanLibraries')} onClick={() => void scan()} disabled={scanBusy}><CloudDownload size={16} strokeWidth={1.5} className={scanBusy ? 'spin' : ''} /></button>
          <div className="add-wrap">
            <button className="primary-button" aria-haspopup="menu" aria-expanded={addMenu} onClick={() => setAddMenu(open => !open)}><Plus size={16} strokeWidth={1.5} /> {t('app.addGame')} <ChevronDown size={16} strokeWidth={1.5} /></button>
            {addMenu && <>
              <div className="menu-dismiss gp-dismiss" onMouseDown={() => setAddMenu(false)} />
              <div className="context-menu add-menu" role="menu">
                <button role="menuitem" onClick={() => { setAddMenu(false); openAdd(activeLauncher?.id) }}>{activeLauncher ? t('app.addGameTo', { name: activeLauncher.name }) : t('app.storeLinkOrLauncher')}</button>
                <button role="menuitem" disabled={localBusy} title={t('app.pickLocalGame')} onClick={() => { setAddMenu(false); void addLocalGame() }}>{t('app.addLocalGame')}</button>
              </div>
            </>}
          </div>
        </div>
      </div>
      {setupInfo?.banner && <div className="setup-banner" role="status">
        <CircleUserRound size={16} aria-hidden="true" />
        <span><T id="app.storeAccountsBanner" tags={{ b: text => <b>{text}</b> }} /></span>
        <button type="button" className="primary-button" onClick={() => void openSetup()}>{t('app.setUp')}</button>
        <button type="button" className="update-notice-close" title={t('app.dismiss')} aria-label={t('app.dismissAccountsBanner')} onClick={() => void dismissSetupBanner()}><X size={16} /></button>
      </div>}
      <DuplicatesBanner duplicates={duplicates} launchers={launchers} onReview={() => setDuplicatesOpen(true)} />
      <div className="library-meta">
        <label className="sort-control">{t('app.sort')}<select value={sortBy} onChange={event => setSortBy(event.target.value as SortBy)}><option value="title">{t('app.sortTitle')}</option><option value="lastPlayed">{t('app.sortLastPlayed')}</option><option value="playtime">{t('app.sortPlaytime')}</option><option value="library">{t('app.sortLibrary')}</option><option value="custom">{t('app.sortCustom')}</option></select></label>
        <span className="meta-spacer" />
        <div className="segmented" role="group" aria-label={t('app.installedFilter')}><button className={onlyInstalled ? 'active' : ''} aria-pressed={onlyInstalled} onClick={() => void setInstalledFilter(true)}>{t('app.installed')}</button><button className={!onlyInstalled ? 'active' : ''} aria-pressed={!onlyInstalled} onClick={() => void setInstalledFilter(false)}>{t('app.all')}</button></div>
      </div>
      {view === 'All Games' && store === 'All Games' && !query && <RecentShelf games={games} libraryVersion={libraryVersion} onOpen={openGame} />}
      <section className="grid-scroll" ref={scrollRef} onContextMenu={event => { if (!(event.target as HTMLElement).closest('.game-card')) event.preventDefault() }}>
        <div className="virtual-content" ref={virtualRef} style={{ height: virtual.getTotalSize() }}>
          {virtual.getVirtualItems().map(row => {
            const gamesInRow = rows[row.index]
            return <div className="game-row" key={row.key} ref={virtual.measureElement} data-index={row.index} style={{ transform: 'translateY(' + row.start + 'px)', gridTemplateColumns: 'repeat(' + cols + ',minmax(0,1fr))' }}>
              {gamesInRow.map((game, index) => <article
                key={game.id}
                data-game-id={game.id}
                tabIndex={focusedId === game.id ? 0 : -1}
                className={'game-card' + (cardDrag.isHeld(row.index * cols + index) ? ' held' : '')}
                style={cardDrag.styleFor(row.index * cols + index)}
                onPointerDown={event => cardDrag.start(event, row.index * cols + index)}
                onFocus={() => setFocusedId(game.id)}
                onClick={event => openGame(game, event.currentTarget)}
                onContextMenu={event => { event.preventDefault(); setMenu({ x: event.clientX, y: event.clientY, game }) }}
              >
                <CardPoster game={game} index={tintOf.get(game.id) ?? 0}>
                  {runningById.has(game.id) && <span className={'run-badge ' + runningById.get(game.id)!.state}><span className="gp-live-dot" />{runningById.get(game.id)!.state === 'launching' ? t('app.launchingState') : t('app.playing')}</span>}
                  {settings.showBadges && <CardBadge game={game} launchers={launchers} />}
                  <button className="play-overlay" onClick={event => { event.stopPropagation(); void launch(game) }}><Play size={16} fill="currentColor" strokeWidth={1.5} /> {t('app.play')}</button>
                  <button className="card-more" aria-label={t('app.gameActions')} onClick={event => { event.stopPropagation(); setMenu({ x: event.clientX, y: event.clientY, game }) }}><MoreHorizontal size={16} strokeWidth={1.5} /></button>
                </CardPoster>
                <div className="card-title">{game.title}</div>
                <div className="card-subtitle">{storeName(game)}{effectiveSeconds(game, storeTimes) >= 60 && <> · <span className="card-hours">{t('app.hoursHours', { hours: String(Math.floor(effectiveSeconds(game, storeTimes) / 3600)) })}</span></>}</div>
              </article>)}
            </div>
          })}
        </div>
        {!swapping && !filtered.length && onlyInstalled && !query && games.some(game => (view === 'Hidden' ? game.hidden : !game.hidden) && inSource(game) && (view !== 'Favorites' || game.favorite)) ? <div className="empty"><Gamepad2 size={30} /><h3>{t('app.noInstalledHere')}</h3><p>{t('app.uninstalledHidden')}</p><button className="primary-button" onClick={() => void setInstalledFilter(false)}>{t('app.showAllGames')}</button></div> : !swapping && !filtered.length && <div className="empty"><Gamepad2 size={30} /><h3>{query ? t('app.noMatchingGames') : view === 'Hidden' ? t('app.noHiddenGames') : activeCollection || activeStatus ? t('app.noGamesHere') : t('app.libraryEmpty')}</h3><p>{view === 'Hidden' ? t('app.hiddenHint') : activeCollection ? t('app.collectionHint') : activeStatus ? t('app.statusHint') : t('app.emptyHint')}</p>{!activeCollection && !activeStatus && <button className="primary-button" onClick={() => void scan()}><CloudDownload size={16} /> {t('app.scanLibraries')}</button>}</div>}
      </section>
      </>}
    </main>
    {menu && <><div className="menu-dismiss" onMouseDown={() => setMenu(null)} /><div className="context-menu" style={{ left: Math.min(menu.x, window.innerWidth - 230), top: Math.min(menu.y, window.innerHeight - 400) }}>
      {menuOptions.map(option => <button key={option.action} disabled={option.disabled} className={(option.action === 'Remove' ? 'danger ' : '') + (option.disabled ? 'menu-item-disabled' : '')} onClick={() => { if (!option.disabled) void menuAction(option.action, menu.game) }}>{option.label}</button>)}
    </div></>}
    {removing && <RemoveDialog game={removing} onClose={() => setRemoving(null)} onChoose={choice => void removeGame(removing, choice)} />}
    {statusGame && <StatusDialog game={statusGame} libraryVersion={libraryVersion} canAdd={backloggdConnected && !statusGame.hidden && !settings.trackingExcludedGameIds.includes(statusGame.id)} onClose={() => setStatusGameId(null)} />}
    {collectionDialog && <CollectionsDialog game={collectionDialog.game && games.find(item => item.id === collectionDialog.game!.id) || null} collections={collections} say={notice} onClose={() => setCollectionDialog(null)} />}
    {historyOpen && <SessionHistory running={running} onClose={() => setHistoryOpen(false)} />}
    {adding && <div className="modal-scrim"><form className="modal" onSubmit={addGame}>
      {(() => {
        const launcher = launchers.find(item => item.id === addSource)
        const labelOnly = !!launcher && isLabelOnly(launcher)
        const kinds = launcher && !labelOnly ? launcherKinds(launcher) : []
        const kind = launcher ? (labelOnly ? 'file' : kindFor(launcher)) : undefined
        const identifierError = kind === 'identifier' && addIdentifier ? identifierProblem(addIdentifier) : ''
        return <>
          <div className="modal-head"><h2>{launcher ? t('app.addGameToTitle', { name: launcher.name }) : t('app.addAGame')}</h2><button type="button" aria-label={t('common.close')} onClick={() => setAdding(false)}><X size={16} /></button></div>
          {launchers.length > 0 && <label>{t('app.launchWith')}<select value={addSource} onChange={event => { setAddSource(event.target.value); setAddIdentifier('') }}>
            <option value="">{t('app.aStoreLink')}</option>
            {launchers.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
          </select></label>}
          {kinds.length > 1 && <div className="field-label">{t('app.thisGameUses')}
            <div className="chip-group" role="radiogroup" aria-label={t('app.whatThisGameUses')}>
              {kinds.map(item => <button key={item} type="button" role="radio" aria-checked={kind === item} className={'chip ' + (kind === item ? 'active' : '')} onClick={() => { setAddKind(item); setAddIdentifier('') }}>{kindLabel(item)}</button>)}
            </div></div>}
          <label>{t('app.title')}<input required={!launcher || kind === 'identifier'} name="title" placeholder={launcher && kind !== 'identifier' ? kind === 'folder' ? t('app.optionalFolderName') : t('app.optionalFileName') : t('app.gameTitle')} autoFocus /></label>
          {!launcher && <>
            <label>{t('app.storeLink')}<input required name="target" placeholder="steam://run/123" /></label>{/* i18n-same */}
            <p className="muted-text">{t('app.localGameHint')}</p>
          </>}
          {launcher && kind === 'identifier' && <>
            <label>{t('app.identifier')}<input required value={addIdentifier} onChange={event => setAddIdentifier(event.target.value)} placeholder={t('app.identifierHint')} spellCheck={false} aria-invalid={!!identifierError} /></label>
            {identifierError ? <div className="form-error" role="alert">{identifierError}</div> : <p className="muted-text">{t('app.identifierRules', { name: launcher.name })}</p>}
          </>}
          {launcher && labelOnly && <p className="muted-text">{t('app.labelOnlyHint', { name: launcher.name })}</p>}
          {launcher && !labelOnly && kind !== 'identifier' && <p className="muted-text">{kind === 'folder' ? t('app.chooseFolderHint', { name: launcher.name }) : t('app.chooseFileHint', { name: launcher.name })}</p>}
          <div className="modal-actions"><button type="button" className="secondary-button" onClick={() => setAdding(false)}>{t('common.cancel')}</button><button className="primary-button" disabled={addBusy || !!identifierError}>{launcher && kind !== 'identifier' ? (kind === 'folder' ? t('app.chooseFolder') : t('app.chooseFile')) : t('app.addGame')}</button></div>
        </>
      })()}
    </form></div>}
    {editingGame && <div className="modal-scrim"><form className="modal edit-modal" onSubmit={saveEdit}>
      <div className="modal-head"><h2>{t('app.editMetadata')}</h2><button type="button" aria-label={t('common.close')} onClick={() => setEditingGame(null)}><X size={16} /></button></div>
      <label>{t('app.title')}<input required value={editTitle} onChange={event => setEditTitle(event.target.value)} autoFocus /></label>
      <label>{t('app.genre')}<input value={editGenre} onChange={event => setEditGenre(event.target.value)} placeholder={t('app.optional')} /></label>
      <label className="toggle-row"><span>{t('app.favorite')}</span><input type="checkbox" checked={editFavorite} onChange={event => setEditFavorite(event.target.checked)} /></label>
      <div className="modal-actions"><button type="button" className="secondary-button" onClick={() => setEditingGame(null)}>{t('common.cancel')}</button><button className="primary-button">{t('app.saveChanges')}</button></div>
    </form></div>}
    {linkingGame && !linkReview && <div className="modal-scrim"><div className="modal link-modal">
      <div className="modal-head"><h2>{t('app.linkGames')}</h2><button type="button" aria-label={t('common.close')} onClick={() => setLinkingGame(null)}><X size={16} /></button></div>
      <p><T id="app.linkGamesHelp" values={{ title: linkingGame.title }} tags={{ b: text => <b>{text}</b> }} /></p>
      <label>{t('app.findGame')}<input value={linkQuery} onChange={event => setLinkQuery(event.target.value)} placeholder={t('common.search')} autoFocus /></label>
      <div className="link-game-list">
        {games.filter(game => game.id !== linkingGame.id && (!linkQuery.trim() || game.title.toLocaleLowerCase().includes(linkQuery.trim().toLocaleLowerCase()))).slice(0, 100).map(game =>
          <button className={'link-game-row' + (linkPicked.includes(game.id) ? ' picked' : '')} key={game.id} aria-pressed={linkPicked.includes(game.id)} onClick={() => toggleLinkPick(game.id)}><span><b>{game.title}</b><small>{storeName(game)} · {t('app.launchSources', { count: game.routes.length })}</small></span><span>{linkPicked.includes(game.id) ? t('app.selected') : t('app.select')}</span></button>
        )}
        {games.filter(game => game.id !== linkingGame.id && (!linkQuery.trim() || game.title.toLocaleLowerCase().includes(linkQuery.trim().toLocaleLowerCase()))).length === 0 && <div className="empty-inline">{t('app.noOtherMatching')}</div>}
      </div>
      <div className="modal-actions"><button className="secondary-button" onClick={() => setLinkingGame(null)}>{t('common.cancel')}</button><button className="primary-button" disabled={linkPicked.length === 0} onClick={() => setLinkReview([linkingGame.id, ...linkPicked])}>{linkPicked.length > 1 ? t('app.reviewLinkCount', { count: linkPicked.length + 1 }) : t('app.reviewLink')}</button></div>
    </div></div>}
    {launcherLinkGame && <LinkLauncherDialog game={launcherLinkGame} launchers={launchers} onGames={setGames} onClose={() => setLauncherLinkId(null)} />}
    {linkReview && <LinkReview gameIds={linkReview} onClose={() => setLinkReview(null)} onLinked={linked} />}
    {duplicatesOpen && <DuplicatesDialog duplicates={duplicates} launchers={launchers} seconds={playedSeconds} onGames={setGames} onClose={() => setDuplicatesOpen(false)} say={notice} />}
    {sgdbGame && <div className="modal-scrim"><div className="modal sgdb-modal" role="dialog" aria-label={t('app.findCoverFor', { title: sgdbGame.title })}>
      <div className="modal-head"><h2>{sgdbGame.title}</h2><button type="button" aria-label={t('common.close')} onClick={closeFindCover}><X size={16} /></button></div>
      {sgdbPages.state === 'loading' && <div className="empty-inline">{t('app.searchingSgdb')}</div>}
      {sgdbPages.state === 'nokey' && <div className="empty-inline">{t('app.sgdbNoKey')}<br /><button className="secondary-button" onClick={() => openSheet('steamgriddb')}>{t('app.addApiKey')}</button></div>}
      {sgdbPages.state === 'error' && <div className="empty-inline">{sgdbPages.error}</div>}
      {sgdbPages.state === 'ready' && sgdbCovers.length === 0 && !sgdbPages.hasMore && <div className="empty-inline">{t('app.noCoversFound')}</div>}
      {sgdbPages.state === 'ready' && sgdbCovers.length > 0 && <CoverTiles covers={sgdbCovers} animated={settings.steamGridDbAnimated} applying={sgdbApplying} onApply={cover => void applySgdbCover(cover)} />}
      {sgdbPages.state === 'ready' && (sgdbCovers.length > 0 || sgdbPages.hasMore) && <LoadMore shown={sgdbCovers.length} hasMore={sgdbPages.hasMore} loading={sgdbPages.loadingMore} onMore={() => void sgdbPages.loadMore()} noun="cover" />}
      {sgdbPages.state === 'ready' && sgdbPages.error && <div className="empty-inline">{sgdbPages.error}</div>}
      {sgdbApplying && <div className="sgdb-applying" role="status">{t('app.savingCover')}</div>}
      <div className="modal-actions"><button className="secondary-button" onClick={closeFindCover}>{t('common.cancel')}</button></div>
    </div></div>}
    {waiting && <LauncherWaitDialog key={waiting.pendingId} wait={waiting} onClose={() => setWaiting(null)} onStarted={() => { const game = waiting.game; setWaiting(null); notice(t('app.launching', { title: game.title })); void refresh() }} />}
    {toast && <div className="toast">{toast}</div>}
    {updateNotice && <div className="update-notice" role="status">
      <CloudDownload size={16} />
      <span>{t('app.updateAvailable', { version: updateNotice.version ?? '' })}</span>
      <button type="button" className="primary-button" onClick={() => { setUpdateNotice(null); openSettings('updates') }}>{t('app.viewUpdate')}</button>
      <button type="button" className="update-notice-close" title={t('app.dismiss')} aria-label={t('app.dismissUpdate')} onClick={() => setUpdateNotice(null)}><X size={16} /></button>
    </div>}
    <BackloggdNotice status={backloggd.status} enabled={!setupOpen && !(settingsOpen && settingsPage === 'Accounts')} belowUpdate={!!updateNotice} onOpen={openBackloggd} />
    <div className="corner-notices">
      <SaveBackupNotices onOpenGame={id => { const game = games.find(item => item.id === id); if (game) openGame(game) }} />
      <UnlockNotices enabled={settings.achievementNotifications !== false} onOpenGame={id => { const game = games.find(item => item.id === id); if (game) openGame(game) }} />
      <UnknownGameNotice enabled={settings.tracking && settings.detectExternalLaunches && settings.suggestUnknownGames} scanning={scanBusy} say={notice} onAdded={result => setGames(result.games)} onScan={scan} />
    </div>
    <ApiKeysSheet open={sheet.open} focus={sheet.focus} keys={keys} onClose={closeSheet} />
  </div></KeysUiContext.Provider>
}

function CardBadge({ game, launchers }: { game: Game; launchers: CustomLauncher[] }) {
  const launcher = game.store === 'Custom' ? gameLauncher(game, launchers) : undefined
  return <span className="store-badge" title={launcher ? launcher.name : game.store}>{launcher ? <LauncherIcon launcher={launcher} /> : <StoreIcon store={game.store} />}</span>
}

function CardPoster({ game, index, children }: { game: Game; index: number; children: ReactNode }) {
  const { src, status } = useCover(game)
  return <div className={'poster cover-' + status} style={{ ...coverStyle(game, index), aspectRatio: '2 / 3' }}>
    <CoverLayer src={src} status={status} />
    <div className="poster-vignette" />
    <div className="poster-title-mark">{status !== 'loaded' && game.title.toUpperCase()}</div>
    {children}
  </div>
}

function NowPlaying({ game, entry, onOpen }: { game: Game; entry: RunningGame; onOpen: () => void }) {
  const now = useNow(true)
  const launching = entry.state === 'launching'
  const label = launching ? t('app.launchingTitle', { title: game.title }) : t('app.nowPlayingTitle', { title: game.title })
  return <button className="side-row now-playing" onClick={onOpen} title={label} aria-label={label}>
    <span className="np-dot"><span className="gp-live-dot" /></span>
    <span className="side-text">{game.title}</span>
    <span className="side-count">{launching ? t('app.launchingState') : formatClock(elapsedSeconds(entry.startedAt, now))}</span>
  </button>
}
