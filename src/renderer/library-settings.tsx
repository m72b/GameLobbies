// The library folders section of Settings: roots, scans and scan progress.

import { useCallback, useEffect, useRef, useState } from 'react'
import type { CatalogSystem, EmulatorCatalog, EmulatorProfile, IgnoredPath, LibraryRoot, LibraryRootKind, LocalScanProgress, LocalScanSummary, Settings, WatchStatus } from '../shared/types'
import { libraryRoots, scanSummaryLines } from '../shared/launchers'
import { watchLabel } from '../shared/rom-watch'
import { dateLocale, t } from '../shared/i18n'
import { T } from './language'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

export const formatDuration = (ms: number) => ms < 1000 ? t('folders.durationMs', { ms: String(ms) }) : t('folders.durationSeconds', { seconds: (ms / 1000).toFixed(1) })
const formatWhen = (time?: number) => time ? new Date(time).toLocaleString(dateLocale()) : t('folders.neverScanned')
const truncatePath = (path: string, max = 70) => path.length <= max ? path : path.slice(0, 24) + '…' + path.slice(path.length - (max - 25))
export const alreadyRunning = (text: string) => /scan is already running/i.test(text) ? t('folders.scanAlreadyRunning') : text

export function useLocalScan() {
  const [progress, setProgress] = useState<LocalScanProgress | null>(null)
  const [summary, setSummary] = useState<LocalScanSummary | null>(null)
  const [running, setRunning] = useState(false)
  useEffect(() => {
    const offProgress = window.lobby.roots.onProgress(next => { setRunning(next.phase !== 'done'); setProgress(next) })
    const offFinished = window.lobby.roots.onFinished(next => { setSummary(next); setProgress(null); setRunning(false) })
    return () => { offProgress(); offFinished() }
  }, [])
  const dismiss = useCallback(() => setSummary(null), [])
  return { progress, summary, running, dismiss, setSummary }
}
export type LocalScan = ReturnType<typeof useLocalScan>

function FullScanNotice({ notice, busy, onFullScan, onNotNow }: { notice: string; busy: boolean; onFullScan(): void; onNotNow(): void }) {
  return <div className="inline-warning inline-notice" role="status">
    <p>{notice}</p>
    <div className="settings-actions tight">
      <button type="button" className="primary-button" disabled={busy} onClick={onFullScan}>{t('folders.scanEverything')}</button>
      <button type="button" className="secondary-button" onClick={onNotNow}>{t('common.notNow')}</button>
    </div>
  </div>
}

const phaseLabels: Record<LocalScanProgress['phase'], string> = {
  get emulators() { return t('folders.phaseEmulators') },
  get games() { return t('folders.phaseGames') },
  get library() { return t('folders.phaseLibrary') },
  get done() { return t('folders.phaseDone') }
}

export function ScanProgress({ progress }: { progress: LocalScanProgress | null }) {
  return <div className="scan-progress" role="status" aria-live="polite">
    <div className="scan-bar"><span className={progress?.total ? '' : 'indeterminate'} style={progress?.total ? { width: Math.min(100, progress.processed / progress.total * 100) + '%' } : undefined} /></div>
    <div className="scan-line"><b>{progress ? phaseLabels[progress.phase] : t('folders.startingScan')}</b>{progress && progress.phase !== 'library' && progress.phase !== 'done' && <span>{progress.total ? t('folders.scanEntriesOf', { processed: String(progress.processed), total: String(progress.total) }) : t('folders.scanEntries', { processed: String(progress.processed) })}</span>}</div>
    {progress?.root && progress.phase !== 'library' && <div className="scan-path" title={progress.root}>{t('folders.scanRoot', { path: truncatePath(progress.root) })}</div>}
    {progress?.current && <div className="scan-path" title={progress.current}>{truncatePath(progress.current)}</div>}
  </div>
}

export function ScanSummary({ summary, busy, notNow, onClose, onOpenReview, onFullScan, onNotNow }: { summary: LocalScanSummary; busy: boolean; notNow: Set<string>; onClose(): void; onOpenReview?(): void; onFullScan(id: string): void; onNotNow(id: string): void }) {
  const problemRoots = summary.roots.filter(root => !root.ok || root.unreadable > 0 || !!root.warning)
  const noticeRoots = summary.roots.filter(root => root.ok && root.notice && !notNow.has(root.id))
  return <div className="scan-summary" role="status">
    <div className="card-heading"><h3>{t('folders.lastScan', { duration: formatDuration(summary.durationMs) })}</h3><button type="button" className="secondary-button" onClick={onClose}>{t('folders.dismiss')}</button></div>
    <div className="scan-counts">
      {scanSummaryLines(summary).map(([label, value]) => <div key={label}><span>{label}</span><b>{value}</b>{label === t('folders.sumNeedsReview') && summary.review > 0 && onOpenReview && <button type="button" className="link-button" onClick={onOpenReview}>{t('folders.openReview')}</button>}</div>)}
      <div><span>{t('folders.details')}</span><b>{t('folders.detailsText', { emulatorsUpdated: String(summary.emulators.updated), emulatorsUnavailable: String(summary.emulators.unavailable), gamesUpdated: String(summary.games.updated), gamesRemoved: String(summary.games.removedOrUninstalled), gamesFailed: String(summary.games.failed) })}{summary.games.removalsHeld > 0 ? ' · ' + t('folders.detailsHeld', { count: String(summary.games.removalsHeld) }) : ''}</b></div>
    </div>
    {problemRoots.map(root => <div className="inline-warning" key={root.id}>{t('folders.rootProblem', { path: root.path, problem: !root.ok ? (root.error || t('folders.couldNotBeRead')) : [root.unreadable > 0 ? t('folders.unreadableFolders', { count: root.unreadable }) : '', root.warning ?? ''].filter(Boolean).join(' · ') })}</div>)}
    {noticeRoots.map(root => <FullScanNotice key={'notice-' + root.id} notice={root.notice ?? ''} busy={busy} onFullScan={() => onFullScan(root.id)} onNotNow={() => onNotNow(root.id)} />)}
    {summary.unsupportedSamples.length > 0 && <details className="collapsible"><summary>{summary.games.skipped > summary.unsupportedSamples.length ? t('folders.skippedShown', { count: summary.unsupportedSamples.length }) : t('folders.skipped', { count: summary.unsupportedSamples.length })}</summary>
      <ul className="path-list">{summary.unsupportedSamples.map((item, index) => <li key={index} title={item}>{item}</li>)}</ul></details>}
  </div>
}

function RootList({ title, kind, hint, roots, watch, scanBusy, activeId, notNow, onChange, onRescan, onFullScan, onNotNow, onError }: { title: string; kind: LibraryRootKind; hint: string; roots: LibraryRoot[]; watch?: WatchStatus | null; scanBusy: boolean; activeId: string | null; notNow: Set<string>; onChange(next: LibraryRoot[]): void; onRescan(id: string): void; onFullScan(id: string): void; onNotNow(id: string): void; onError(text: string): void }) {
  const [path, setPath] = useState('')
  const [error, setError] = useState('')
  const [adding, setAdding] = useState(false)
  const [confirming, setConfirming] = useState<string | null>(null)
  const mine = libraryRoots(roots).filter(root => root.kind === kind)
  const label = kind === 'emulators' ? t('folders.emulatorFolderPath') : t('folders.gameFolderPath')
  const browse = async () => {
    try { const chosen = await window.lobby.roots.browse(kind); if (chosen) { setPath(chosen); setError('') } }
    catch (caught) { setError(errorText(caught, t('folders.couldNotOpenFolderPicker'))) }
  }
  const add = async () => {
    if (!path.trim()) return
    setAdding(true); setError('')
    try { onChange(await window.lobby.roots.add(kind, path.trim())); setPath('') }
    catch (caught) { setError(errorText(caught, t('folders.couldNotAddFolder'))) }
    finally { setAdding(false) }
  }
  const run = async (action: () => Promise<LibraryRoot[]>) => {
    try { onChange(await action()) } catch (caught) { onError(errorText(caught, t('folders.couldNotUpdateFolder'))) }
  }
  return <div className="settings-card">
    <h3>{title}</h3>
    <p className="muted-text">{hint}</p>
    <form className="root-add" onSubmit={event => { event.preventDefault(); void add() }}>
      <input aria-label={label} value={path} readOnly onClick={() => void browse()} placeholder={t('folders.chooseFolderWithBrowse')} title={t('folders.folderPickTitle')} spellCheck={false} aria-invalid={!!error} />
      <button type="button" className="secondary-button" onClick={() => void browse()}>{t('common.browse')}</button>
      <button type="submit" className="primary-button" disabled={adding || !path.trim()}>{t('common.add')}</button>
    </form>
    {error && <div className="form-error" role="alert">{error}</div>}
    {mine.length === 0 && <div className="empty-inline">{t('folders.noFoldersYet')}</div>}
    {mine.map(root => {
      const result = root.lastResult
      const watching = watchLabel(watch ?? null, root.id)
      const counts = result?.games ? [t('folders.countAdded', { count: String(result.games.added) }), t('folders.countUpdated', { count: String(result.games.updated) }), t('folders.countRemoved', { count: String(result.games.removedOrUninstalled) })].join(' · ') : result?.emulators ? [t('folders.countAdded', { count: String(result.emulators.added) }), t('folders.countUpdated', { count: String(result.emulators.updated) }), t('folders.countUnavailable', { count: String(result.emulators.unavailable) })].join(' · ') : ''
      return <div className={'root-row' + (root.enabled ? '' : ' disabled')} key={root.id}>
        <div className="root-main">
          <div className="root-path" title={root.path}>{root.path}</div>
          <div className="root-meta">
            <span className={'status-pill ' + (root.online ? 'ok' : 'warn')}>{root.online ? t('folders.online') : t('folders.offline')}</span>
            {!root.enabled && <span className="status-pill">{t('folders.disabled')}</span>}
            <span>{formatWhen(root.lastScanAt)}</span>
            {result && (result.ok
              ? <span>{counts}{result.unreadable > 0 ? ' · ' + t('folders.unreadableFolders', { count: result.unreadable }) : ''}{result.full ? ' · ' + t('folders.fullScan') : ''}</span>
              : <span className="text-warn">{t('folders.failed', { error: result.error || t('folders.couldNotBeRead') })}</span>)}
          </div>
          {watching && <div className="root-meta"><span className={'status-pill ' + watching.tone}>{watching.label}</span>{watching.reason && <span className="muted-text">{watching.reason}</span>}</div>}
          {result?.ok && result.warning && <div className="inline-warning">{result.warning}</div>}
          {result?.ok && result.notice && !notNow.has(root.id) && root.enabled && <FullScanNotice notice={result.notice} busy={scanBusy} onFullScan={() => onFullScan(root.id)} onNotNow={() => onNotNow(root.id)} />}
        </div>
        <label className="root-toggle"><input type="checkbox" checked={root.enabled} onChange={event => void run(() => window.lobby.roots.setEnabled(root.id, event.target.checked))} aria-label={t('folders.enableName', { name: root.path })} /> {t('folders.enabled')}</label>
        <button type="button" className="secondary-button" disabled={!root.enabled || scanBusy} onClick={() => onRescan(root.id)}>{activeId === root.id ? t('folders.scanning') : t('folders.rescan')}</button>
        {confirming === root.id
          ? <span className="confirm-group"><span>{t('folders.removeThisFolder')}</span><button type="button" className="secondary-button danger" onClick={() => { setConfirming(null); void run(() => window.lobby.roots.remove(root.id)) }}>{t('common.remove')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
          : <button type="button" className="secondary-button danger" onClick={() => setConfirming(root.id)}>{t('common.remove')}</button>}
      </div>
    })}
  </div>
}

export function LibraryFoldersSection({ scan, settings, onSave, onOpenReview, say }: { scan: LocalScan; settings?: Settings; onSave?(patch: Partial<Settings>): Promise<void>; onOpenReview(): void; say(text: string): void }) {
  const [roots, setRoots] = useState<LibraryRoot[]>([])
  const [watch, setWatch] = useState<WatchStatus | null>(null)
  useEffect(() => {
    const off = window.lobby.roots.onWatchChanged(setWatch)
    window.lobby.roots.watchStatus().then(setWatch).catch(() => undefined)
    return off
  }, [roots])
  const [loadError, setLoadError] = useState('')
  const [scanError, setScanError] = useState('')
  const [activeId, setActiveId] = useState<string | null>(null)
  const [notNow, setNotNow] = useState<Set<string>>(() => new Set())
  const hideNotice = (id: string) => setNotNow(current => new Set(current).add(id))
  const reload = useCallback(() => window.lobby.roots.list().then(next => { setRoots(next); setLoadError('') }).catch(caught => setLoadError(errorText(caught, t('folders.couldNotLoadFolders')))), [])
  useEffect(() => { void reload() }, [reload])
  const wasRunning = useRef(false)
  useEffect(() => { if (wasRunning.current && !scan.running) void reload(); wasRunning.current = scan.running }, [scan.running, reload])
  const rescan = async (id?: string, full = false) => {
    setScanError(''); setActiveId(id ?? 'all')
    setNotNow(current => { const next = new Set(current); if (id) next.delete(id); else next.clear(); return next })
    try { scan.setSummary(await window.lobby.roots.rescan(id, { full })); await reload() }
    catch (caught) { setScanError(alreadyRunning(errorText(caught, t('folders.scanFailed')))) }
    finally { setActiveId(null) }
  }
  const scanning = activeId !== null || scan.running
  const { progress } = scan
  return <>
    <div className="settings-card">
      <div className="card-heading"><div><h3>{t('folders.libraryFolders')}</h3><p>{t('folders.libraryFoldersHelp')}</p></div>
        <button type="button" className="primary-button" disabled={scanning || roots.length === 0} onClick={() => void rescan()} title={t('folders.scanAllTitle')}>{activeId === 'all' ? t('folders.scanning') : t('folders.scanAll')}</button></div>
      {loadError && <div className="form-error" role="alert">{loadError}</div>}
      {scanError && <div className="form-error" role="alert">{scanError}</div>}
      {scanning && <ScanProgress progress={progress} />}
      {settings && onSave && <div className="toggle-row"><div><b>{t('folders.watchFolders')}</b><small>{t('folders.watchFoldersHelp')}</small></div><input type="checkbox" aria-label={t('folders.watchFolders')} checked={settings.watchFolders} onChange={event => void onSave({ watchFolders: event.target.checked })} /></div>}
      {scan.summary && !scanning && <ScanSummary summary={scan.summary} busy={scanning} notNow={notNow} onClose={scan.dismiss} onOpenReview={onOpenReview} onFullScan={id => void rescan(id, true)} onNotNow={hideNotice} />}
    </div>
    <RootList title={t('folders.gameFolders')} kind="games" hint={t('folders.gameFoldersHint')} roots={roots} watch={watch} scanBusy={scanning} activeId={activeId} notNow={notNow} onChange={setRoots} onRescan={id => void rescan(id)} onFullScan={id => void rescan(id, true)} onNotNow={hideNotice} onError={say} />
    <RootList title={t('folders.emulatorFolders')} kind="emulators" hint={t('folders.emulatorFoldersHint')} roots={roots} scanBusy={scanning} activeId={activeId} notNow={notNow} onChange={setRoots} onRescan={id => void rescan(id)} onFullScan={id => void rescan(id, true)} onNotNow={hideNotice} onError={say} />
  </>
}

const blankProfile = (): EmulatorProfile => ({ id: crypto.randomUUID(), name: '', executable: '', args: '{rom}', romFolders: [], extensions: [], systems: [], enabled: true, source: 'manual' })

function EmulatorEditor({ initial, isNew, systems, onSaved, onCancel }: { initial: EmulatorProfile; isNew: boolean; systems: CatalogSystem[]; onSaved(list: EmulatorProfile[]): void; onCancel(): void }) {
  const [profile, setProfile] = useState(initial)
  const [extensions, setExtensions] = useState(initial.extensions.join(', '))
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const selected = profile.systems ?? []
  const toggleSystem = (id: string) => setProfile({ ...profile, systems: selected.includes(id) ? selected.filter(item => item !== id) : [...selected, id] })
  const browse = async () => {
    try { const chosen = await window.lobby.emulators.browseExecutable(); if (chosen) setProfile({ ...profile, executable: chosen }) }
    catch (caught) { setError(errorText(caught, t('folders.couldNotOpenFilePicker'))) }
  }
  const submit = async () => {
    setBusy(true); setError('')
    const list = extensions.split(/[\s,;]+/).map(item => item.trim().toLowerCase()).filter(Boolean).map(item => item.startsWith('.') ? item : '.' + item)
    try { onSaved(await window.lobby.emulators.save({ ...profile, name: profile.name.trim(), executable: profile.executable.trim(), extensions: list })) }
    catch (caught) { setError(errorText(caught, t('folders.emulatorNotSaved'))) }
    finally { setBusy(false) }
  }
  return <form className="emulator-editor" onSubmit={event => { event.preventDefault(); void submit() }}>
    <h4>{isNew ? t('folders.addEmulator') : t('folders.editName', { name: initial.name })}</h4>
    <label className="field-label">{t('folders.name')}<input value={profile.name} onChange={event => setProfile({ ...profile, name: event.target.value })} required /></label>
    <label className="field-label">{t('folders.executable')}<span className="inline-field"><input value={profile.executable} readOnly onClick={() => void browse()} placeholder={t('folders.emulatorExePlaceholder')} title={t('folders.executablePickTitle')} spellCheck={false} required /><button type="button" className="secondary-button" onClick={() => void browse()}>{t('common.browse')}</button></span></label>
    <label className="field-label">{t('folders.arguments')}<input value={profile.args} onChange={event => setProfile({ ...profile, args: event.target.value })} placeholder="{rom}" spellCheck={false} />{/* i18n-same */}
      <small className="chip-hint"><T id="folders.emulatorArgsHelp" tags={{ code: text => <code>{text}</code> }} /></small></label>
    <div className="field-label">{t('folders.systems')}
      <div className="chip-group" role="group" aria-label={t('folders.systemsThisEmulatorRuns')}>{systems.map(system => <button key={system.id} type="button" className={'chip ' + (selected.includes(system.id) ? 'active' : '')} aria-pressed={selected.includes(system.id)} onClick={() => toggleSystem(system.id)}>{system.name}</button>)}</div>
      {systems.length === 0 && <small className="chip-hint">{t('folders.systemListUnavailable')}</small>}</div>
    <label className="field-label">{t('folders.extensionsOptional')}<input value={extensions} onChange={event => setExtensions(event.target.value)} placeholder=".iso, .cue" spellCheck={false} />{/* i18n-same */}</label>
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="settings-actions"><button type="submit" className="primary-button" disabled={busy}>{busy ? t('common.saving') : t('common.save')}</button><button type="button" className="secondary-button" onClick={onCancel}>{t('common.cancel')}</button></div>
  </form>
}

export function EmulatorsSection({ scan, say }: { scan: LocalScan; say(text: string): void }) {
  const [emulators, setEmulators] = useState<EmulatorProfile[]>([])
  const [catalog, setCatalog] = useState<EmulatorCatalog | null>(null)
  const [ignored, setIgnored] = useState<IgnoredPath[]>([])
  const [editing, setEditing] = useState<{ profile: EmulatorProfile; isNew: boolean } | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [detecting, setDetecting] = useState(false)
  const [error, setError] = useState('')
  const reload = useCallback(() => Promise.all([
    window.lobby.emulators.list().then(setEmulators),
    window.lobby.emulators.ignored().then(setIgnored)
  ]).catch(caught => setError(errorText(caught, t('folders.couldNotLoadEmulators')))), [])
  useEffect(() => { void reload(); window.lobby.emulators.catalog().then(setCatalog).catch(() => undefined) }, [reload])
  const wasRunning = useRef(false)
  useEffect(() => { if (wasRunning.current && !scan.running) void reload(); wasRunning.current = scan.running }, [scan.running, reload])
  const systemName = (id: string) => catalog?.systems.find(system => system.id === id)?.name ?? id
  const act = async (action: () => Promise<unknown>, fallback: string) => {
    setError('')
    try { await action(); await reload() } catch (caught) { setError(errorText(caught, fallback)) }
  }
  const detect = async () => {
    setDetecting(true); setError('')
    try {
      const result = await window.lobby.emulators.scan()
      scan.setSummary(result)
      say(t('folders.emulatorsResult', { added: String(result.emulators.added), updated: String(result.emulators.updated), unavailable: String(result.emulators.unavailable) }))
      await reload()
    } catch (caught) { setError(alreadyRunning(errorText(caught, t('folders.emulatorScanFailed')))) }
    finally { setDetecting(false) }
  }
  return <>
    <div className="settings-card">
      <div className="card-heading"><div><h3>{t('folders.emulatorProfiles')}</h3><p>{t('folders.emulatorProfilesHelp')}</p></div>
        <div className="settings-actions tight"><button type="button" className="secondary-button" disabled={detecting || scan.running} onClick={() => void detect()}>{detecting ? t('folders.detecting') : t('folders.detectEmulators')}</button><button type="button" className="primary-button" onClick={() => setEditing({ profile: blankProfile(), isNew: true })}>{t('folders.addEmulatorManually')}</button></div></div>
      {error && <div className="form-error" role="alert">{error}</div>}
      {editing?.isNew && <EmulatorEditor initial={editing.profile} isNew systems={catalog?.systems ?? []} onSaved={list => { setEmulators(list); setEditing(null); say(t('folders.emulatorSaved')) }} onCancel={() => setEditing(null)} />}
      {emulators.length === 0 && <div className="empty-inline">{t('folders.noEmulatorsYet')}</div>}
      {emulators.map(profile => {
        const isEditing = !!editing && !editing.isNew && editing.profile.id === profile.id
        return <div className="emu-item" key={profile.id}>
          <div className={'emu-row' + (profile.enabled === false ? ' disabled' : '')}>
            <div className="root-main">
              <div className="emu-name"><b>{profile.name}</b>
                {profile.detectedAs && <span className="status-pill">{catalog?.emulators.find(item => item.id === profile.detectedAs)?.name ?? profile.detectedAs}</span>}
                <span className="status-pill">{profile.source === 'discovered' ? t('folders.discovered') : t('folders.manual')}</span>
                {profile.available === false && <span className="status-pill warn">{t('folders.notFound')}</span>}
                {profile.needsConfiguration && <span className="status-pill warn">{t('folders.needsSetup')}</span>}
              </div>
              <div className="root-path" title={profile.executable}>{profile.executable || t('folders.noExecutable')}</div>
              <div className="chip-group compact">{(profile.systems ?? []).length === 0 ? <span className="muted-text">{t('folders.noSystemsSelected')}</span> : (profile.systems ?? []).map(id => <span className="chip static" key={id}>{systemName(id)}</span>)}</div>
            </div>
            <label className="root-toggle"><input type="checkbox" checked={profile.enabled !== false} onChange={event => void act(() => window.lobby.emulators.save({ ...profile, enabled: event.target.checked }), t('folders.couldNotUpdateEmulator'))} aria-label={t('folders.enableName', { name: profile.name })} /> {t('folders.enabled')}</label>
            <button type="button" className="secondary-button" onClick={() => setEditing(isEditing ? null : { profile, isNew: false })}>{isEditing ? t('common.close') : t('common.edit')}</button>
            {confirming === profile.id
              ? <span className="confirm-group"><span>{profile.source === 'discovered' ? t('folders.removeDiscovered') : t('folders.removeThisEmulator')}</span><button type="button" className="secondary-button danger" onClick={() => { setConfirming(null); void act(() => window.lobby.emulators.remove(profile.id), t('folders.couldNotRemoveEmulator')) }}>{t('common.remove')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
              : <button type="button" className="secondary-button danger" onClick={() => setConfirming(profile.id)}>{t('common.remove')}</button>}
          </div>
          {isEditing && editing && <EmulatorEditor initial={editing.profile} isNew={false} systems={catalog?.systems ?? []} onSaved={list => { setEmulators(list); setEditing(null); say(t('folders.emulatorSaved')) }} onCancel={() => setEditing(null)} />}
        </div>
      })}
    </div>
    <div className="settings-card">
      <details className="collapsible"><summary>{t('folders.ignoredEmulators', { count: ignored.length })}</summary>
        <p className="muted-text">{t('folders.ignoredEmulatorsHelp')}</p>
        {ignored.length === 0 && <div className="empty-inline">{t('folders.nothingIgnored')}</div>}
        {ignored.map(item => <div className="root-row" key={item.path}><div className="root-main"><div className="root-path" title={item.path}>{item.path}</div><div className="root-meta"><span>{t('folders.ignoredWhen', { when: formatWhen(item.addedAt) })}</span></div></div><button type="button" className="secondary-button" onClick={() => void act(async () => setIgnored(await window.lobby.emulators.unignore(item.path)), t('folders.couldNotRestore'))}>{t('folders.restore')}</button></div>)}
      </details>
    </div>
  </>
}
