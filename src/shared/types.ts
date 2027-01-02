// Types shared with the Rust backend (src-tauri/src/types.rs); field names match it.
// Units where the name doesn't say: `...At`, `lastPlayed`, `firstPlayed`, `date`, `releaseDate` and
// `takenAt` are ms since the epoch; `playtimeMinutes` is minutes while `playtimeSeconds`, `...Seconds`
// and a session's `seconds` are seconds; IGDB time to beat is seconds; `bytes` absent means unknown;
// `percent` runs 0 to 100; a `day` is a local `YYYY-MM-DD`; a session under 10 s is never stored.

export type Store = 'Steam' | 'Epic Games' | 'GOG' | 'EA app' | 'Battle.net' | 'Xbox' | 'PlayStation' | 'Ubisoft' | 'Emulator' | 'itch.io' | 'Amazon Games' | 'Humble' | 'Rockstar Games' | 'Riot Games' | 'HoYoPlay' | 'Wargaming' | 'IndieGala' | 'Legacy Games' | 'Big Fish Games' | 'Game Jolt' | 'Meta Quest' | 'Google Play Games' | 'Custom'
export interface GameRoute { sourceId: string; store: Store; appId?: string; launchTarget: string; launchArgs?: string; installPath?: string; owned?: boolean; installed?: boolean; installStates?: Record<string, boolean>; playtimeMinutes?: number; lastPlayed?: number; emulatorId?: string; system?: string;  launcherId?: string;  assigned?: boolean;  name?: string }
export interface Game { id: string; title: string; cover?: string; defaultCover?: string; store: Store; genre?: string; playtimeMinutes: number; playtimeSeconds?: number; lastPlayed?: number; hidden: boolean; favorite: boolean; routes: GameRoute[] }
export interface LibraryStats { total: number; imported?: number; errors?: string[]; scannedAt?: number; local?: LocalScanSummary }
export interface StoreStatus { id: StoreId; name: string; enabled: boolean; found?: number; error?: string; scannedAt?: number }
export const storeIds = ['steam', 'epic', 'gog', 'ea', 'battlenet', 'ubisoft', 'amazon', 'itch', 'xbox', 'rockstar', 'riot', 'hoyoplay', 'wargaming', 'humble', 'indiegala', 'legacy', 'bigfish', 'gamejolt', 'meta', 'googleplay'] as const
export type StoreId = typeof storeIds[number]
export interface ThemeTokens { name: string; bg: string; surface: string; surface2: string; accent: string; text: string; muted: string; radius: string; gap: string; font: string; hover: string; backgroundImage?: string }
export interface Settings { scanIntervalHours: number; posterWidth: number; showBadges: boolean; animations: boolean; tracking: boolean; theme: ThemeTokens; themeUrl?: string; themeName?: string;  steamGridDbAutoFetch: boolean
  showOnlyInstalled: boolean
  steamGridDbStyles: SteamGridDbStyle[]
  steamGridDbAnimated: boolean
  steamGridDbNsfw: boolean
  steamGridDbHumor: boolean
  detectExternalLaunches: boolean
  suggestUnknownGames: boolean
  trackingExcludedGameIds: string[]
  autoCheckUpdates: boolean
  minimizeOnLaunch: boolean
  launchOnBoot: boolean
  minimizeToTray: boolean
  closeToTray: boolean
  motion: MotionPreference
  disabledStores: StoreId[]
  wikimediaEnabled: boolean
  achievementNotifications: boolean
  gridDensity: 'comfortable' | 'default' | 'compact'
  language: 'system' | 'en' | 'ar' | 'es' | 'fr'
  accentColor: string
  background: AppBackground
  logo: AppLogo
  backlogAutoPlaying: boolean
  watchFolders: boolean
  controllerButtons: ControllerButtons
  controllerSwapConfirm: boolean }
export interface AppBackground { kind: 'theme' | 'solid' | 'gradient' | 'image'; color: string; color2: string; angle: number; image: string; dim: number }
export interface AppLogo { kind: 'accent' | 'original' | 'solid' | 'gradient' | 'image'; color: string; color2: string; angle: number; image: string }
export interface Collection { id: string; name: string; createdAt: number; gameIds: string[] }
export interface CollectionsAPI { list(): Promise<Collection[]>; create(name: string): Promise<Collection[]>; rename(id: string, name: string): Promise<Collection[]>; remove(id: string): Promise<Collection[]>; setForGame(gameId: string, collectionIds: string[]): Promise<Collection[]> }
export interface ThemeRepoEntry { name: string; author: string; description: string; file: string; theme?: ThemeTokens; error?: string }
export interface ThemeRepo { url: string; themes: ThemeRepoEntry[] }
export type ControllerButtons = 'auto' | 'xbox' | 'playstation' | 'nintendo'
export type MotionPreference = 'system' | 'full' | 'reduced' | 'off'
export const steamGridDbStyles = ['alternate', 'blurred', 'white_logo', 'material', 'no_logo'] as const
export type SteamGridDbStyle = typeof steamGridDbStyles[number]
export interface EmulatorProfile { id: string; name: string; executable: string; args: string; romFolders: string[]; extensions: string[]; systems?: string[]; enabled?: boolean; source?: 'discovered' | 'manual'; detectedAs?: string; available?: boolean; needsConfiguration?: boolean; addedAt?: number }
export interface CatalogSystem { id: string; name: string; aliases: string[]; extensions: string[] }
export interface KnownEmulator { id: string; name: string; executables: string[]; prefixes: string[]; systems: string[]; defaultArgs: string; needsConfiguration: boolean; note: string }
export interface EmulatorCatalog { systems: CatalogSystem[]; emulators: KnownEmulator[] }
export interface IgnoredPath { path: string; addedAt: number }
export type LibraryRootKind = 'emulators' | 'games'
export interface EmulatorScanCounts { added: number; updated: number; unavailable: number }
export interface GameScanCounts { added: number; updated: number; removedOrUninstalled: number; skipped: number; failed: number; removalsHeld: number; routesAdded?: number; romsMatched?: number; needsReview?: number }
export interface RootScanOutcome { id: string; path: string; kind: LibraryRootKind; ok: boolean; error?: string; truncated: boolean; unreadable: number; warning?: string; notice?: string; full: boolean }
export interface RootScanResult extends Omit<RootScanOutcome, 'full'> { full?: boolean; durationMs: number; emulators?: EmulatorScanCounts; games?: GameScanCounts; visited?: number }
export interface LibraryRoot { id: string; kind: LibraryRootKind; path: string; enabled: boolean; addedAt: number; lastScanAt?: number; lastResult?: RootScanResult; online: boolean; launcherId?: string }
export interface LocalScanProgress { phase: 'emulators' | 'games' | 'library' | 'done'; root: string; processed: number; total?: number; current?: string }
export interface LocalScanSummary { roots: RootScanOutcome[]; emulators: EmulatorScanCounts; games: GameScanCounts; review: number; unsupportedSamples: string[]; durationMs: number }
export interface ReviewItemBase { id: string; status: 'open' | 'resolved'; resolution?: 'kept-separate' | 'linked' | 'ignored' | 'exe-chosen' | 'shortcut-confirmed' | 'emulator-chosen' | 'dismissed' | 'repaired' | 'route-removed' | 'merged-routes'; rootId?: string; createdAt: number; updatedAt: number }
export type ReviewItem = ReviewItemBase & (
  | { kind: 'duplicate'; details: { system: string; title: string; games: { gameId: string; title: string; paths: string[] }[] } }
  | { kind: 'ambiguous-exe'; details: { title: string; folder: string; candidates: string[]; rootId: string } }
  | { kind: 'unsupported' | 'unreadable'; details: { path: string; reason: string; rootId: string } }
  | { kind: 'missing-file'; details: { gameId: string; title: string; routeId: string; sourceId: string; system: string | null; path: string; folder: boolean; status: 'missing' | 'offline'; drive: string | null; candidates: string[] } }
  | { kind: 'health-duplicate'; details: { reasons: ('title' | 'store-id' | 'same-file')[]; games: { gameId: string; title: string; store: string; playtimeMinutes: number; paths: string[] }[] } }
  | { kind: 'duplicate-route'; details: { gameId: string; title: string; routes: { store: string; target: string; installed?: boolean }[] } }
  | { kind: 'shortcut'; details: { title: string; shortcut: string; target: string; arguments: string; folder: string | null; rootId: string | null; launcherId?: string } }
  | { kind: 'uncertain-rom'; details: { title: string; path: string; systems: { id: string; name: string }[]; emulators: { id: string; name: string; systems: string[] }[]; rootId: string } }
)
export type ReviewResolution = { action: 'keep-separate' } | { action: 'ignore'; path: string } | { action: 'choose-exe'; executable: string } | { action: 'confirm-shortcut' } | { action: 'choose-emulator'; emulatorId: string } | { action: 'dismiss' }
export interface AddedLocalGame { gameId: string; games: Game[] }
export interface FolderWatchStatus { rootId: string; state: 'watching' | 'copying' | 'game' | 'off'; reason?: string }
export interface WatchStatus { enabled: boolean; folders: FolderWatchStatus[] }
export interface RootsAPI { list(): Promise<LibraryRoot[]>; add(kind: LibraryRootKind, path: string): Promise<LibraryRoot[]>; browse(kind: LibraryRootKind): Promise<string | null>; setEnabled(id: string, enabled: boolean): Promise<LibraryRoot[]>; remove(id: string, mode?: 'keep' | 'remove'): Promise<LibraryRoot[]>; rescan(id?: string, options?: { full?: boolean }): Promise<LocalScanSummary>; onProgress(callback: (progress: LocalScanProgress) => void): () => void; onFinished(callback: (summary: LocalScanSummary) => void): () => void; watchStatus(): Promise<WatchStatus>; onWatchChanged(callback: (status: WatchStatus) => void): () => void }
export type LauncherTargetKind = 'file' | 'folder' | 'identifier'
export type LauncherStartMode = 'openFirst' | 'through'
export interface CustomLauncher { id: string; name: string; iconKind: 'builtin' | 'image';  iconValue: string;  color: string; executable: string; argsTemplate: string; targetKind: LauncherTargetKind; targetKinds: LauncherTargetKind[];  workingDir?: string;  startMode?: LauncherStartMode; sortOrder: number; createdAt: number;  available: boolean }
export interface LauncherInput { id?: string; name: string; iconKind: 'builtin' | 'image'; iconValue: string; color: string; argsTemplate: string; targetKinds: LauncherTargetKind[]; workingDir: 'executable' | 'folder'; useExecutablePick?: boolean; useFolderPick?: boolean; noProgram?: boolean;  startMode?: LauncherStartMode }
export interface AddedLauncherGame { gameId: string; games: Game[] }
export interface AssignTarget { routeIndex: number; kind: LauncherTargetKind; target: string }
export interface LinkedGame { games: Game[]; target: AssignTarget | null }
export interface AssignmentOption { launcherId: string; listed: boolean; assigned: boolean; targets: AssignTarget[]; problem?: string | null }
export type LaunchOutcome = { status: 'started' } | { status: 'waiting'; pendingId: string; launcherId: string; launcherName: string }
export interface ArgsPreview { program: string; argv: string[]; cwd: string }
export interface PendingLaunchStatus { pending: boolean; launcherRunning: boolean }
export interface LauncherAssignAPI { assignments(gameId: string): Promise<AssignmentOption[]>; assign(gameId: string, launcherId: string, routeIndex?: number, kind?: LauncherTargetKind, options?: string): Promise<Game[]>; link(gameId: string, launcherId: string): Promise<LinkedGame>; assignCheck(gameId: string, launcherId: string, routeIndex: number | undefined, kind: LauncherTargetKind | undefined, options: string): Promise<ArgsPreview>; unassign(gameId: string, launcherId: string): Promise<Game[]> }
export interface LaunchersAPI extends LauncherAssignAPI { list(): Promise<CustomLauncher[]>; save(launcher: LauncherInput): Promise<CustomLauncher[]>; remove(id: string, mode: 'keep' | 'remove'): Promise<CustomLauncher[]>; browseExecutable(startMode: LauncherStartMode): Promise<string | null>; browseFolder(): Promise<string | null>; chooseIcon(): Promise<string | null>; addGame(launcherId: string, title: string, identifier: string | null, kind?: LauncherTargetKind): Promise<AddedLauncherGame | null>; browseGamesFolder(launcherId: string): Promise<string | null>; addFolder(launcherId: string, path: string): Promise<LibraryRoot[]>; onChanged(callback: () => void): () => void }
export interface EmulatorsAPI { list(): Promise<EmulatorProfile[]>; save(profile: EmulatorProfile): Promise<EmulatorProfile[]>; remove(id: string): Promise<EmulatorProfile[]>; scan(): Promise<LocalScanSummary>; catalog(): Promise<EmulatorCatalog>; ignored(): Promise<IgnoredPath[]>; unignore(path: string): Promise<IgnoredPath[]>; browseExecutable(): Promise<string | null> }
export interface HealthSummary { missing: number; offline: number; withSuggestions: number; duplicateGames: number; duplicateRoutes: number }
export interface HealthAPI { check(): Promise<HealthSummary>; useFound(id: string, index: number): Promise<ReviewItem[]>; locate(id: string): Promise<ReviewItem[]>; removeRoute(id: string, confirmed: boolean): Promise<ReviewItem[]>; dismiss(id: string): Promise<ReviewItem[]>; mergeRoutes(id: string): Promise<ReviewItem[]> }
export interface ReviewAPI { list(includeResolved?: boolean): Promise<ReviewItem[]>; resolve(id: string, resolution: ReviewResolution): Promise<ReviewItem[]>; ignored(): Promise<IgnoredPath[]>; unignore(path: string): Promise<IgnoredPath[]>; onChanged(callback: () => void): () => void }
export type ShortcutAction = 'get' | 'add' | 'select' | 'remove' | 'pickConfigure' | 'clearConfigure' | 'suggest' | 'configure'
export interface GameShortcuts { types: { name: string; path: string }[]; selected: string | null; configure: string | null; suggestions: string[] }

export interface RouteRef { index: number; sourceId: string; launchTarget: string }
export interface LinkChoices { keep: string; titleFrom: string; customTitle?: string; coverFrom: string; heroFrom: string; notesFrom: string; statusFrom?: string; reviewFrom?: string; igdbFrom: string; favorite: boolean }
export interface LinkPreviewGame { id: string; title: string; store: string; cover?: string; customCover: boolean; favorite: boolean; hidden: boolean; playtimeSeconds: number; sessions: number; screenshots: number; hasHero: boolean; hasNotes: boolean; hasReview: boolean; status?: GameStatus; igdbName?: string; igdbChosen: boolean; linked: number }
export interface LinkPreviewRoute { gameId: string; store: Store; sourceId: string; name?: string; suggested: boolean; installed?: boolean; owned?: boolean; target: string }
export interface LinkPreview { games: LinkPreviewGame[]; routes: LinkPreviewRoute[]; conflicts: { title: boolean; cover: boolean; hero: boolean; notes: boolean; status: boolean; review: boolean; igdb: boolean; favorite: boolean }; defaults: LinkChoices; playtimeSeconds: number; sessions: number }
export interface UnlinkPreview { title: string; routes: string[]; remaining: string[]; restores: boolean; sessions: number; playtimeSeconds: number }
export interface SteamGridDbCover { id: number; url: string; thumb: string; width: number; height: number; style?: string; score?: number; upvotes?: number; downvotes?: number; author?: string }
export interface SteamGridDbFetchSummary { updated: number; notFound: number; errors: string[] }
export interface SteamGridDbKeyTest { ok: boolean; message: string }
export interface SteamGridDbCoverPage { covers: SteamGridDbCover[]; page: number; hasMore: boolean }
export interface SteamGridDbAPI { status(): Promise<{ keySet: boolean }>; saveKey(key: string): Promise<{ keySet: boolean }>; testKey(): Promise<SteamGridDbKeyTest>; search(gameId: string, page?: number): Promise<SteamGridDbCoverPage>; searchHeroes(gameId: string, page?: number): Promise<SteamGridDbCoverPage>; searchLogos(gameId: string, page?: number): Promise<SteamGridDbCoverPage>; apply(gameId: string, url: string): Promise<Game[]>; fetchMissing(): Promise<SteamGridDbFetchSummary>; onFetched(callback: (summary: SteamGridDbFetchSummary) => void): () => void }
export type PlaySource = 'launch' | 'detected'
export interface RunningGame { gameId: string; state: 'launching' | 'running'; startedAt: number; sessionSeconds: number; source: PlaySource; exe?: string }
export interface PlaySession { id: number; startedAt: number; endedAt?: number; seconds: number; source: PlaySource
  edited?: boolean
  interrupted?: boolean }
export interface PlayStats { totalSeconds: number; lastTwoWeeksSeconds: number; sessionCount: number; firstPlayed?: number; lastPlayed?: number;  store?: StoreTime }
export type PlaytimeSource = 'steam' | 'gog'
export interface StoreTime { source: PlaytimeSource; seconds: number; trackedSeconds: number; effectiveSeconds: number; addedSeconds: number; lastPlayed?: number; effectiveLastPlayed?: number; syncedAt: number }
export interface TrackingAPI { status(): Promise<RunningGame[]>; onChanged(callback: (running: RunningGame[]) => void): () => void; sessions(gameId: string, limit?: number): Promise<PlaySession[]>; stats(gameId: string): Promise<PlayStats>; setExcluded(gameId: string, excluded: boolean): Promise<Settings> }
export interface UnknownGame { id: string; title: string; exe: string; kind: 'program' | 'store'; running: boolean; startedAt: number; seconds: number }
export interface UnknownGamesAPI { list(): Promise<UnknownGame[]>; add(id: string): Promise<AddedLocalGame | null>; dismiss(id: string, forever: boolean): Promise<UnknownGame[]>; ignored(): Promise<IgnoredPath[]>; unignore(path: string): Promise<IgnoredPath[]>; onChanged(callback: (games: UnknownGame[]) => void): () => void }
export interface GameArt { hero: string[]; logo: string[];  credits?: WikiImage[] }
export const logoPositions = ['bottom-left', 'top-center', 'center', 'bottom-center'] as const
export type LogoPosition = typeof logoPositions[number]
export const logoScaleRange = { min: 0.5, max: 2 } as const
export interface GamePageCustom { hero?: string; logo?: string; logoPosition: LogoPosition; logoScale: number }
export interface GamePageArt extends GameArt { custom: GamePageCustom }
export interface ArtChangedEvent { gameId: string }
export interface ArtAPI {
  get(gameId: string): Promise<GamePageArt>
  setHero(gameId: string, url: string | null): Promise<GamePageCustom>
  setLogo(gameId: string, url: string | null): Promise<GamePageCustom>
  chooseHeroFile(gameId: string): Promise<GamePageCustom>
  chooseLogoFile(gameId: string): Promise<GamePageCustom>
  setLogoLayout(gameId: string, position: LogoPosition, scale: number): Promise<GamePageCustom>
  onChanged(callback: (event: ArtChangedEvent) => void): () => void
}
export interface UpdateInfo { available: boolean; currentVersion: string; version?: string; date?: number; notes?: string }
export interface UpdateProgress { downloaded: number; total?: number }
export type SettingsSection = 'updates' | 'cover-art' | 'metadata' | 'api-keys' | 'accounts'
export interface UpdatesAPI {
  check(): Promise<UpdateInfo>
  autoCheck(): Promise<UpdateInfo | null>
  last(): Promise<UpdateInfo | null>
  install(): Promise<void>
  onProgress(callback: (progress: UpdateProgress) => void): () => void
  onReady(callback: () => void): () => void
}
export interface IgdbRating { score: number; count?: number }
export interface IgdbTimeToBeatSeconds { hastily?: number; normally?: number; completely?: number; count?: number }
export interface IgdbMetadata { igdbId: number; name: string; summary?: string; storyline?: string; genres: string[]; developers: string[]; publishers: string[]; criticRating?: IgdbRating; userRating?: IgdbRating; releaseDate?: number; url?: string; screenshots?: string[]; artworks?: string[]; timeToBeat?: IgdbTimeToBeatSeconds; shape?: number }
export interface IgdbImage { kind: 'screenshot' | 'artwork'; thumb: string; full: string }
export interface IgdbTimeToBeat { mainStory?: string; mainExtras?: string; completionist?: string; count?: number }
export interface IgdbMetadataView { configured: boolean; pending: boolean; checked: boolean; metadata?: IgdbMetadata; source?: 'auto' | 'user'; fetchedAt?: number; images?: IgdbImage[]; timeToBeat?: IgdbTimeToBeat }
export interface IgdbSearchResult { igdbId: number; name: string; releaseDate?: number; platforms: string[]; mainGame: boolean }
export interface IgdbCredentialStatus { clientIdSet: boolean; clientSecretSet: boolean }
export interface IgdbTestResult { ok: boolean; message: string }
export interface SteamOwnedImportStatus { ok: boolean; message: string; checkedAt: number; needsNewCredentials: boolean }
export interface SteamOwnedStatus { keySet: boolean; steamIdSet: boolean; last: SteamOwnedImportStatus | null }
export interface SteamOwnedAPI {
  status(): Promise<SteamOwnedStatus>
  save(key: string, steamId: string): Promise<SteamOwnedStatus>
  remove(): Promise<SteamOwnedStatus>
}
export type AccountStore = 'steam' | 'gog' | 'battlenet' | 'playstation' | 'xbox' | 'epic'
export type AccountMode = 'account' | 'installed'
export interface AccountStatus {
  store: AccountStore; name: string
  available: boolean
  mode: AccountMode; signedIn: boolean
  keySet: boolean
  signingIn: boolean
  last: { ok: boolean; message: string; checkedAt: number; needsSignIn?: boolean } | null
  notice: { ok: boolean; message: string; at: number } | null
}
export interface AccountsAPI {
  status(): Promise<AccountStatus[]>
  signIn(store: AccountStore): Promise<AccountStatus[]>
  cancelSignIn(): Promise<AccountStatus[]>
  signOut(store: AccountStore): Promise<AccountStatus[]>
  setMode(store: AccountStore, mode: AccountMode): Promise<AccountStatus[]>
  sync(store: AccountStore): Promise<AccountStatus[]>
  submitCode(store: AccountStore, code: string): Promise<AccountStatus[]>
  onChanged(callback: (statuses: AccountStatus[]) => void): () => void
}
export type BackloggdConnection = 'disconnected' | 'connecting' | 'connected' | 'needsYou'
export type BackloggdEntryState = 'waiting' | 'sending' | 'sent' | 'failed' | 'needsGame' | 'check'
export interface BackloggdEntry {
  id: string; gameId: string; title: string
  day: string
  minutes: number
  state: BackloggdEntryState
  first: boolean
  statusNotSet: boolean
  message?: string
  page?: string
  updatedAt: number
}
export interface BackloggdStatus {
  state: BackloggdConnection
  username?: string
  connectedAt?: number
  auto: boolean
  busy: boolean
  message?: string
  waitUntil?: number
  waitReason?: BackloggdWait
  entries: BackloggdEntry[]
  /** Sends of a game's fields (Log to Backloggd), newest first. */
  sends: BackloggdSend[]
}
export type BackloggdWait = 'hour' | 'day' | 'rateLimited' | 'refused' | 'check' | 'page'
export interface BackloggdGame { page?: string; source: 'user' | 'igdb' | 'none'; excluded: boolean }
/** A field of a game's log on Backloggd that GameLobbies can fill in. */
export type BackloggdField = 'status' | 'rating' | 'startedOn' | 'finishedOn' | 'platform' | 'mastered' | 'timePlayed' | 'timeToFinish' | 'review'
/** A status GameLobbies may send; Backloggd may show any of `BackloggdShownStatus`. */
export type BackloggdSendStatus = 'playing' | 'completed' | 'shelved' | 'abandoned' | 'backlog'
export type BackloggdShownStatus = BackloggdSendStatus | 'played' | 'retired' | 'wishlist' | 'none'
/**
 * Values of a log's fields. Absent means unknown (in what Backloggd shows) or not ticked (in a send).
 * rating: 0 none, 1..10 half stars (stars × 2); dates `YYYY-MM-DD` or '' for empty; platform: IGDB
 * id, 0 none; times in minutes.
 */
export interface BackloggdValues {
  status?: BackloggdShownStatus
  rating?: number
  startedOn?: string
  finishedOn?: string
  platform?: number
  mastered?: boolean
  timePlayed?: number
  timeToFinish?: number
  review?: { text: string; spoilers: boolean }
}
/** `known`: the value in `current` is what Backloggd shows. `canSet` false comes with a `reason` (English, from the backend). */
export interface BackloggdFieldState { field: BackloggdField; known: boolean; canSet: boolean; reason?: string }
/** What opening Log to Backloggd read from Backloggd. `read: 'unknown'` has every field unknown, the reason in `message`, and `waitUntil` when a limit or pause holds. */
export interface BackloggdFields {
  read: 'read' | 'unknown'
  message?: string
  waitUntil?: number
  logs?: number
  logId?: string
  current: BackloggdValues
  fields: BackloggdFieldState[]
  /** IGDB ids Backloggd offers for this game. */
  platforms: number[]
  /** Windows PC (6) when every way to start the game is a PC store; otherwise absent. */
  oursPlatform?: number
  syncSessions?: boolean
  readAt?: number
  page: string
}
/** check: touched, and Backloggd shows another value (in `seen`). byItself: not ticked, but Backloggd changed it by itself (to `seen`). */
export type BackloggdFieldOutcome = 'sent' | 'same' | 'skipped' | 'notConfirmed' | 'notSent' | 'check' | 'byItself'
export interface BackloggdFieldResult { field: BackloggdField; outcome: BackloggdFieldOutcome; reason?: string; seen?: BackloggdValues }
export type BackloggdSendState = 'waiting' | 'sending' | 'sent' | 'failed' | 'check' | 'needsYou'
/** A send in the activity list. Its id starts with `f`; `retry` and `cancelFields` take it. */
export interface BackloggdSend {
  id: string; gameId: string; title: string
  state: BackloggdSendState
  fields: BackloggdField[]
  results: BackloggdFieldResult[]
  message?: string
  page: string
  createdAt: number; updatedAt: number
}
/** The review as Backloggd had it when GameLobbies last read or sent it; kept on this PC only. */
export interface BackloggdReview { text: string; spoilers: boolean; source: 'read' | 'sent'; seenAt: number; page?: string }export interface BackloggdAPI {
  status(): Promise<BackloggdStatus>
  connect(): Promise<BackloggdStatus>
  cancel(): Promise<BackloggdStatus>
  disconnect(): Promise<BackloggdStatus>
  setAuto(enabled: boolean): Promise<BackloggdStatus>
  show(): Promise<BackloggdStatus>
  retry(id: string): Promise<BackloggdStatus>
  resolve(id: string, logged: boolean): Promise<BackloggdStatus>
  game(gameId: string): Promise<BackloggdGame>
  setGame(gameId: string, page: string | null, excluded: boolean): Promise<BackloggdGame>
  pastSessions(gameId: string): Promise<PastSessions>
  addSessions(gameId: string, ids: number[]): Promise<BackloggdStatus>
  /** Reads the game's log on Backloggd once (a visit); refused with unknown values while a limit or pause holds. */
  fields(gameId: string): Promise<BackloggdFields>
  /** Queues one send of the ticked `values`; `shown` is what the window showed (`current` from `fields`). */
  sendFields(gameId: string, values: BackloggdValues, shown: BackloggdValues, logId?: string): Promise<BackloggdStatus>
  /** Removes a send that is not running (waiting, failed, check, needsYou, sent). */
  cancelFields(id: string): Promise<BackloggdStatus>
  review(gameId: string): Promise<BackloggdReview | null>
  onChanged(callback: (status: BackloggdStatus) => void): () => void
}
export type PastSessionState = 'available' | 'waiting' | 'sent' | 'tooShort' | 'tooOld'
export interface PastSession { id: number; startedAt: number; endedAt: number; seconds: number;  day: string; state: PastSessionState }
/** `ends[n]` is when `n + 1` more visits to Backloggd would be done, after the work that already waits; each visit sends up to `batch` days. */
export interface PastSessions { sessions: PastSession[]; batch: number; ends: number[] }
export type SetupStore = 'steam' | 'epic' | 'gog' | 'xbox' | 'battlenet' | 'playstation' | 'ea' | 'ubisoft' | 'itch'
export type SetupChoice = 'signin' | 'installed' | 'skip'
export interface SetupState { version: number; completedAt?: number; skippedAt?: number; choices: Partial<Record<SetupStore, SetupChoice>> }
export interface SetupStoreInfo { id: SetupStore; name: string; signIn: boolean; note: string }
export interface SetupInfo { state: SetupState | null; show: boolean; banner: boolean; stores: SetupStoreInfo[] }
export interface SetupPatch { choices?: Partial<Record<SetupStore, SetupChoice>>; completed?: true; skipped?: true }
export interface SetupAPI { get(): Promise<SetupInfo>; save(patch: SetupPatch): Promise<SetupInfo> }
export interface WikiImage { file: string; src: string; display: string; kind: 'hero' | 'logo' | 'cover'; width: number; height: number; originalWidth: number; originalHeight: number; licence: string; licenceUrl?: string; artist?: string; credit?: string; sourcePage: string; attributionRequired: boolean; restrictions?: string; lowTrust: boolean }
export interface WikiArticle { title: string; url: string; text: string }
export interface WikiMetadata { qid: string; label: string; description?: string; release?: string; platforms: string[]; developers: string[]; publishers: string[]; genres: string[]; steam: string[]; gog: string[]; epic: string[]; igdb: string[]; mobygames: string[]; article?: WikiArticle }
export interface WikiCandidate { qid: string; label: string; description?: string; year?: number }
export interface WikiView { enabled: boolean; pending: boolean; checked: boolean; status?: 'matched' | 'none' | 'ambiguous'; metadata?: WikiMetadata; source?: 'auto' | 'user'; matchedBy?: string; itemUrl?: string; fetchedAt?: number; candidates: WikiCandidate[]; logos: WikiImage[]; covers: WikiImage[]; coverCredit?: WikiImage; textLicence?: { name: string; url: string } }
export interface WikimediaAPI {
  get(gameId: string): Promise<WikiView>
  search(gameId: string, query?: string): Promise<WikiCandidate[]>
  choose(gameId: string, qid: string): Promise<WikiView>
  resetMatch(gameId: string): Promise<WikiView>
  useLogo(gameId: string, src: string): Promise<GamePageCustom>
  useCover(gameId: string, src: string): Promise<Game[]>
  onMetadata(callback: (event: IgdbMetadataEvent) => void): () => void
}
export interface IgdbBulkProgress { running: boolean; done: number; total: number; updated: number; notFound: number; failed: number; message?: string }
export interface IgdbMetadataEvent { gameId: string; changed: boolean }
export interface IgdbAPI {
  status(): Promise<IgdbCredentialStatus>
  saveCredentials(clientId: string, clientSecret: string): Promise<IgdbCredentialStatus>
  clearCredentials(): Promise<IgdbCredentialStatus>
  test(): Promise<IgdbTestResult>
  get(gameId: string): Promise<IgdbMetadataView>
  search(gameId: string, query?: string): Promise<IgdbSearchResult[]>
  choose(gameId: string, igdbId: number): Promise<IgdbMetadataView>
  resetMatch(gameId: string): Promise<IgdbMetadataView>
  fetchAll(): Promise<IgdbBulkProgress>
  cancelFetchAll(): Promise<void>
  progress(): Promise<IgdbBulkProgress>
  onMetadata(callback: (event: IgdbMetadataEvent) => void): () => void
  onProgress(callback: (progress: IgdbBulkProgress) => void): () => void
}
export interface Screenshot { id: string; gameId: string; src: string; width: number; height: number; addedAt: number;  takenAt: number | null; source: 'user' | 'steam'; missing: boolean }
export interface AddScreenshotsResult { screenshots: Screenshot[]; added: number; duplicates: number; restored: number; errors: string[] }
export interface ScreenshotsAPI {
  list(gameId: string): Promise<Screenshot[]>
  add(gameId: string): Promise<AddScreenshotsResult>
  importSteam(gameId: string): Promise<AddScreenshotsResult>
  remove(id: string): Promise<Screenshot[]>
  setAsHero(id: string): Promise<GamePageCustom>
  onChanged(callback: (event: { gameId: string }) => void): () => void
}
import type { CompletionInput, FinishedGame, FinishInfo, GameBacklog, GameStatus, StatusEntry } from './backlog'
import type { NotesAPI } from './notes-types'
import type { GameReview } from './reviews'
import type { BeatTimes } from './beat-times'
export interface StorageEntry { gameId: string; title: string; store: Store; lastPlayed?: number; bytes?: number; installPath?: string; measuredAt?: number;  partial: boolean;  source?: 'manifest' | 'scan';  uninstall?: { routeIndex: number; launcher: string; kind: 'uninstall' | 'library' | 'apps' } }
export interface StorageReport { entries: StorageEntry[]; totalBytes: number }
export interface StorageProgress { done: number; total: number; title: string }
export interface RecentGame { gameId: string; addedAt: number }
export interface StatsTopGame { gameId: string; title: string;  seconds: number; trackedSeconds: number; storeSeconds?: number;  storeSource?: string; percent: number; store: string; cover?: string }
export interface StatsSummary {
  includeHidden: boolean
  counts: { all: number; installed: number; notInstalled: number;  hidden: number; favorite: number }
  playtime: { totalSeconds: number;  averageSeconds: number; playedGames: number;  storeSeconds: number }
  installSize: { bytes: number; known: number; unknown: number; partial: number }
  completion: { played: number; notPlayed: number }
  top: StatsTopGame[]
  library: Array<{ name: string; count: number; percent: number }>
  storeSources: string[]
  finished: FinishedGame[]
}
export interface StatsGame { id: string; title: string; cover?: string; seconds: number; rating?: number; genres: string[]; developers: string[]; publishers: string[]; year?: number; platform?: string; finished: number; series: string[]; countries: number[] }
export interface StatsGroup { name: string; games: number; rated: number; average?: number }
export interface StatsCountry { code: number; games: number; rated: number; average?: number }
export interface StatsDecade { decade: number; games: number; rated: number; average?: number }
/** `sessions` rows are [index into games, startedAt ms, seconds]. */
export interface StatsDetails {
  includeHidden: boolean
  games: StatsGame[]
  sessions: Array<[number, number, number]>
  ratings: { counts: number[]; rated: number; average?: number }
  genres: StatsGroup[]
  developers: StatsGroup[]
  publishers: StatsGroup[]
  platforms: StatsGroup[]
  platformUnknown: number
  decades: StatsDecade[]
  withGenres: number
  withDevelopers: number
  withPublishers: number
  withYear: number
  series: StatsGroup[]
  countries: StatsCountry[]
  withSeries: number
  withCountries: number
  olderDetails: number
}
export interface BacklogAPI {
  list(): Promise<StatusEntry[]>
  get(gameId: string): Promise<GameBacklog>
  finishInfo(gameId: string): Promise<FinishInfo>
  setStatus(gameId: string, status: 'backlog' | 'playing' | null): Promise<GameBacklog>
  finish(gameId: string, completion: CompletionInput): Promise<GameBacklog>
  saveCompletion(gameId: string, id: number, completion: CompletionInput): Promise<GameBacklog>
  deleteCompletion(gameId: string, id: number): Promise<GameBacklog>
  onChanged(callback: (event: { gameId: string }) => void): () => void
}
export type AchievementProvider = 'steam' | 'gog' | 'retroachievements'
export interface AchievementSource { provider: AchievementProvider; externalId: string;  manual: boolean }
export interface Achievement {
  id: string
  name: string
  description: string | null
  hidden: boolean
  icon: string | null
  iconLocked: string | null
  unlocked: boolean
  unlockedAt: number | null
  globalPercent: number | null
  points: number | null
  hardcore: boolean
  hardcoreAt: number | null
}
export type AchievementProblemKind = 'missingKey' | 'missingSteamId' |  'missingSignIn' | 'rejected' | 'private' | 'rateLimited' | 'network' | 'unavailable' |  'missingUser' | 'unknownUser' | 'disabled'
export interface AchievementProblem { kind: AchievementProblemKind; message: string }
export type AchievementProgress = 'unknown' | 'none' | 'recorded'
export type AchievementProgressOrigin = 'account' | 'thisPc' | 'otherAccount'
export type RetroMatchStatus = 'matched' | 'ambiguous' | 'unmatched' | 'unsupported' | 'pending' | 'removed'
export interface RetroGame { id: number; title: string; consoleName: string; icon: string | null; achievements: number; points: number }
export interface RetroMatch { status: RetroMatchStatus; by: 'hash' | 'user' | null; reason: string | null; candidates: RetroGame[] }
export interface AchievementsView {
  gameId: string
  provider: AchievementProvider
  providers: AchievementProvider[]
  gameUrl: string | null
  title: string | null
  consoleName: string | null
  points: { earned: number; earnedHardcore: number; total: number } | null
  hardcore: { unlocked: number; percent: number } | null
  match: RetroMatch | null
  source: AchievementSource | null
  keySet: boolean
  steamIdSet: boolean
  checked: boolean
  achievements: Achievement[]
  total: number
  unlocked: number
  percent: number
  progress: AchievementProgress
  progressOrigin: AchievementProgressOrigin | null
  updatedAt: number | null
  problem: AchievementProblem | null
}
export type AchievementState = 'notStarted' | 'inProgress' | 'completed' | 'unknown'
export interface DashboardGame { provider: AchievementProvider; externalId: string; gameId: string | null; title: string; consoleName: string | null; icon: string | null; cover: string | null; unlocked: number; hardcore: number | null; total: number; percent: number; points: { earned: number; total: number } | null; lastUnlockAt: number | null; state: AchievementState; url: string | null; otherAccount: boolean }
export interface DashboardUnlock { provider: AchievementProvider; externalId: string; gameId: string | null; gameTitle: string; id: string; name: string; description: string | null; icon: string | null; points: number | null; hardcore: boolean; unlockedAt: number }
export interface DashboardProvider { provider: AchievementProvider; ready: boolean; problem: AchievementProblem | null; updatedAt: number | null }
export interface AchievementsDashboard { games: DashboardGame[]; recent: DashboardUnlock[]; providers: DashboardProvider[]; refreshing: boolean }
export interface UnlockNotice { provider: AchievementProvider; gameId: string | null; gameTitle: string; id: string; name: string; icon: string | null; points: number | null; hardcore: boolean; unlockedAt: number | null }
export interface AchievementsAPI {
  get(gameId: string, provider?: AchievementProvider): Promise<AchievementsView>
  refresh(gameId: string, force?: boolean, provider?: AchievementProvider): Promise<AchievementsView>
  setSource(gameId: string, appId: string, provider?: AchievementProvider): Promise<AchievementsView>
  clearSource(gameId: string, provider?: AchievementProvider): Promise<AchievementsView>
  dashboard(refresh: boolean): Promise<AchievementsDashboard>
  onChanged(callback: (event: { gameId: string }) => void): () => void
  onUnlocked(callback: (notices: UnlockNotice[]) => void): () => void
  onDashboard(callback: () => void): () => void
}
export interface RetroStatus { keySet: boolean; username: string | null; enabled: boolean; last: { ok: boolean; message: string; checkedAt: number } | null; matching: { done: number; total: number } | null }
export interface RetroAPI {
  status(): Promise<RetroStatus>
  save(username: string, key: string): Promise<RetroStatus>
  test(): Promise<RetroStatus>
  remove(): Promise<RetroStatus>
  setEnabled(enabled: boolean): Promise<RetroStatus>
  refreshProgress(): Promise<RetroStatus>
  search(gameId: string, query: string): Promise<RetroGame[]>
  rematch(gameId: string): Promise<AchievementsView>
  onChanged(callback: (status: RetroStatus) => void): () => void
}
export type SaveBackupReason = 'manual' | 'gameClosed' | 'preRestore' | 'import'
export type SaveBackupOverride = 'default' | 'on' | 'off'
export type SaveBackupOperation = 'backup' | 'restore' | 'import' | 'export' | 'move'
export type SaveBackupPhase = 'checking' | 'copying' | 'verifying' | 'applying'
export interface SaveRoot { id: string; path: string; exists: boolean }
export interface SaveMapping { id: string; gameId: string; routeKey?: string; routeLabel?: string; label: string; source: 'catalog' | 'user'; roots: SaveRoot[]; enabled: boolean; exclusions: string[]; snapshotCount: number; lastBackupAt?: number; missing: boolean }
export interface SaveSnapshot { id: string; gameId: string; mappingId?: string; routeKey?: string; routeLabel?: string; createdAt: number; reason: SaveBackupReason; label?: string; pinned: boolean; bytes: number; files: number; missing: boolean }
export interface SaveJob { id: string; gameId: string; operation: SaveBackupOperation; phase: SaveBackupPhase; done: number; total: number; cancellable: boolean; message?: string }
export interface SaveJobResult { operation: SaveBackupOperation; state: 'done' | 'unchanged' | 'failed' | 'cancelled' | 'interrupted' | 'deferred'; message?: string; finishedAt: number }
export interface InterruptedRestore { id: string; snapshotId: string; startedAt: number; replaced: number; added: number }
export interface SaveBackupsView {
  gameId: string
  title: string
  mappings: SaveMapping[]
  snapshots: SaveSnapshot[]
  totalBytes: number
  lastBackupAt?: number
  routes: Array<{ key: string; label: string }>
  emulated: boolean
  override: SaveBackupOverride
  automatic: boolean
  trackingOff: boolean
  storeAvailable: boolean
  job?: SaveJob
  lastResult?: SaveJobResult
  interrupted?: InterruptedRestore
}
export interface SaveCandidate { id: string; routeKey: string; routeLabel: string; label: string; confidence: 'exact' | 'choose' | 'notFound'; note?: string; roots: Array<{ id: string; path: string }>; exclusions: string[] }
export interface SaveFoundFolder extends SaveCandidate { files: number; bytes: number; tooLarge: boolean }
export interface SaveSearchGame { gameId: string; title: string; emulated: boolean; candidates: SaveFoundFolder[] }
export interface SaveSearch { checked: number; setUp: number; games: SaveSearchGame[] }
export interface PickedSaveFolder { path: string; files: number; bytes: number; tooLarge: boolean; warning?: string }
export interface SaveMappingInput { id?: string; routeKey?: string; label: string; paths: string[]; enabled: boolean; exclusions: string[] }
export interface SaveBackupOutcome { view: SaveBackupsView; created: number; unchanged: number; warning?: string }
export type RestoreAction = 'add' | 'replace' | 'same'
export interface RestorePlan {
  planId: string
  snapshot: SaveSnapshot
  mappingId: string
  roots: Array<{ id: string; path: string; exists: boolean; folderId: string }>
  files: Array<{ rootId: string; path: string; action: RestoreAction; bytes: number; liveBytes?: number }>
  add: number
  replace: number
  same: number
  kept: number
  bytes: number
  differentRoute: boolean
  foldersUnsure: boolean
  running: 'closed' | 'running' | 'unknown'
  runningDetail?: string
}
export interface RestoreOutcome { view: SaveBackupsView; restored: number; preRestoreId?: string }
export interface ImportOutcome { view: SaveBackupsView; snapshotId: string; originTitle: string; sameGame: boolean }
export interface SaveSnapshotFiles { files: Array<{ rootId: string; path: string; bytes: number; modifiedAt: number }>; total: number }
export interface SaveBackupSettings { location: string; customLocation: boolean; previousLocation?: string; automatic: boolean; keep: number; budgetMb: number; notifySuccess: boolean; notifyFailure: boolean }
export interface SaveBackupGameTotal { gameId: string; title: string; inLibrary: boolean; snapshots: number; bytes: number; lastBackupAt?: number }
export interface SaveBackupOverview { settings: SaveBackupSettings; totalBytes: number; snapshots: number; games: SaveBackupGameTotal[]; available: boolean; overBudget: boolean; trackingOff: boolean; message?: string; job?: SaveJob }
export interface SaveBackupNotice { gameId: string; title: string; kind: 'saved' | 'failed' | 'deferred'; message: string }
export interface SaveBackupsAPI {
  get(gameId: string): Promise<SaveBackupsView>
  detect(gameId: string): Promise<SaveCandidate[]>
  search(): Promise<SaveSearch>
  browseFolder(gameId: string): Promise<PickedSaveFolder | null>
  useCandidate(gameId: string, candidateId: string): Promise<SaveBackupsView>
  setMapping(gameId: string, mapping: SaveMappingInput): Promise<SaveBackupsView>
  removeMapping(gameId: string, mappingId: string): Promise<SaveBackupsView>
  setOverride(gameId: string, override: SaveBackupOverride): Promise<SaveBackupsView>
  create(gameId: string, mappingId?: string): Promise<SaveBackupOutcome>
  files(snapshotId: string): Promise<SaveSnapshotFiles>
  previewRestore(snapshotId: string, mappingId: string, folders?: Record<string, string>): Promise<RestorePlan>
  restore(snapshotId: string, mappingId: string, confirmation: { planId: string; confirmedClosed: boolean; differentRoute: boolean; folders?: Record<string, string> }): Promise<RestoreOutcome>
  recover(id: string, action: 'undo' | 'keep'): Promise<SaveBackupsView>
  update(snapshotId: string, label: string | null, pinned: boolean): Promise<SaveBackupsView>
  delete(snapshotIds: string[]): Promise<SaveBackupsView>
  deleteGame(gameId: string): Promise<void>
  export(snapshotId: string): Promise<string | null>
  import(gameId: string): Promise<ImportOutcome | null>
  cancel(jobId: string): Promise<void>
  overview(): Promise<SaveBackupOverview>
  setSettings(settings: Partial<Pick<SaveBackupSettings, 'automatic' | 'keep' | 'budgetMb' | 'notifySuccess' | 'notifyFailure'>>): Promise<SaveBackupOverview>
  moveStorage(): Promise<SaveBackupOverview | null>
  removeOldStorage(): Promise<SaveBackupOverview>
  openFolder(): Promise<void>
  onChanged(callback: (event: { gameId?: string }) => void): () => void
  onProgress(callback: (job: SaveJob) => void): () => void
  onNotice(callback: (notice: SaveBackupNotice) => void): () => void
}
export interface BlockedGame { store: string; storeId: string; storeName: string; title: string; blockedAt: number }
export interface LobbyAPI {
  window: { minimize(): Promise<void>; toggleMaximize(): Promise<void>; setFullscreen(on: boolean): Promise<void>; close(): Promise<void>; isMaximized(): Promise<boolean> }
  library: { shortcuts(gameId: string, route: RouteRef, action: ShortcutAction, options?: { name?: string; suggestion?: number }): Promise<GameShortcuts>; list(): Promise<Game[]>; scan(): Promise<LibraryStats>; launch(id: string, route?: number): Promise<LaunchOutcome>; continueLaunch(id: string, pendingId: string): Promise<LaunchOutcome>; cancelLaunch(pendingId: string): Promise<void>; pendingLaunch(pendingId: string): Promise<PendingLaunchStatus>; save(game: Partial<Game> & { id: string }): Promise<Game[]>; remove(id: string, block?: boolean): Promise<Game[]>; linkPreview(gameIds: string[], title?: string): Promise<LinkPreview>; link(gameIds: string[], choices: LinkChoices, reviewId?: string): Promise<Game[]>; unlinkPreview(gameId: string, route: RouteRef): Promise<UnlinkPreview>; unlink(gameId: string, route: RouteRef): Promise<{ gameId: string; games: Game[] }>; renameRoute(gameId: string, route: RouteRef, name: string): Promise<Game[]>; setRouteArgs(gameId: string, route: RouteRef, args: string): Promise<Game[]>;  routeArgsPending(gameId: string, route: RouteRef): Promise<boolean>;  routeArgsCheck(gameId: string, route: RouteRef, args: string): Promise<ArgsPreview>; resetPlaytime(): Promise<Game[]>; setCover(id: string, dataUrl: string | null): Promise<Game[]>; chooseCover(id: string): Promise<Game[]>; chooseInstallFolder(id: string): Promise<void>; add(title: string, target: string): Promise<Game[]>; stores(): Promise<StoreStatus[]>; onChanged(callback: () => void): () => void
    setEmulator(gameId: string, routeIndex: number, emulatorId: string | null): Promise<Game[]>
    addLocalGame(): Promise<AddedLocalGame | null> }
  settings: { get(): Promise<Settings>; save(settings: Partial<Settings>): Promise<Settings>; onChanged(callback: (settings: Settings) => void): () => void
    open(section?: SettingsSection): Promise<void>
    onOpen(callback: (section: SettingsSection | null) => void): () => void }
  appearance: { chooseWallpaper(): Promise<Settings | null>; removeWallpaper(): Promise<Settings>; chooseLogo(): Promise<Settings | null>; removeLogo(): Promise<Settings> }
  theme: { load(url: string): Promise<Settings>; reset(): Promise<Settings>; repoList(indexUrl: string | null): Promise<ThemeRepo>; repoApply(indexUrl: string | null, file: string): Promise<Settings> }
  collections: CollectionsAPI
  backlog: BacklogAPI
  reviewText: { get(gameId: string): Promise<GameReview>; save(gameId: string, text: string, spoilers?: boolean): Promise<void> }
  beatTimes: { get(gameId: string): Promise<BeatTimes | null>; save(gameId: string, times: BeatTimes): Promise<BeatTimes | null> }
  blocked: { list(): Promise<BlockedGame[]>; allow(store: string, storeId: string): Promise<BlockedGame[]>; onChanged(callback: () => void): () => void }
  emulators: EmulatorsAPI
  launchers: LaunchersAPI
  roots: RootsAPI
  review: ReviewAPI
  health: HealthAPI
  backup: { export(): Promise<string | null>; import(): Promise<number> }
  saveBackups: SaveBackupsAPI
  steamGridDb: SteamGridDbAPI
  steamOwned: SteamOwnedAPI
  accounts: AccountsAPI
  backloggd: BackloggdAPI
  setup: SetupAPI
  tracking: TrackingAPI
  unknownGames: UnknownGamesAPI
  art: ArtAPI
  igdb: IgdbAPI
  wikimedia: WikimediaAPI
  screenshots: ScreenshotsAPI
  notes: NotesAPI
  achievements: AchievementsAPI
  retro: RetroAPI
  updates: UpdatesAPI
  app: { quit(): Promise<void>;  onTrayHint(callback: () => void): () => void }
  diagnostics: { report(): Promise<string>; openLogs(): Promise<void> }
  storage: { list(): Promise<StorageReport>; rescan(): Promise<StorageReport>; uninstall(gameId: string, routeIndex: number): Promise<void>; onProgress(callback: (progress: StorageProgress) => void): () => void }
  stats: { summary(includeHidden: boolean): Promise<StatsSummary>; details(includeHidden: boolean): Promise<StatsDetails>;  storeTimes(): Promise<Record<string, StoreTime>> }
  recent: { list(): Promise<RecentGame[]>; dismiss(gameId?: string): Promise<RecentGame[]> }
}
declare global { interface Window { lobby: LobbyAPI } }
