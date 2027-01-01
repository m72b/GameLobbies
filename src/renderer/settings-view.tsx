// Settings page and its sections.

import { Fragment, useEffect, useState } from 'react'
import { ArrowLeft, Blocks, CircleHelp, CircleUserRound, Cloud, FolderSearch, Gamepad2, Keyboard, KeyRound, Library, ListChecks, Paintbrush, Rocket, RotateCcw, Settings2, SlidersHorizontal, Star } from 'lucide-react'
import type { IgdbBulkProgress, IgnoredPath, MotionPreference, Settings, SettingsSection, SteamGridDbStyle, StoreId, StoreStatus } from '../shared/types'
import { steamGridDbStyles } from '../shared/types'
import { gridDensities, gridDensityLabels, type GridDensity } from '../shared/density'
import { LanguageRow } from './language'
import { t } from '../shared/i18n'
import { osPrefersReducedMotion } from './motion'
import { StoreIcon } from './store-icons'
import { EmulatorsSection, LibraryFoldersSection, useLocalScan } from './library-settings'
import { ReviewSection } from './review-panel'
import { LaunchersSection } from './launcher-settings'
import { UpdatesSection } from './updates-section'
import { AppearanceCard } from './appearance-card'
import { ControllerCard } from './controller-card'
import { ThemeRepository } from './theme-repository'
import { CollectionsSettings, type Collections } from './collections'
import { SaveBackupsSettings } from './save-backups-settings'
import { IgdbAttribution } from './igdb-details'
import { ApiKeysSection, KeyStatusLine, type ApiKeys } from './api-keys'
import { AccountsSection, type Accounts } from './accounts'
import type { Backloggd } from './backloggd'

// The names are compared and used as state by other files, so they stay English; what is shown comes from `sectionText`.
const sections = [
  ['Libraries', Library], // i18n-same
  ['Accounts', CircleUserRound], // i18n-same
  ['Library folders', FolderSearch], // i18n-same
  ['Emulators', Gamepad2], // i18n-same
  ['Custom launchers', Rocket], // i18n-same
  ['Review', ListChecks], // i18n-same
  ['API keys', KeyRound], // i18n-same
  ['Appearance', SlidersHorizontal], // i18n-same
  ['Startup and behavior', Settings2], // i18n-same
  ['Playtime and stats', Star], // i18n-same
  ['Collections', Blocks], // i18n-same
  ['Backup and sync', Cloud], // i18n-same
  ['Keyboard shortcuts', Keyboard], // i18n-same
  ['About and updates', CircleHelp] // i18n-same
] as const

type Section = typeof sections[number][0]

const sectionText: Record<Section, { label: string; description: string }> = {
  Libraries: { get label() { return t('settings.pageLibraries') }, get description() { return t('settings.pageLibrariesText') } },
  Accounts: { get label() { return t('settings.pageAccounts') }, get description() { return t('settings.pageAccountsText') } },
  'Library folders': { get label() { return t('settings.pageLibraryFolders') }, get description() { return t('settings.pageLibraryFoldersText') } },
  Emulators: { get label() { return t('settings.pageEmulators') }, get description() { return t('settings.pageEmulatorsText') } },
  'Custom launchers': { get label() { return t('settings.pageCustomLaunchers') }, get description() { return t('settings.pageCustomLaunchersText') } },
  Review: { get label() { return t('settings.pageReview') }, get description() { return t('settings.pageReviewText') } },
  'API keys': { get label() { return t('settings.pageApiKeys') }, get description() { return t('settings.pageApiKeysText') } },
  Appearance: { get label() { return t('settings.pageAppearance') }, get description() { return t('settings.pageAppearanceText') } },
  'Startup and behavior': { get label() { return t('settings.pageStartup') }, get description() { return t('settings.pageStartupText') } },
  'Playtime and stats': { get label() { return t('settings.pagePlaytime') }, get description() { return t('settings.pagePlaytimeText') } },
  Collections: { get label() { return t('settings.pageCollections') }, get description() { return t('settings.pageCollectionsText') } },
  'Backup and sync': { get label() { return t('settings.pageBackup') }, get description() { return t('settings.pageBackupText') } },
  'Keyboard shortcuts': { get label() { return t('settings.pageShortcuts') }, get description() { return t('settings.pageShortcutsText') } },
  'About and updates': { get label() { return t('settings.pageAbout') }, get description() { return t('settings.pageAboutText') } }
}

const sgdbStyleLabels: Record<SteamGridDbStyle, string> = {
  get alternate() { return t('settings.styleAlternate') },
  get blurred() { return t('settings.styleBlurred') },
  get white_logo() { return t('settings.styleWhiteLogo') },
  get material() { return t('settings.styleMaterial') },
  get no_logo() { return t('settings.styleNoLogo') }
}

const sectionIds: Record<SettingsSection, Section> = { updates: 'About and updates', 'cover-art': 'Appearance', metadata: 'Playtime and stats', 'api-keys': 'API keys', accounts: 'Accounts' } // i18n-same
const sectionAnchors: Partial<Record<SettingsSection, string>> = { 'cover-art': 'settings-cover-art', metadata: 'settings-metadata' }
export const anchorFor = (id: string | null) => id !== null && Object.prototype.hasOwnProperty.call(sectionAnchors, id) ? sectionAnchors[id as SettingsSection] : undefined
export const sectionFor = (id: string | null): Section | undefined => id !== null && Object.prototype.hasOwnProperty.call(sectionIds, id) ? sectionIds[id as SettingsSection] : undefined

function storeStatusText(store: StoreStatus) {
  if (!store.enabled) return t('settings.storeOff')
  if (store.error) return t('settings.storeCouldNotRead', { error: store.error })
  if (store.found === undefined) return t('settings.storeNotScanned')
  return store.found > 0 ? t('settings.storeDetected', { games: t('common.games', { count: store.found }) }) : t('settings.storeNotDetected')
}

function WikimediaToggle({ checked, onChange }: { checked: boolean; onChange(enabled: boolean): void }) {
  return <>
    <div className="toggle-row"><div><b>{t('settings.wikiTitle')}</b><small>{t('settings.wikiHelp')}</small></div><input type="checkbox" aria-label={t('settings.wikiLabel')} checked={checked} onChange={event => onChange(event.target.checked)} /></div>
    <p className="muted-text">{t('settings.wikiLookups')}</p>
  </>
}

function IgnoredPrograms({ say }: { say(text: string): void }) {
  const [ignored, setIgnored] = useState<IgnoredPath[]>([])
  const [busyPath, setBusyPath] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    void window.lobby.unknownGames.ignored().then(next => { if (live) setIgnored(next) }).catch(() => undefined)
    return () => { live = false }
  }, [])
  const askAgain = async (path: string) => {
    setBusyPath(path)
    try { setIgnored(await window.lobby.unknownGames.unignore(path)) }
    catch (error) { say(error instanceof Error ? error.message : t('settings.couldNotChange')) }
    finally { setBusyPath(null) }
  }
  if (ignored.length === 0) return null
  return <div className="unknown-ignored">
    <h4 className="settings-subtitle">{t('settings.ignoredTitle')}</h4>
    {ignored.map(item => <div className="root-row" key={item.path}>
      <div className="root-main"><div className="root-path" title={item.path}>{item.path}</div></div>
      <button type="button" className="secondary-button" disabled={busyPath === item.path} onClick={() => void askAgain(item.path)}>{t('settings.askAgain')}</button>
    </div>)}
  </div>
}

export type SettingsPage = Section
export const defaultPage: SettingsPage = 'Libraries' // i18n-same

export function SettingsView({ settings, onSettings, collections, say, keys, accounts, backloggd, onRunSetup, page: section, onPage: setSection, anchor, onAnchorDone, onClose }: {
  settings: Settings
  onSettings(next: Settings): void
  collections: Collections
  say(text: string): void
  keys: ApiKeys
  accounts: Accounts
  backloggd: Backloggd
  onRunSetup(): void
  page: SettingsPage
  onPage(page: SettingsPage): void
  anchor?: string
  onAnchorDone(): void
  onClose(): void
}) {
  const [osReduced, setOsReduced] = useState(osPrefersReducedMotion)
  useEffect(() => {
    let media: MediaQueryList | null = null
    try { media = window.matchMedia('(prefers-reduced-motion: reduce)') } catch { return }
    const change = () => setOsReduced(media!.matches)
    media.addEventListener?.('change', change)
    return () => media!.removeEventListener?.('change', change)
  }, [])
  const setSettings = onSettings
  const localScan = useLocalScan()
  const [themeUrl, setThemeUrl] = useState('')
  const [busy, setBusy] = useState(false)
  const [stores, setStores] = useState<StoreStatus[]>([])
  const [sgdbFetching, setSgdbFetching] = useState(false)
  const [igdbProgress, setIgdbProgress] = useState<IgdbBulkProgress | null>(null)

  useEffect(() => {
    const offIgdb = window.lobby.igdb.onProgress(setIgdbProgress)
    void Promise.all([
      window.lobby.library.stores().then(setStores).catch(() => undefined),
      window.lobby.igdb.progress().then(next => { if (next.total > 0 || next.running) setIgdbProgress(next) }).catch(() => undefined)
    ])
    return () => offIgdb()
  }, [])
  useEffect(() => {
    if (!anchor) return
    const frame = requestAnimationFrame(() => { document.getElementById(anchor)?.scrollIntoView({ block: 'start' }); onAnchorDone() })
    return () => cancelAnimationFrame(frame)
  }, [anchor, section, onAnchorDone])

  const igdbConfigured = keys.igdb.configured
  const sgdbKeySet = keys.sgdb.keySet
  const fetchAllIgdb = async () => {
    try { setIgdbProgress(await window.lobby.igdb.fetchAll()) }
    catch (error) { say(error instanceof Error ? error.message : t('settings.igdbStartFailed')) }
  }
  const toggleSgdbStyle = (style: SteamGridDbStyle) => {
    const current = settings.steamGridDbStyles
    void save({ steamGridDbStyles: current.includes(style) ? current.filter(item => item !== style) : [...current, style] })
  }
  const fetchSgdbCovers = async () => {
    setSgdbFetching(true)
    try {
      const result = await window.lobby.steamGridDb.fetchMissing()
      say(t('settings.coversAdded', { count: result.updated }) + ' · ' + t('settings.notFoundCount', { count: result.notFound }) + (result.errors.length ? ' · ' + result.errors[0] : ''))
    } catch (error) { say(error instanceof Error ? error.message : t('settings.coverFetchFailed')) }
    finally { setSgdbFetching(false) }
  }
  const save = async (patch: Partial<Settings>) => {
    try { setSettings(await window.lobby.settings.save(patch)) }
    catch (error) { say(error instanceof Error ? error.message : t('settings.saveFailed')) }
  }
  const doTheme = async () => {
    setBusy(true)
    try {
      const next = await window.lobby.theme.load(themeUrl.trim())
      setSettings(next)
      say(t('settings.themeLoaded', { name: next.theme.name }))
    } catch (error) { say(error instanceof Error ? error.message : t('settings.themeLoadFailed')) }
    finally { setBusy(false) }
  }
  const resetTheme = async () => {
    const next = await window.lobby.theme.reset()
    setSettings(next)
    setThemeUrl('')
    say(t('settings.themeRestored'))
  }
  const exportBackup = async () => {
    const path = await window.lobby.backup.export()
    if (path) say(t('settings.backupSaved', { path }))
  }
  const importBackup = async () => say(t('settings.backupImported', { count: await window.lobby.backup.import() }))
  const toggleStore = (id: StoreId, enabled: boolean) => {
    const current = settings.disabledStores ?? []
    const next = enabled ? current.filter(item => item !== id) : [...current.filter(item => item !== id), id]
    setStores(list => list.map(store => store.id === id ? { ...store, enabled } : store))
    void save({ disabledStores: next })
  }
  const scanLibraries = async () => {
    try {
      const result = await window.lobby.library.scan()
      say(result.errors?.length ? t('settings.scanImported', { count: result.imported || 0, error: result.errors[0] }) : t('settings.scanComplete', { count: result.total }))
    } catch (error) { say(error instanceof Error ? error.message : t('settings.scanFailed')) }
    finally { window.lobby.library.stores().then(setStores).catch(() => undefined) }
  }
  const resetPlaytime = async () => {
    await window.lobby.library.resetPlaytime()
    say(t('settings.playtimeReset'))
  }

  return <div className="settings-view">
    <header className="settings-head" data-tauri-drag-region="deep">
      <button className="back-button" onClick={onClose} aria-label={t('settings.backToLibrary')} title={t('settings.backTitle')}><ArrowLeft size={16} /></button>
      <div className="brand">{t('common.settings')}</div>
    </header>
    <div className="settings-layout">
      <nav className="settings-nav" aria-label={t('settings.sections')}>
        <div className="settings-nav-label">{t('settings.preferences')}</div>
        {sections.map(([name, Icon]) => <button key={name} title={sectionText[name].label} className={section === name ? 'selected' : ''} aria-current={section === name ? 'page' : undefined} onClick={() => setSection(name)}><Icon size={16} strokeWidth={1.5} /><span>{sectionText[name].label}</span></button>)}
      </nav>
      <main className="settings-content" key={section}>
        <h1>{sectionText[section].label}</h1>
        <p className="settings-description">{sectionText[section].description}</p>

        {section === 'Libraries' && <>
          <div className="settings-card">
            <h3>{t('settings.detectedStores')}</h3>
            <p className="muted-text">{t('settings.detectedStoresHelp')}</p>
            {stores.map(store => <Fragment key={store.id}>
              <div className="toggle-row store-row">
                <span className="store-badge small"><StoreIcon store={store.name} /></span>
                <div><b>{store.name}</b><small className={store.error ? 'store-error' : ''}>{storeStatusText(store)}</small></div>
                <input type="checkbox" aria-label={t('settings.scanStore', { name: store.name })} checked={store.enabled} onChange={event => toggleStore(store.id, event.target.checked)} />
              </div>
              {store.id === 'steam' && <KeyStatusLine id="steam" keys={keys} />}
            </Fragment>)}
            <div className="settings-actions"><button className="primary-button" onClick={() => void scanLibraries()}><Library size={16} /> {t('settings.scanLibraries')}</button></div>
          </div>
          <div className="settings-card"><div className="toggle-row"><div><b>{t('settings.onlyInstalled')}</b><small>{t('settings.onlyInstalledHelp')}</small></div><input type="checkbox" checked={settings.showOnlyInstalled} onChange={event => void save({ showOnlyInstalled: event.target.checked })} /></div><div className="toggle-row"><div><b>{t('settings.minimizeOnLaunch')}</b><small>{t('settings.minimizeOnLaunchHelp')}</small></div><input type="checkbox" checked={settings.minimizeOnLaunch} onChange={event => void save({ minimizeOnLaunch: event.target.checked })} /></div></div>
          <label className="setting-row">{t('settings.scanInterval')}<select value={settings.scanIntervalHours} onChange={event => void save({ scanIntervalHours: +event.target.value })}><option value={0}>{t('settings.intervalManual')}</option><option value={6}>{t('settings.intervalSixHours')}</option><option value={12}>{t('settings.intervalTwelveHours')}</option><option value={24}>{t('settings.intervalDaily')}</option></select></label>
        </>}

        {section === 'Library folders' && <LibraryFoldersSection scan={localScan} settings={settings} onSave={save} onOpenReview={() => setSection('Review')} say={say} />} {/* i18n-same */}
        {section === 'Emulators' && <EmulatorsSection scan={localScan} say={say} />}
        {section === 'Custom launchers' && <LaunchersSection scan={localScan} say={say} />}
        {section === 'Review' && <ReviewSection say={say} />}
        {section === 'API keys' && <><div className="settings-card"><h3>{t('settings.noKeyNeeded')}</h3><WikimediaToggle checked={settings.wikimediaEnabled} onChange={enabled => void save({ wikimediaEnabled: enabled })} /></div><ApiKeysSection keys={keys} /></>}
        {section === 'Accounts' && <AccountsSection accounts={accounts} backloggd={backloggd} onRunSetup={onRunSetup} />}

        {section === 'Appearance' && <>
          <div className="settings-card">
            <h3>{t('settings.libraryAppearance')}</h3>
            <LanguageRow value={settings.language} onChange={language => void save({ language })} />
            <label className="setting-row">{t('settings.posterWidth')} <span>{settings.posterWidth}px</span><input type="range" min="120" max="250" value={settings.posterWidth} onChange={event => void save({ posterWidth: +event.target.value })} /></label> {/* i18n-same */}
            <div className="toggle-row"><div><b>{t('settings.storeBadges')}</b><small>{t('settings.storeBadgesHelp')}</small></div><input type="checkbox" checked={settings.showBadges} onChange={event => void save({ showBadges: event.target.checked })} /></div>
            <div className="toggle-row"><div><b>{t('settings.animations')}</b><small>{t('settings.animationsHelp')}</small></div><input type="checkbox" checked={settings.animations} onChange={event => void save({ animations: event.target.checked })} /></div>
            <label className="setting-row"><span><b>{t('settings.reduceMotion')}</b><small className="setting-help">{t('settings.reduceMotionHelp')}</small></span><select value={settings.motion} aria-label={t('settings.reduceMotion')} onChange={event => void save({ motion: event.target.value as MotionPreference })}><option value="full">{t('settings.motionFull')}</option><option value="system">{t('settings.motionSystem')}</option><option value="reduced">{t('settings.motionReduced')}</option><option value="off">{t('settings.motionOff')}</option></select></label>
            {settings.motion === 'system' && osReduced && <p className="setting-note" role="note">{t('settings.motionWindowsOff')}</p>}
            <label className="setting-row"><span><b>{t('settings.gridDensity')}</b><small className="setting-help">{t('settings.gridDensityHelp')}</small></span><select value={settings.gridDensity} aria-label={t('settings.gridDensity')} onChange={event => void save({ gridDensity: event.target.value as GridDensity })}>{gridDensities.map(item => <option key={item} value={item}>{gridDensityLabels[item]}</option>)}</select></label>
          </div>
          <AppearanceCard settings={settings} onSettings={setSettings} say={say} />
          <ControllerCard settings={settings} onSave={patch => void save(patch)} say={say} />
          <div className="settings-card" id="settings-cover-art">
          <div className="sgdb-card plain">
            <h3>{t('settings.coverArt')}</h3>
            <p>{t('settings.coverArtHelp')}</p>
            <KeyStatusLine id="steamgriddb" keys={keys} />
            <div className="toggle-row"><div><b>{t('settings.fetchAfterScan')}</b><small>{t('settings.fetchAfterScanHelp')}</small></div><input type="checkbox" checked={settings.steamGridDbAutoFetch} onChange={event => void save({ steamGridDbAutoFetch: event.target.checked })} /></div>
            <button className="secondary-button" disabled={!sgdbKeySet || sgdbFetching} onClick={() => void fetchSgdbCovers()}>{sgdbFetching ? t('settings.fetchingCovers') : t('settings.fetchCoversNow')}</button>
          </div>
          </div>
          <div className="settings-card">
            <h3>{t('settings.coverPreferences')}</h3>
            <p className="muted-text">{t('settings.coverPreferencesHelp')}</p>
            <div className="chip-group" role="group" aria-label={t('settings.coverStyles')}>{steamGridDbStyles.map(style => <button key={style} type="button" className={'chip ' + (settings.steamGridDbStyles.includes(style) ? 'active' : '')} aria-pressed={settings.steamGridDbStyles.includes(style)} onClick={() => toggleSgdbStyle(style)}>{sgdbStyleLabels[style]}</button>)}</div>
            <small className="chip-hint">{t('settings.noneSelected')}</small>
            <div className="toggle-row"><div><b>{t('settings.includeAnimated')}</b></div><input type="checkbox" checked={settings.steamGridDbAnimated} onChange={event => void save({ steamGridDbAnimated: event.target.checked })} /></div>
            <div className="toggle-row"><div><b>{t('settings.includeNsfw')}</b></div><input type="checkbox" checked={settings.steamGridDbNsfw} onChange={event => void save({ steamGridDbNsfw: event.target.checked })} /></div>
            <div className="toggle-row"><div><b>{t('settings.includeHumor')}</b></div><input type="checkbox" checked={settings.steamGridDbHumor} onChange={event => void save({ steamGridDbHumor: event.target.checked })} /></div>
          </div>
          <div className="settings-card">
            <h3>{t('settings.themes')}</h3><p className="muted-text settings-subhead">{t('settings.remoteTheme')}</p><p>{t('settings.remoteThemeHelp')}</p>
            <label className="field-label">{t('settings.themeUrl')}<input value={themeUrl || settings.themeUrl || ''} onChange={event => setThemeUrl(event.target.value)} placeholder="https://example.com/my-theme.json" /></label>
            <div className="settings-actions"><button className="primary-button" disabled={busy || !themeUrl.trim()} onClick={() => void doTheme()}><Paintbrush size={16} />{busy ? t('common.loading') : t('settings.loadTheme')}</button><button className="secondary-button" onClick={() => void resetTheme()}><RotateCcw size={16} /> {t('settings.resetToDefault')}</button></div>
            {settings.themeName && settings.themeUrl && <div className="remote-tag">{t('settings.remoteThemeTag', { name: settings.themeName })}</div>}
          </div>
          <ThemeRepository settings={settings} onSettings={setSettings} say={say} />
        </>}

        {section === 'Startup and behavior' && <div className="settings-card">
          <div className="toggle-row"><div><b>{t('settings.launchOnBoot')}</b><small>{t('settings.launchOnBootHelp')}</small></div><input type="checkbox" aria-label={t('settings.launchOnBoot')} checked={settings.launchOnBoot} onChange={event => void save({ launchOnBoot: event.target.checked })} /></div>
          <div className="toggle-row"><div><b>{t('settings.minimizeToTray')}</b><small>{t('settings.minimizeToTrayHelp')}</small></div><input type="checkbox" aria-label={t('settings.minimizeToTray')} checked={settings.minimizeToTray} onChange={event => void save({ minimizeToTray: event.target.checked })} /></div>
          <div className="toggle-row"><div><b>{t('settings.closeToTray')}</b><small>{t('settings.closeToTrayHelp')}</small></div><input type="checkbox" aria-label={t('settings.closeToTray')} checked={settings.closeToTray} onChange={event => void save({ closeToTray: event.target.checked })} /></div>
        </div>}

        {section === 'Playtime and stats' && <>
          <div className="settings-card">
            <h3>{t('settings.playtime')}</h3>
            <div className="toggle-row"><div><b>{t('settings.trackPlaytime')}</b><small>{t('settings.trackPlaytimeHelp')}</small></div><input type="checkbox" checked={settings.tracking} onChange={event => void save({ tracking: event.target.checked })} /></div>
            <div className="toggle-row"><div><b>{t('settings.detectExternal')}</b><small>{t('settings.detectExternalHelp')}</small></div><input type="checkbox" checked={settings.detectExternalLaunches} disabled={!settings.tracking} onChange={event => void save({ detectExternalLaunches: event.target.checked })} /></div>
            <div className="toggle-row"><div><b>{t('settings.askUnknown')}</b><small>{t('settings.askUnknownHelp')}</small></div><input type="checkbox" aria-label={t('settings.askUnknown')} checked={settings.suggestUnknownGames} disabled={!settings.tracking || !settings.detectExternalLaunches} onChange={event => void save({ suggestUnknownGames: event.target.checked })} /></div>
            <IgnoredPrograms say={say} />
            <div className="toggle-row"><div><b>{t('settings.backlogToPlaying')}</b><small>{t('settings.backlogToPlayingHelp')}</small></div><input type="checkbox" aria-label={t('settings.backlogToPlaying')} checked={settings.backlogAutoPlaying} disabled={!settings.tracking} onChange={event => void save({ backlogAutoPlaying: event.target.checked })} /></div>
            <button className="secondary-button" onClick={() => void resetPlaytime()}>{t('settings.resetPlaytimeStats')}</button>
          </div>
          <div className="settings-card">
            <h3>{t('settings.achievements')}</h3>
            <div className="toggle-row"><div><b>{t('settings.achievementNotice')}</b><small>{t('settings.achievementNoticeHelp')}</small></div><input type="checkbox" aria-label={t('settings.achievementNotice')} checked={settings.achievementNotifications !== false} onChange={event => void save({ achievementNotifications: event.target.checked })} /></div>
            <p className="muted-text">{t('settings.achievementsConnect')}</p>
            <KeyStatusLine id="retroachievements" keys={keys} />
          </div>
          <div className="settings-card" id="settings-metadata">
          <div className="sgdb-card plain">
            <h3>{t('settings.builtInDetails')}</h3>
            <WikimediaToggle checked={settings.wikimediaEnabled} onChange={enabled => void save({ wikimediaEnabled: enabled })} />
          </div>
          </div>
          <div className="settings-card">
          <div className="sgdb-card plain">
            <h3>{t('settings.metadataProvider')}</h3>
            <p className="muted-text">{t('settings.metadataProviderHelp')}</p>
            <KeyStatusLine id="igdb" keys={keys} />
            <h4 className="settings-subtitle">{t('settings.wholeLibrary')}</h4>
            <p className="muted-text">{t('settings.wholeLibraryHelp')}</p>
            <div className="settings-actions">
              <button className="secondary-button" disabled={!igdbConfigured || !!igdbProgress?.running} onClick={() => void fetchAllIgdb()}>{igdbProgress?.running ? t('settings.fetching') : t('settings.fetchAllMetadata')}</button>
              {igdbProgress?.running && <button className="secondary-button" onClick={() => void window.lobby.igdb.cancelFetchAll()}>{t('common.cancel')}</button>}
            </div>
            {igdbProgress && <div className="sgdb-status igdb-progress" role="status">
              {(igdbProgress.running ? t('settings.igdbFetching', { done: igdbProgress.done, total: igdbProgress.total }) : t('settings.igdbDone', { done: igdbProgress.done, total: igdbProgress.total })) + ' · ' + t('settings.foundCount', { count: igdbProgress.updated }) + ' · ' + t('settings.notFoundCount', { count: igdbProgress.notFound }) + (igdbProgress.failed ? ' · ' + t('settings.failedCount', { count: igdbProgress.failed }) : '') + (igdbProgress.message ? ' · ' + igdbProgress.message : '')}
            </div>}
            <div className="igdb-links"><IgdbAttribution /></div>
          </div>
          </div>
          <div className="settings-card">
            <h3>{t('settings.coversAndCache')}</h3>
            <p className="muted-text">{t('settings.coversAndCacheHelp')}</p>
            <div className="feature-row"><span>{t('settings.defaultArtwork')}</span><span>{t('settings.posterRatio')}</span></div>
            <div className="feature-row"><span>{t('settings.coverCache')}</span><span className="status-pill">{t('settings.storedLocally')}</span></div>
            <div className="feature-row"><span>{t('settings.customCovers')}</span><span className="status-pill">{t('settings.userDataFolder')}</span></div>
          </div>
        </>}

        {section === 'Collections' && <CollectionsSettings collections={collections} say={say} />}

        {section === 'Backup and sync' && <>
          <div className="settings-card">
            <h3>{t('settings.localBackup')}</h3><p>{t('settings.localBackupHelp')}</p>
            <div className="settings-actions"><button className="primary-button" onClick={() => void exportBackup()}>{t('settings.exportLibrary')}</button><button className="secondary-button" onClick={() => void importBackup()}>{t('settings.importBackup')}</button></div>
          </div>
          <SaveBackupsSettings say={say} />
        </>}

        {section === 'Keyboard shortcuts' && <div className="settings-card shortcuts">
          {[
            ['Ctrl + K', t('settings.shortcutSearch')], ['Ctrl + ,', t('settings.shortcutSettings')], [t('settings.keyEnter'), t('settings.shortcutLaunch')], [t('settings.keyEscape'), t('settings.shortcutClose')], // i18n-same
            [t('settings.keyArrows'), t('settings.shortcutMove')], [t('settings.keyRightClick'), t('settings.shortcutMenu')]
          ].map(([key, action]) => <div className="feature-row" key={key}><kbd>{key}</kbd><span>{action}</span></div>)}
        </div>}

        {section === 'About and updates' && <UpdatesSection autoCheck={settings.autoCheckUpdates} onAutoCheckChange={enabled => void save({ autoCheckUpdates: enabled })} />}
      </main>
    </div>
  </div>
}
