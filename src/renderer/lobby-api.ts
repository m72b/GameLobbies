// Bridges the renderer's `window.lobby` API to the Rust backend's Tauri commands.
// Replaces the Electron preload script; the API shape is unchanged.
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { translateFields } from '../shared/message-fields'
import { translateMessage } from '../shared/messages'
import type { AccountStatus, ArtChangedEvent, BackloggdStatus, StorageProgress, IgdbBulkProgress, IgdbMetadataEvent, LobbyAPI, LocalScanProgress, LocalScanSummary, RetroStatus, RunningGame, SaveBackupNotice, SaveJob, Settings, SettingsSection, SteamGridDbFetchSummary, UnknownGame, UnlockNotice, UpdateProgress, WatchStatus } from '../shared/types'

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return translateFields(await invoke<T>(command, args))
  } catch (error) {
    throw error instanceof Error ? error : new Error(translateMessage(String(error)))
  }
}

function subscribe<T>(event: string, callback: (payload: T) => void): () => void {
  let disposed = false
  let unlisten: (() => void) | undefined
  void listen<T>(event, message => callback(translateFields(message.payload))).then(off => {
    if (disposed) off()
    else unlisten = off
  })
  return () => {
    disposed = true
    unlisten?.()
  }
}

const api: LobbyAPI = {
  window: {
    minimize: () => call('window_minimize'),
    toggleMaximize: () => call('window_toggle_maximize'),
    setFullscreen: on => call('window_set_fullscreen', { on }),
    close: () => call('window_close'),
    isMaximized: () => call('window_is_maximized')
  },
  library: {
    list: () => call('library_list'),
    scan: () => call('library_scan'),
    launch: (id, route) => call('library_launch', { id, route }),
    continueLaunch: (id, pendingId) => call('library_launch_continue', { id, pendingId }),
    cancelLaunch: pendingId => call('library_launch_cancel', { pendingId }),
    pendingLaunch: pendingId => call('library_launch_pending', { pendingId }),
    save: game => call('library_save', { game }),
    remove: (id, block) => call('library_remove', { id, block: block ?? false }),
    linkPreview: (gameIds, title) => call('library_link_preview', { gameIds, title: title ?? null }),
    link: (gameIds, choices, reviewId) => call('library_link', { gameIds, choices, reviewId: reviewId ?? null }),
    unlinkPreview: (gameId, route) => call('library_unlink_preview', { gameId, route }),
    unlink: (gameId, route) => call('library_unlink', { gameId, route }),
    renameRoute: (gameId, route, name) => call('library_route_rename', { gameId, route, name }),
    shortcuts: (gameId, route, action, options) => call('library_shortcuts', { gameId, route, action, name: options?.name ?? null, suggestion: options?.suggestion ?? null }),
    setRouteArgs: (gameId, route, args) => call('library_route_args', { gameId, route, args }),
    routeArgsPending: (gameId, route) => call('library_route_args_pending', { gameId, route }),
    routeArgsCheck: (gameId, route, args) => call('library_route_args_check', { gameId, route, args }),
    resetPlaytime: () => call('library_reset_playtime'),
    setCover: (id, dataUrl) => call('library_set_cover', { id, dataUrl }),
    chooseCover: id => call('library_choose_cover', { id }),
    chooseInstallFolder: id => call('library_open_install_folder', { id }),
    add: (title, target) => call('library_add', { title, target }),
    stores: () => call('library_stores'),
    onChanged: callback => subscribe('library:changed', () => callback()),
    setEmulator: (gameId, routeIndex, emulatorId) => call('library_set_emulator', { gameId, routeIndex, emulatorId }),
    addLocalGame: () => call('library_add_local_game')
  },
  settings: {
    get: () => call('settings_get'),
    save: settings => call('settings_save', { settings }),
    onChanged: callback => subscribe<Settings>('settings:changed', callback),
    open: section => call('settings_open', { section: section ?? null }),
    onOpen: callback => subscribe<SettingsSection | null>('settings:open', callback)
  },
  appearance: {
    chooseWallpaper: () => call('appearance_choose_wallpaper'),
    removeWallpaper: () => call('appearance_remove_wallpaper'),
    chooseLogo: () => call('appearance_choose_logo'),
    removeLogo: () => call('appearance_remove_logo')
  },
  theme: {
    load: url => call('theme_load', { url }),
    reset: () => call('theme_reset'),
    repoList: indexUrl => call('theme_repo_list', { indexUrl }),
    repoApply: (indexUrl, file) => call('theme_repo_apply', { indexUrl: indexUrl ?? '', file })
  },
  emulators: {
    list: () => call('emulators_list'),
    save: profile => call('emulators_save', { profile }),
    remove: id => call('emulators_remove', { id }),
    scan: () => call('emulators_scan'),
    catalog: () => call('emulators_catalog'),
    ignored: () => call('emulators_ignored'),
    unignore: path => call('emulators_unignore', { path }),
    browseExecutable: () => call('emulators_browse_executable')
  },
  launchers: {
    list: () => call('launchers_list'),
    save: launcher => call('launchers_save', { launcher }),
    remove: (id, mode) => call('launchers_remove', { id, mode }),
    browseExecutable: startMode => call('launchers_browse_executable', { startMode }),
    browseFolder: () => call('launchers_browse_folder'),
    chooseIcon: () => call('launchers_choose_icon'),
    addGame: (launcherId, title, identifier, kind) => call('launchers_add_game', { launcherId, title, identifier, kind: kind ?? null }),
    browseGamesFolder: launcherId => call('launchers_browse_games_folder', { launcherId }),
    addFolder: (launcherId, path) => call('launchers_add_folder', { launcherId, path }),
    assignments: gameId => call('launchers_assignments', { gameId }),
    assign: (gameId, launcherId, routeIndex, kind, options) => call('launchers_assign', { gameId, launcherId, routeIndex: routeIndex ?? null, kind: kind ?? null, options: options?.trim() ? options : null }),
    link: (gameId, launcherId) => call('launchers_link', { gameId, launcherId }),
    assignCheck: (gameId, launcherId, routeIndex, kind, options) => call('launchers_assign_check', { gameId, launcherId, routeIndex: routeIndex ?? null, kind: kind ?? null, options }),
    unassign: (gameId, launcherId) => call('launchers_unassign', { gameId, launcherId }),
    onChanged: callback => subscribe('launchers:changed', () => callback())
  },
  roots: {
    list: () => call('roots_list'),
    add: (kind, path) => call('roots_add', { kind, path }),
    browse: kind => call('roots_browse', { kind }),
    setEnabled: (id, enabled) => call('roots_set_enabled', { id, enabled }),
    remove: (id, mode) => call('roots_remove', { id, mode: mode ?? null }),
    rescan: (id, options) => call('roots_rescan', { id: id ?? null, full: options?.full ?? false }),
    onProgress: callback => subscribe<LocalScanProgress>('library-scan:progress', callback),
    onFinished: callback => subscribe<LocalScanSummary>('library-scan:finished', callback),
    watchStatus: () => call('roots_watch_status'),
    onWatchChanged: callback => subscribe<WatchStatus>('rom-watch:changed', callback)
  },
  review: {
    list: includeResolved => call('review_list', { includeResolved: includeResolved ?? false }),
    resolve: (id, resolution) => call('review_resolve', { id, resolution }),
    ignored: () => call('review_ignored'),
    unignore: path => call('review_unignore', { path }),
    onChanged: callback => subscribe('review:changed', () => callback())
  },
  health: {
    check: () => call('health_check'),
    useFound: (id, index) => call('health_use_found', { id, index }),
    locate: id => call('health_locate', { id }),
    removeRoute: (id, confirmed) => call('health_remove_route', { id, confirmed }),
    dismiss: id => call('health_dismiss', { id }),
    mergeRoutes: id => call('health_merge_routes', { id })
  },
  backup: {
    export: () => call('backup_export'),
    import: () => call('backup_import')
  },
  reviewText: {
    get: gameId => call('review_text_get', { gameId }),
    save: (gameId, text, spoilers) => call('review_text_save', { gameId, text, spoilers: spoilers ?? null })
  },
  beatTimes: {
    get: gameId => call('beat_times_get', { gameId }),
    save: (gameId, times) => call('beat_times_save', { gameId, times })
  },
  blocked: {
    list: () => call('blocked_games_list'),
    allow: (store, storeId) => call('blocked_games_allow', { store, storeId }),
    onChanged: callback => subscribe('blocked:changed', () => callback())
  },
  backlog: {
    list: () => call('backlog_list'),
    get: gameId => call('backlog_get', { gameId }),
    finishInfo: gameId => call('backlog_finish_info', { gameId }),
    setStatus: (gameId, status) => call('backlog_set_status', { gameId, status }),
    finish: (gameId, completion) => call('backlog_finish', { gameId, completion }),
    saveCompletion: (gameId, id, completion) => call('backlog_save_completion', { gameId, id, completion }),
    deleteCompletion: (gameId, id) => call('backlog_delete_completion', { gameId, id }),
    onChanged: callback => subscribe<{ gameId: string }>('backlog:changed', callback)
  },
  collections: {
    list: () => call('collections_list'),
    create: name => call('collections_create', { name }),
    rename: (id, name) => call('collections_rename', { id, name }),
    remove: id => call('collections_delete', { id }),
    setForGame: (gameId, collectionIds) => call('collections_set_for_game', { gameId, collectionIds })
  },
  saveBackups: {
    get: gameId => call('save_backups_get', { gameId }),
    detect: gameId => call('save_backups_detect', { gameId }),
    search: () => call('save_backups_search'),
    browseFolder: gameId => call('save_backups_browse_folder', { gameId }),
    useCandidate: (gameId, candidateId) => call('save_backups_use_candidate', { gameId, candidateId }),
    setMapping: (gameId, mapping) => call('save_backups_set_mapping', { gameId, mapping }),
    removeMapping: (gameId, mappingId) => call('save_backups_remove_mapping', { gameId, mappingId }),
    setOverride: (gameId, override) => call('save_backups_set_override', { gameId, value: override }),
    create: (gameId, mappingId) => call('save_backups_create', { gameId, mappingId: mappingId ?? null }),
    files: snapshotId => call('save_backups_files', { snapshotId }),
    previewRestore: (snapshotId, mappingId, folders) => call('save_backups_preview_restore', { snapshotId, mappingId, folders }),
    restore: (snapshotId, mappingId, confirmation) => call('save_backups_restore', { snapshotId, mappingId, confirmation }),
    recover: (id, action) => call('save_backups_recover', { id, action }),
    update: (snapshotId, label, pinned) => call('save_backups_update', { snapshotId, label, pinned }),
    delete: snapshotIds => call('save_backups_delete', { snapshotIds }),
    deleteGame: gameId => call('save_backups_delete_game', { gameId }),
    export: snapshotId => call('save_backups_export', { snapshotId }),
    import: gameId => call('save_backups_import', { gameId }),
    cancel: jobId => call('save_backups_cancel', { jobId }),
    overview: () => call('save_backups_overview'),
    setSettings: settings => call('save_backups_set_settings', { settings }),
    moveStorage: () => call('save_backups_move_storage'),
    removeOldStorage: () => call('save_backups_remove_old_storage'),
    openFolder: () => call('save_backups_open_folder'),
    onChanged: callback => subscribe<{ gameId?: string }>('save-backups:changed', callback),
    onProgress: callback => subscribe<SaveJob>('save-backups:progress', callback),
    onNotice: callback => subscribe<SaveBackupNotice>('save-backups:notice', callback)
  },
  steamGridDb: {
    status: () => call('steamgriddb_status'),
    saveKey: key => call('steamgriddb_save_key', { key }),
    testKey: () => call('steamgriddb_test_key'),
    search: (gameId, page) => call('steamgriddb_search', { gameId, page: page ?? 0 }),
    searchHeroes: (gameId, page) => call('steamgriddb_search_heroes', { gameId, page: page ?? 0 }),
    searchLogos: (gameId, page) => call('steamgriddb_search_logos', { gameId, page: page ?? 0 }),
    apply: (gameId, url) => call('steamgriddb_apply', { gameId, url }),
    fetchMissing: () => call('steamgriddb_fetch_missing'),
    onFetched: callback => subscribe<SteamGridDbFetchSummary>('steamgriddb:fetched', callback)
  },
  steamOwned: {
    status: () => call('steam_owned_status'),
    save: (key, steamId) => call('steam_owned_save', { key, steamId }),
    remove: () => call('steam_owned_remove')
  },
  accounts: {
    status: () => call('accounts_status'),
    signIn: store => call('accounts_sign_in', { store }),
    cancelSignIn: () => call('accounts_cancel_sign_in'),
    signOut: store => call('accounts_sign_out', { store }),
    setMode: (store, mode) => call('accounts_set_mode', { store, mode }),
    sync: store => call('accounts_sync', { store }),
    submitCode: (store, code) => call('accounts_submit_code', { store, code }),
    onChanged: callback => subscribe<AccountStatus[]>('accounts:changed', callback)
  },
  backloggd: {
    status: () => call('backloggd_status'),
    connect: () => call('backloggd_connect'),
    cancel: () => call('backloggd_cancel'),
    disconnect: () => call('backloggd_disconnect'),
    setAuto: enabled => call('backloggd_set_auto', { enabled }),
    show: () => call('backloggd_show'),
    retry: id => call('backloggd_retry', { id }),
    resolve: (id, logged) => call('backloggd_resolve', { id, logged }),
    game: gameId => call('backloggd_game', { gameId }),
    setGame: (gameId, page, excluded) => call('backloggd_set_game', { gameId, page, excluded }),
    pastSessions: gameId => call('backloggd_past_sessions', { gameId }),
    addSessions: (gameId, ids) => call('backloggd_add_sessions', { gameId, ids }),
    fields: gameId => call('backloggd_fields', { gameId }),
    sendFields: (gameId, values, shown, logId) => call('backloggd_send_fields', { gameId, values, shown, logId: logId ?? null }),
    cancelFields: id => call('backloggd_cancel_fields', { id }),
    review: gameId => call('backloggd_review', { gameId }),
    onChanged: callback => subscribe<BackloggdStatus>('backloggd:changed', callback)
  },
  setup: {
    get: () => call('setup_get'),
    save: patch => call('setup_save', { patch })
  },
  tracking: {
    status: () => call('tracking_status'),
    onChanged: callback => subscribe<RunningGame[]>('tracking:changed', callback),
    sessions: (gameId, limit) => call('tracking_sessions', { gameId, limit }),
    stats: gameId => call('tracking_stats', { gameId }),
    setExcluded: (gameId, excluded) => call('tracking_set_excluded', { gameId, excluded })
  },
  unknownGames: {
    list: () => call('unknown_games_list'),
    add: id => call('unknown_games_add', { id }),
    dismiss: (id, forever) => call('unknown_games_dismiss', { id, forever }),
    ignored: () => call('unknown_games_ignored'),
    unignore: path => call('unknown_games_unignore', { path }),
    onChanged: callback => subscribe<UnknownGame[]>('unknown-games:changed', callback)
  },
  art: {
    get: gameId => call('art_get', { gameId }),
    setHero: (gameId, url) => call('art_set_hero', { gameId, url }),
    setLogo: (gameId, url) => call('art_set_logo', { gameId, url }),
    chooseHeroFile: gameId => call('art_choose_hero_file', { gameId }),
    chooseLogoFile: gameId => call('art_choose_logo_file', { gameId }),
    setLogoLayout: (gameId, position, scale) => call('art_set_logo_layout', { gameId, position, scale }),
    onChanged: callback => subscribe<ArtChangedEvent>('art:changed', callback)
  },
  screenshots: {
    list: gameId => call('screenshots_list', { gameId }),
    add: gameId => call('screenshots_add', { gameId }),
    importSteam: gameId => call('screenshots_import_steam', { gameId }),
    remove: id => call('screenshots_remove', { id }),
    setAsHero: id => call('screenshots_set_as_hero', { id }),
    onChanged: callback => subscribe<{ gameId: string }>('screenshots:changed', callback)
  },
  notes: {
    get: gameId => call('notes_get', { gameId }),
    setRating: (gameId, rating) => call('notes_set_rating', { gameId, rating }),
    setText: (gameId, notes) => call('notes_set_text', { gameId, notes }),
    saveMemory: (gameId, memory) => call('notes_save_memory', { gameId, id: memory.id ?? null, date: memory.date, text: memory.text, screenshotId: memory.screenshotId ?? null }),
    deleteMemory: (gameId, id) => call('notes_delete_memory', { gameId, id }),
    getInput: gameId => call('input_get', { gameId }),
    saveInput: (gameId, input) => call('input_save', { gameId, support: input.support, preferred: input.preferred, notes: input.notes }),
    refreshInput: gameId => call('input_refresh', { gameId })
  },
  achievements: {
    get: (gameId, provider) => call('achievements_get', { gameId, provider: provider ?? null }),
    refresh: (gameId, force, provider) => call('achievements_refresh', { gameId, force: force ?? false, provider: provider ?? null }),
    setSource: (gameId, appId, provider) => call('achievements_set_source', { gameId, appId, provider: provider ?? null }),
    clearSource: (gameId, provider) => call('achievements_clear_source', { gameId, provider: provider ?? null }),
    dashboard: refresh => call('achievements_dashboard', { refresh }),
    onChanged: callback => subscribe<{ gameId: string }>('achievements:changed', callback),
    onUnlocked: callback => subscribe<UnlockNotice[]>('achievements:unlocked', callback),
    onDashboard: callback => subscribe('achievements:dashboard', () => callback())
  },
  retro: {
    status: () => call('retro_status'),
    save: (username, key) => call('retro_save', { username, key }),
    test: () => call('retro_test'),
    remove: () => call('retro_remove'),
    setEnabled: enabled => call('retro_set_enabled', { enabled }),
    refreshProgress: () => call('retro_refresh_progress'),
    search: (gameId, query) => call('retro_search', { gameId, query }),
    rematch: gameId => call('retro_rematch', { gameId }),
    onChanged: callback => subscribe<RetroStatus>('retro:changed', callback)
  },
  igdb: {
    status: () => call('igdb_status'),
    saveCredentials: (clientId, clientSecret) => call('igdb_save_credentials', { clientId, clientSecret }),
    clearCredentials: () => call('igdb_clear_credentials'),
    test: () => call('igdb_test'),
    get: gameId => call('igdb_get', { gameId }),
    search: (gameId, query) => call('igdb_search', { gameId, query: query ?? null }),
    choose: (gameId, igdbId) => call('igdb_choose', { gameId, igdbId }),
    resetMatch: gameId => call('igdb_reset_match', { gameId }),
    fetchAll: () => call('igdb_fetch_all'),
    cancelFetchAll: () => call('igdb_cancel_fetch_all'),
    progress: () => call('igdb_progress'),
    onMetadata: callback => subscribe<IgdbMetadataEvent>('igdb:metadata', callback),
    onProgress: callback => subscribe<IgdbBulkProgress>('igdb:progress', callback)
  },
  wikimedia: {
    get: gameId => call('wikimedia_get', { gameId }),
    search: (gameId, query) => call('wikimedia_search', { gameId, query: query ?? null }),
    choose: (gameId, qid) => call('wikimedia_choose', { gameId, qid }),
    resetMatch: gameId => call('wikimedia_reset_match', { gameId }),
    useLogo: (gameId, src) => call('wikimedia_use_logo', { gameId, src }),
    useCover: (gameId, src) => call('wikimedia_use_cover', { gameId, src }),
    onMetadata: callback => subscribe<IgdbMetadataEvent>('wikimedia:metadata', callback)
  },
  updates: {
    check: () => call('updates_check'),
    autoCheck: () => call('updates_auto_check'),
    last: () => call('updates_last'),
    install: () => call('updates_install'),
    onProgress: callback => subscribe<UpdateProgress>('updates:progress', callback),
    onReady: callback => subscribe('updates:ready', () => callback())
  },
  app: { quit: () => call('app_quit'), onTrayHint: callback => subscribe('tray:hint', () => callback()) },
  diagnostics: {
    report: () => call('diagnostics_report'),
    openLogs: () => call('diagnostics_open_logs')
  },
  storage: {
    list: () => call('storage_list'),
    rescan: () => call('storage_rescan'),
    uninstall: (gameId, routeIndex) => call('storage_uninstall', { gameId, routeIndex }),
    onProgress: callback => subscribe<StorageProgress>('storage:progress', callback)
  },
  stats: {
    summary: includeHidden => call('stats_summary', { includeHidden }),
    details: includeHidden => call('stats_details', { includeHidden }),
    storeTimes: () => call('stats_store_times')
  },
  recent: {
    list: () => call('recent_list'),
    dismiss: gameId => call('recent_dismiss', { gameId: gameId ?? null })
  }
}

window.lobby = api

export function coverUrl(value: string) {
  if (value.startsWith('lobby-cover://')) return `http://lobby-cover.localhost/${value.slice('lobby-cover://'.length)}`
  if (value.startsWith('lobby-shot://')) return `http://lobby-shot.localhost/${value.slice('lobby-shot://'.length)}`
  return value
}
