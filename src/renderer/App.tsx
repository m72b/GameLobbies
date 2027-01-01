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
import { applyLanguage, useLanguage } from './language'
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
const stores: StoreName[] = ['Steam', 'Epic Games', 'GOG', 'EA app', 'Battle.net', 'Xbox', 'PlayStation', 'Ubisoft', 'Emulator', 'itch.io', 'Amazon Games', 'Humble', 'Rockstar Games', 'Riot Games', 'HoYoPlay', 'Wargaming', 'IndieGala', 'Legacy Games', 'Big Fish Games', 'Game Jolt', 'Meta Quest', 'Google Play Games', 'Custom']

export default function App() {
  const [games, setGames] = useState<Game[]>([])
  const [storeTimes, setStoreTimes] = useState<Record<string, StoreTime>>({})
  const [settings, setSettings] = useState<Settings>(defaultSettings)
  useLanguage()
  useEffect(() => { if (settings !== defaultSettings) void applyLanguage(settings.language).catch(() => undefined) }, [settings])
  const [query, setQuery] = useState('')
  const [store, setStore] = useState('All Games')
  const [view, setView] = useState<View>('All Games')
  const [sortBy, setSortByState] = useState<SortBy>(storedSort)
  const setSortBy = (value: SortBy) => { setSortByState(value); rememberSort(value) }
  const [customOrder, setCustomOrder] = useState<string[]>(storedOrder)
  const [openId, setOpenId] = useState<string | null>(null)
  const [storageOpen, setStorageOpen] = useState(false)
  const [statsOpen, setStatsOpen] = useState(false)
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
      notice('Launching ' + game.title)
    } catch (error) {
      notice(error instanceof Error ? error.message : 'Could not launch game')
    }
  }
  const keys = useApiKeys(notice)
  const accounts = useAccounts(notice, () => void keys.reload())
  const backloggd = useBackloggd(notice)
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
    try { await window.lobby.setup.save({ skipped: true }) } catch (error) { notice(error instanceof Error ? error.message : 'Could not save') }
  }
  const openGame = (game: Game, from?: Element | null) => {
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
      notice('Game details saved')
    } catch (error) {
      notice(error instanceof Error ? error.message : 'Could not save game details')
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
      notice('Cover updated')
    } catch (error) {
      setSgdbApplying(false)
      notice(error instanceof Error ? error.message : 'Could not apply cover')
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
    notice('Games linked')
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
    if (action === 'Remove' && window.confirm('Remove ' + game.title + ' from your library?')) {
      let deleteBackups = false
      try {
        const saves = await window.lobby.saveBackups.get(game.id)
        deleteBackups = saves.snapshots.length > 0 && window.confirm(removeBackupsPrompt(game.title, saves.snapshots.length, formatBytes(saves.totalBytes)))
      } catch (error) {
        notice('Save backups could not be checked, so none were deleted: ' + (error instanceof Error ? error.message : 'unknown error'))
      }
      await window.lobby.library.remove(game.id)
      setOpenId(current => current === game.id ? null : current)
      await refresh()
      if (deleteBackups) {
        try { await window.lobby.saveBackups.deleteGame(game.id); notice('Removed ' + game.title + ' and its save backups') }
        catch (error) { notice(game.title + ' was removed, but its save backups were not deleted: ' + (error instanceof Error ? error.message : 'unknown error')) }
      }
    }
  }
  const scan = async () => {
    setScanBusy(true)
    try {
      const result = await window.lobby.library.scan()
      await refresh()
      notice(result.errors?.length ? 'Imported ' + (result.imported || 0) + ' records · ' + result.errors[0] : 'Library updated · ' + result.total + ' games')
    } catch (error) {
      notice(error instanceof Error ? error.message : 'Library scan failed')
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
      notice(added ? 'Added ' + added.title : 'Game added')
    } catch (error) {
      notice(error instanceof Error ? error.message : 'Could not add the game')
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
        notice(added ? 'Added ' + added.title + ' to ' + launcher.name : 'Game added')
      } catch (error) {
        notice(error instanceof Error ? error.message : 'Could not add the game')
      } finally {
        setAddBusy(false)
      }
      return
    }
    try {
      await window.lobby.library.add(String(data.get('title')), String(data.get('target')))
      setAdding(false)
      await refresh()
      notice('Game added')
    } catch (error) {
      notice(error instanceof Error ? error.message : 'Could not add the game')
    }
  }

  useEffect(() => {
    void refresh()
    const offLibrary = window.lobby.library.onChanged(() => { setLibraryVersion(value => value + 1); void refresh() })
    void window.lobby.tracking.status().then(setRunning).catch(() => {})
    const offTracking = window.lobby.tracking.onChanged(setRunning)
    const offSettings = window.lobby.settings.onChanged(setSettings)
    const offOpen = window.lobby.settings.onOpen(id => openSettingsRef.current(id))
    const offTrayHint = window.lobby.app.onTrayHint(() => notice('GameLobbies is still running in the tray. Use the tray icon to open or quit it.'))
    const offSgdb = window.lobby.steamGridDb.onFetched(summary => { if (summary.updated > 0) notice('SteamGridDB added ' + summary.updated + ' cover' + (summary.updated === 1 ? '' : 's')) })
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
        const dialogOpen = !!(menu || addMenu || adding || editingGame || sgdbGame || linkingGame || linkReview || launcherLinkId || collectionDialog || statusGameId || document.querySelector('.modal-scrim'))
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
          const delta = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowDown' ? colsRef.current : -colsRef.current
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
  }, [openId, menu, addMenu, adding, editingGame, sgdbGame, linkingGame, linkReview, launcherLinkId, collectionDialog, statusGameId, settingsOpen, statsOpen, achOpen, sheet.open])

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
    catch (error) { notice(error instanceof Error ? error.message : 'Settings could not be saved') }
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
  useEffect(() => { if (filterLauncherId(store) && !activeLauncher) setStore('All Games') }, [store, activeLauncher])
  useEffect(() => { if (filterCollectionId(store) && !activeCollection) setStore('All Games') }, [store, activeCollection])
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
    if (query.trim()) { notice('Clear the search to move games'); return false }
    if (sortBy !== 'custom' && customOrder.length > 0) { notice('Set Sort to Custom to move games'); return false }
    return true
  }
  const moveGame = (from: number, to: number) => {
    const next = placeInOrder(sortGames(games).map(game => game.id), ordered.map(game => game.id), from, to)
    try { window.localStorage.setItem(ORDER_KEY, JSON.stringify(next)) } catch { notice('Your order could not be saved') }
    setCustomOrder(next)
    if (sortBy !== 'custom') { setSortBy('custom'); notice('Your own order is saved under Sort: Custom') }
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
    { action: 'Play', label: 'Play' },
    { action: 'Edit metadata', label: 'Edit metadata' },
    { action: 'Set custom cover', label: 'Set custom cover' },
    { action: 'Find cover on SteamGridDB', label: 'Find cover on SteamGridDB' },
    { action: 'Link another game', label: 'Link another game' },
    ...(launchers.length > 0 ? [{ action: 'Link to launcher' as const, label: 'Link to launcher…' }] : []),
    { action: menu?.game.hidden ? 'Unhide' : 'Hide', label: menu?.game.hidden ? 'Unhide' : 'Hide' },
    { action: 'Status', label: 'Status…' },
    { action: 'Add to collection', label: 'Add to collection…' },
    { action: 'Open install folder', label: 'Open install folder' },
    { action: 'Remove', label: 'Remove' }
  ]

  const pageActions: GamePageActions = {
    back: closeGame,
    play: (game, route) => void launch(game, route),
    edit: beginEdit,
    setCover: game => void setCover(game).catch(error => notice(error instanceof Error ? error.message : 'Could not set cover')),
    findCover: game => void findCover(game),
    link: linkAnotherGame,
    toggleHidden: game => void menuAction(game.hidden ? 'Unhide' : 'Hide', game),
    toggleFavorite: game => void window.lobby.library.save({ ...withoutRoutes(game), favorite: !game.favorite }).then(setGames).catch(error => notice(error instanceof Error ? error.message : 'Could not update favorite')),
    openFolder: game => void window.lobby.library.chooseInstallFolder(game.id).catch(error => notice(error instanceof Error ? error.message : 'Could not open install folder')),
    remove: game => void menuAction('Remove', game),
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
      notice(split ? 'Unlinked: ' + split.title + ' is its own game again' : 'Unlinked')
    }
  }

  return <KeysUiContext.Provider value={{ keys, openSheet, openTab: () => openSettings('api-keys') }}><div className={'app-shell' + (collapsed ? ' side-compact' : '')}>
    <div className="window-controls">
      <button className="title-action" onClick={() => window.lobby.window.minimize()} aria-label="Minimize"><Minus size={16} strokeWidth={1.5} /></button>
      <button className="title-action" onClick={() => window.lobby.window.toggleMaximize()} aria-label="Maximize"><Square size={16} strokeWidth={1.5} /></button>
      <button className="title-action close" onClick={() => window.lobby.window.close()} aria-label="Close"><X size={16} strokeWidth={1.5} /></button>
    </div>
    <aside className={'sidebar' + (collapsed ? ' compact' : '')} onClickCapture={() => { if (setupOpen) setSetupOpen(false) }}>
      <div className="side-head" data-tauri-drag-region="deep">
        {!collapsed && <>
          <div className="side-brand"><span>GameLobbies</span></div>
          <button className="side-toggle" onClick={() => setManualCollapsed(true)} title="Collapse sidebar" aria-label="Collapse sidebar" aria-expanded><PanelLeftClose size={16} strokeWidth={1.5} /></button>
        </>}
        {collapsed && (narrow
          ? <GlMark size={24} className="gl-mark" />
          : <button className="side-mark-toggle" onClick={() => setManualCollapsed(false)} title="Expand sidebar" aria-label="Expand sidebar" aria-expanded={false}><GlMark size={24} className="gl-mark" /></button>)}
      </div>
      <button className="side-row side-search" onClick={() => searchRef.current?.focus()} title="Search (Ctrl+K)"><Search size={16} strokeWidth={1.5} /><span className="side-text">Search</span><kbd>Ctrl K</kbd></button>
      <div className="side-scroll">
      <div className="side-label">Library</div>
      <div className="side-list">
        <button className={'side-row' + (libActive && view === 'All Games' && store === 'All Games' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('All Games'); setStore('All Games') }} title="All games"><Library size={16} strokeWidth={1.5} /><span className="side-text">All games</span><span className="side-count">{counts.all}</span></button>
        <button className={'side-row' + (libActive && view === 'Favorites' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('Favorites') }} title="Favorites"><Heart size={16} strokeWidth={1.5} /><span className="side-text">Favorites</span><span className="side-count">{counts.favorites}</span></button>
        <button className={'side-row' + (statsOpen ? ' active' : '')} onClick={() => statsOpen ? closeStats() : openStats()} title="Statistics"><BarChart3 size={16} strokeWidth={1.5} /><span className="side-text">Statistics</span></button>
        <button className={'side-row' + (achOpen ? ' active' : '')} onClick={() => achOpen ? closeAch() : openAch()} title="Achievements"><Trophy size={16} strokeWidth={1.5} /><span className="side-text">Achievements</span></button>
        <button className={'side-row' + (libActive && view === 'Hidden' ? ' active' : '')} onClick={() => { setStorageOpen(false); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setView('Hidden') }} title="Hidden games"><EyeOff size={16} strokeWidth={1.5} /><span className="side-text">Hidden</span><span className="side-count">{counts.hidden}</span></button>
        <button className={'side-row' + (storageOpen ? ' active' : '')} onClick={() => { setOpenId(null); setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(!storageOpen) }} title="Storage"><HardDrive size={16} strokeWidth={1.5} /><span className="side-text">Storage</span></button>
        <button className={'side-row' + (historyOpen ? ' active' : '')} onClick={() => setHistoryOpen(true)} title="Play history (all games)"><History size={16} strokeWidth={1.5} /><span className="side-text">Play history</span></button>
      </div>
      {sideStatuses.length > 0 && <><div className="side-label">Status</div>
      <div className="side-list">{sideStatuses.map(({ status, count }) => {
        const filter = statusFilter(status)
        const Icon = STATUS_ICONS[status]
        return <button key={status} className={'side-row' + (libActive && store === filter ? ' active' : '')} title={STATUS_NAMES[status]} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><Icon size={16} strokeWidth={1.5} /><span className="side-text">{STATUS_NAMES[status]}</span><span className="side-count">{count}</span></button>
      })}</div></>}
      <div className="side-label">Collections</div>
      <div className="side-list">{collections.list.map(item => {
        const filter = collectionFilter(item.id)
        return <button key={item.id} className={'side-row coll-side' + (libActive && store === filter ? ' active' : '')} title={item.name} aria-label={item.name} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><span className="coll-mark" aria-hidden="true">{collectionInitial(item.name)}</span><span className="side-text">{item.name}</span><span className="side-count">{countShown(item, shownIds)}</span></button>
      })}<button className="side-row" title="New collection" onClick={() => setCollectionDialog({ game: null })}><Plus size={16} strokeWidth={1.5} /><span className="side-text">New collection</span></button></div>
      <div className="side-label">Stores</div>
      <div className="side-list">{railStores.map(item =>
        <button key={item} className={'side-row' + (libActive && store === item ? ' active' : '')} title={item} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === item ? 'All Games' : item); setView('All Games') }}><StoreIcon store={item} size={16} /><span className="side-text">{item}</span><span className="side-count">{counts.per(item)}</span></button>
      )}{launchers.map(item => {
        const filter = launcherFilter(item.id)
        return <button key={filter} className={'side-row' + (libActive && store === filter ? ' active' : '')} title={item.name} aria-label={item.name} onClick={() => { setSettingsOpen(false); setStatsOpen(false); setAchOpen(false); setStorageOpen(false); setStore(libActive && store === filter ? 'All Games' : filter); setView('All Games') }}><LauncherIcon launcher={item} size={16} /><span className="side-text">{item.name}</span><span className="side-count">{counts.per(filter)}</span></button>
      })}<button className="side-row" title="Add source" onClick={() => openSettings()}><Plus size={16} strokeWidth={1.5} /><span className="side-text">Add source</span></button></div>
      </div>
      <div className="side-bottom">
        {nowPlaying && !(pageOpen && openId === nowPlaying.game.id) && <NowPlaying game={nowPlaying.game} entry={nowPlaying.item} onOpen={() => openGame(nowPlaying.game)} />}
        <button className="side-row" title="Export library" onClick={() => void window.lobby.backup.export()}><CloudDownload size={16} strokeWidth={1.5} /><span className="side-text">Export library</span></button>
        <button className={'side-row' + (settingsOpen ? ' active' : '')} title="Settings (Ctrl+,)" onClick={() => openSettings()}><SettingsGear size={16} strokeWidth={1.5} /><span className="side-text">Settings</span><kbd>Ctrl ,</kbd></button>
        <button className="side-row" title="Quit" onClick={() => window.lobby.app.quit()}><X size={16} strokeWidth={1.5} /><span className="side-text">Quit</span></button>
      </div>
    </aside>
    <main ref={mainRef} className={'main' + (pageOpen ? ' page-open' : '') + (settingsOpen || setupOpen ? ' settings-open' : '') + ((statsOpen || achOpen) && !pageOpen && !settingsOpen ? ' stats-open' : '')}>
      {setupOpen && setupInfo && <SetupView info={setupInfo} accounts={accounts} keys={keys} say={notice} onDone={closeSetup} />}
      {!setupOpen && settingsOpen && <SettingsView settings={settings} onSettings={setSettings} collections={collections} say={notice} keys={keys} accounts={accounts} backloggd={backloggd} onRunSetup={() => void openSetup()} page={settingsPage} onPage={setSettingsPage} anchor={settingsAnchor} onAnchorDone={() => setSettingsAnchor(undefined)} onClose={closeSettings} />}
      {!setupOpen && pageOpen && openGameData && <GamePage origin={zoomRef.current} collections={collections.list} game={openGameData} index={Math.max(0, games.findIndex(game => game.id === openGameData.id))} settings={settings} launchers={launchers} running={runningById.get(openGameData.id)} libraryVersion={libraryVersion} actions={pageActions} backloggdConnected={backloggd.status?.state === 'connected' || backloggd.status?.state === 'needsYou'} onBackloggdAdded={(next, days) => { backloggd.apply(next); notice(pastAddedText(days)) }} />}
      {!setupOpen && !pageOpen && !settingsOpen && statsOpen && <StatsView say={notice} onClose={closeStats} onOpenGame={id => { const game = games.find(item => item.id === id); if (game) openGame(game) }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && achOpen && <AchievementsDashboardView onClose={closeAch} onOpenGame={id => { const game = games.find(item => item.id === id); if (game) openGame(game) }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && !achOpen && storageOpen && <StorageView notice={notice} onClose={() => setStorageOpen(false)} onOpen={id => { const game = games.find(item => item.id === id); if (game) { setStorageOpen(false); openGame(game) } }} />}
      {!setupOpen && !pageOpen && !settingsOpen && !statsOpen && !achOpen && !storageOpen && <>
      <div className="toolbar" data-tauri-drag-region="deep">
        <h1><span className="title-text">{view === 'All Games' ? (store === 'All Games' ? 'All games' : activeLauncher ? activeLauncher.name : activeCollection ? activeCollection.name : activeStatus ? STATUS_NAMES[activeStatus] : store) : view}</span><span className="title-count">{filtered.length}</span></h1>
        <div className="toolbar-actions">
          <label className="searchbox"><Search size={16} strokeWidth={1.5} /><input ref={searchRef} value={query} onChange={event => setQuery(event.target.value)} placeholder="Search" /><kbd>Ctrl K</kbd></label>
          <button className="icon-button" title="Scan libraries" aria-label="Scan libraries" onClick={() => void scan()} disabled={scanBusy}><CloudDownload size={16} strokeWidth={1.5} className={scanBusy ? 'spin' : ''} /></button>
          <div className="add-wrap">
            <button className="primary-button" aria-haspopup="menu" aria-expanded={addMenu} onClick={() => setAddMenu(open => !open)}><Plus size={16} strokeWidth={1.5} /> Add game <ChevronDown size={16} strokeWidth={1.5} /></button>
            {addMenu && <>
              <div className="menu-dismiss gp-dismiss" onMouseDown={() => setAddMenu(false)} />
              <div className="context-menu add-menu" role="menu">
                <button role="menuitem" onClick={() => { setAddMenu(false); openAdd(activeLauncher?.id) }}>{activeLauncher ? 'Add game to ' + activeLauncher.name + '…' : 'Store link or launcher…'}</button>
                <button role="menuitem" disabled={localBusy} title="Pick a PC game (.exe, .lnk, .url) or a ROM file" onClick={() => { setAddMenu(false); void addLocalGame() }}>Add local game…</button>
              </div>
            </>}
          </div>
        </div>
      </div>
      {setupInfo?.banner && <div className="setup-banner" role="status">
        <CircleUserRound size={16} aria-hidden="true" />
        <span><b>Add store accounts</b> · Sign in to Steam to also list the games you own but haven't installed. Installed games are found without an account.</span>
        <button type="button" className="primary-button" onClick={() => void openSetup()}>Set up</button>
        <button type="button" className="update-notice-close" title="Dismiss" aria-label="Dismiss the store accounts banner" onClick={() => void dismissSetupBanner()}><X size={16} /></button>
      </div>}
      <DuplicatesBanner duplicates={duplicates} launchers={launchers} onReview={() => setDuplicatesOpen(true)} />
      <div className="library-meta">
        <label className="sort-control">Sort<select value={sortBy} onChange={event => setSortBy(event.target.value as SortBy)}><option value="title">Title</option><option value="lastPlayed">Last played</option><option value="playtime">Playtime</option><option value="library">Library</option><option value="custom">Custom</option></select></label>
        <span className="meta-spacer" />
        <div className="segmented" role="group" aria-label="Installed filter"><button className={onlyInstalled ? 'active' : ''} aria-pressed={onlyInstalled} onClick={() => void setInstalledFilter(true)}>Installed</button><button className={!onlyInstalled ? 'active' : ''} aria-pressed={!onlyInstalled} onClick={() => void setInstalledFilter(false)}>All</button></div>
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
                  {runningById.has(game.id) && <span className={'run-badge ' + runningById.get(game.id)!.state}><span className="gp-live-dot" />{runningById.get(game.id)!.state === 'launching' ? 'Launching' : 'Playing'}</span>}
                  {settings.showBadges && <CardBadge game={game} launchers={launchers} />}
                  <button className="play-overlay" onClick={event => { event.stopPropagation(); void launch(game) }}><Play size={16} fill="currentColor" strokeWidth={1.5} /> Play</button>
                  <button className="card-more" aria-label="Game actions" onClick={event => { event.stopPropagation(); setMenu({ x: event.clientX, y: event.clientY, game }) }}><MoreHorizontal size={16} strokeWidth={1.5} /></button>
                </CardPoster>
                <div className="card-title">{game.title}</div>
                <div className="card-subtitle">{storeName(game)}{effectiveSeconds(game, storeTimes) >= 60 && <> · <span className="card-hours">{Math.floor(effectiveSeconds(game, storeTimes) / 3600)} h</span></>}</div>
              </article>)}
            </div>
          })}
        </div>
        {!swapping && !filtered.length && onlyInstalled && !query && games.some(game => (view === 'Hidden' ? game.hidden : !game.hidden) && inSource(game) && (view !== 'Favorites' || game.favorite)) ? <div className="empty"><Gamepad2 size={30} /><h3>No installed games here</h3><p>Uninstalled games are hidden. Show all to see games you own but haven't installed.</p><button className="primary-button" onClick={() => void setInstalledFilter(false)}>Show all games</button></div> : !swapping && !filtered.length && <div className="empty"><Gamepad2 size={30} /><h3>{query ? 'No matching games' : view === 'Hidden' ? 'No hidden games' : activeCollection || activeStatus ? 'No games here yet' : 'Your library is empty'}</h3><p>{view === 'Hidden' ? 'Games you hide will appear here' : activeCollection ? 'Open the menu of a game and choose Add to collection…' : activeStatus ? 'Open the menu of a game and choose Status…' : 'Scan your stores or add a game manually'}</p>{!activeCollection && !activeStatus && <button className="primary-button" onClick={() => void scan()}><CloudDownload size={16} /> Scan libraries</button>}</div>}
      </section>
      </>}
    </main>
    {menu && <><div className="menu-dismiss" onMouseDown={() => setMenu(null)} /><div className="context-menu" style={{ left: Math.min(menu.x, window.innerWidth - 230), top: Math.min(menu.y, window.innerHeight - 400) }}>
      {menuOptions.map(option => <button key={option.action} disabled={option.disabled} className={(option.action === 'Remove' ? 'danger ' : '') + (option.disabled ? 'menu-item-disabled' : '')} onClick={() => { if (!option.disabled) void menuAction(option.action, menu.game) }}>{option.label}</button>)}
    </div></>}
    {statusGame && <StatusDialog game={statusGame} libraryVersion={libraryVersion} onClose={() => setStatusGameId(null)} />}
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
          <div className="modal-head"><h2>{launcher ? 'Add game to ' + launcher.name : 'Add a game'}</h2><button type="button" aria-label="Close" onClick={() => setAdding(false)}><X size={16} /></button></div>
          {launchers.length > 0 && <label>Launch with<select value={addSource} onChange={event => { setAddSource(event.target.value); setAddIdentifier('') }}>
            <option value="">A store link</option>
            {launchers.map(item => <option key={item.id} value={item.id}>{item.name}</option>)}
          </select></label>}
          {kinds.length > 1 && <div className="field-label">This game uses
            <div className="chip-group" role="radiogroup" aria-label="What this game uses">
              {kinds.map(item => <button key={item} type="button" role="radio" aria-checked={kind === item} className={'chip ' + (kind === item ? 'active' : '')} onClick={() => { setAddKind(item); setAddIdentifier('') }}>{kindLabel(item)}</button>)}
            </div></div>}
          <label>Title<input required={!launcher || kind === 'identifier'} name="title" placeholder={launcher && kind !== 'identifier' ? 'Optional: the ' + kind + ' name is used' : 'Game title'} autoFocus /></label>
          {!launcher && <>
            <label>Store link<input required name="target" placeholder="steam://run/123" /></label>
            <p className="muted-text">For a program, shortcut or ROM file on this PC, use Add game → Add local game</p>
          </>}
          {launcher && kind === 'identifier' && <>
            <label>Identifier<input required value={addIdentifier} onChange={event => setAddIdentifier(event.target.value)} placeholder="The game’s id in this launcher" spellCheck={false} aria-invalid={!!identifierError} /></label>
            {identifierError ? <div className="form-error" role="alert">{identifierError}</div> : <p className="muted-text">Passed to {launcher.name} as one argument, exactly as typed. Up to 200 letters, digits, spaces and . _ : @ # ( ) ' + , ! - characters; it can’t start with “-” or “@”, or like a drive (“C:”).</p>}
          </>}
          {launcher && labelOnly && <p className="muted-text">Choose the game’s file next: a program (.exe), a shortcut or a ROM. It runs directly, the same way as Add local game, and shows {launcher.name} as where it is played from. To add many games at once, give {launcher.name} a games folder in Settings → Custom launchers.</p>}
          {launcher && !labelOnly && kind !== 'identifier' && <p className="muted-text">Choose the game’s {kind} next. It is passed to {launcher.name} as one argument.</p>}
          <div className="modal-actions"><button type="button" className="secondary-button" onClick={() => setAdding(false)}>Cancel</button><button className="primary-button" disabled={addBusy || !!identifierError}>{launcher && kind !== 'identifier' ? 'Choose ' + kind + '…' : 'Add game'}</button></div>
        </>
      })()}
    </form></div>}
    {editingGame && <div className="modal-scrim"><form className="modal edit-modal" onSubmit={saveEdit}>
      <div className="modal-head"><h2>Edit metadata</h2><button type="button" aria-label="Close" onClick={() => setEditingGame(null)}><X size={16} /></button></div>
      <label>Title<input required value={editTitle} onChange={event => setEditTitle(event.target.value)} autoFocus /></label>
      <label>Genre<input value={editGenre} onChange={event => setEditGenre(event.target.value)} placeholder="Optional" /></label>
      <label className="toggle-row"><span>Favorite</span><input type="checkbox" checked={editFavorite} onChange={event => setEditFavorite(event.target.checked)} /></label>
      <div className="modal-actions"><button type="button" className="secondary-button" onClick={() => setEditingGame(null)}>Cancel</button><button className="primary-button">Save changes</button></div>
    </form></div>}
    {linkingGame && !linkReview && <div className="modal-scrim"><div className="modal link-modal">
      <div className="modal-head"><h2>Link games</h2><button type="button" aria-label="Close" onClick={() => setLinkingGame(null)}><X size={16} /></button></div>
      <p>Choose the other entries of <b>{linkingGame.title}</b> (other stores, editions or versions, even from the same store). Next you review what is combined and pick the title, cover and other details. Each entry becomes a route under “Play from”.</p>
      <label>Find a game<input value={linkQuery} onChange={event => setLinkQuery(event.target.value)} placeholder="Search" autoFocus /></label>
      <div className="link-game-list">
        {games.filter(game => game.id !== linkingGame.id && (!linkQuery.trim() || game.title.toLocaleLowerCase().includes(linkQuery.trim().toLocaleLowerCase()))).slice(0, 100).map(game =>
          <button className={'link-game-row' + (linkPicked.includes(game.id) ? ' picked' : '')} key={game.id} aria-pressed={linkPicked.includes(game.id)} onClick={() => toggleLinkPick(game.id)}><span><b>{game.title}</b><small>{storeName(game)} · {game.routes.length} launch source{game.routes.length === 1 ? '' : 's'}</small></span><span>{linkPicked.includes(game.id) ? 'Selected' : 'Select'}</span></button>
        )}
        {games.filter(game => game.id !== linkingGame.id && (!linkQuery.trim() || game.title.toLocaleLowerCase().includes(linkQuery.trim().toLocaleLowerCase()))).length === 0 && <div className="empty-inline">No other matching games</div>}
      </div>
      <div className="modal-actions"><button className="secondary-button" onClick={() => setLinkingGame(null)}>Cancel</button><button className="primary-button" disabled={linkPicked.length === 0} onClick={() => setLinkReview([linkingGame.id, ...linkPicked])}>Review link{linkPicked.length > 1 ? ' (' + (linkPicked.length + 1) + ' games)' : ''}…</button></div>
    </div></div>}
    {launcherLinkGame && <LinkLauncherDialog game={launcherLinkGame} launchers={launchers} onGames={setGames} onClose={() => setLauncherLinkId(null)} />}
    {linkReview && <LinkReview gameIds={linkReview} onClose={() => setLinkReview(null)} onLinked={linked} />}
    {duplicatesOpen && <DuplicatesDialog duplicates={duplicates} launchers={launchers} seconds={playedSeconds} onGames={setGames} onClose={() => setDuplicatesOpen(false)} say={notice} />}
    {sgdbGame && <div className="modal-scrim"><div className="modal sgdb-modal" role="dialog" aria-label={'Find cover for ' + sgdbGame.title}>
      <div className="modal-head"><h2>{sgdbGame.title}</h2><button type="button" aria-label="Close" onClick={closeFindCover}><X size={16} /></button></div>
      {sgdbPages.state === 'loading' && <div className="empty-inline">Searching SteamGridDB…</div>}
      {sgdbPages.state === 'nokey' && <div className="empty-inline">Add a free SteamGridDB API key to search for covers.<br /><button className="secondary-button" onClick={() => openSheet('steamgriddb')}>Add API key</button></div>}
      {sgdbPages.state === 'error' && <div className="empty-inline">{sgdbPages.error}</div>}
      {sgdbPages.state === 'ready' && sgdbCovers.length === 0 && !sgdbPages.hasMore && <div className="empty-inline">No covers found on SteamGridDB for this game</div>}
      {sgdbPages.state === 'ready' && sgdbCovers.length > 0 && <CoverTiles covers={sgdbCovers} animated={settings.steamGridDbAnimated} applying={sgdbApplying} onApply={cover => void applySgdbCover(cover)} />}
      {sgdbPages.state === 'ready' && (sgdbCovers.length > 0 || sgdbPages.hasMore) && <LoadMore shown={sgdbCovers.length} hasMore={sgdbPages.hasMore} loading={sgdbPages.loadingMore} onMore={() => void sgdbPages.loadMore()} noun="cover" />}
      {sgdbPages.state === 'ready' && sgdbPages.error && <div className="empty-inline">{sgdbPages.error}</div>}
      {sgdbApplying && <div className="sgdb-applying" role="status">Saving cover…</div>}
      <div className="modal-actions"><button className="secondary-button" onClick={closeFindCover}>Cancel</button></div>
    </div></div>}
    {waiting && <LauncherWaitDialog key={waiting.pendingId} wait={waiting} onClose={() => setWaiting(null)} onStarted={() => { const game = waiting.game; setWaiting(null); notice('Launching ' + game.title); void refresh() }} />}
    {toast && <div className="toast">{toast}</div>}
    {updateNotice && <div className="update-notice" role="status">
      <CloudDownload size={16} />
      <span>GameLobbies {updateNotice.version} is available</span>
      <button type="button" className="primary-button" onClick={() => { setUpdateNotice(null); openSettings('updates') }}>View update</button>
      <button type="button" className="update-notice-close" title="Dismiss" aria-label="Dismiss update notice" onClick={() => setUpdateNotice(null)}><X size={16} /></button>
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
  const label = (launching ? 'Launching: ' : 'Now playing: ') + game.title
  return <button className="side-row now-playing" onClick={onOpen} title={label} aria-label={label}>
    <span className="np-dot"><span className="gp-live-dot" /></span>
    <span className="side-text">{game.title}</span>
    <span className="side-count">{launching ? 'Launching' : formatClock(elapsedSeconds(entry.startedAt, now))}</span>
  </button>
}
