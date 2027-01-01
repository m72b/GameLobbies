// The Launchers section of Settings. New launchers with a program default to open-first.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { FolderPlus, ImagePlus } from 'lucide-react'
import type { CustomLauncher, Game, LauncherInput, LauncherStartMode, LauncherTargetKind, LibraryRoot } from '../shared/types'
import { LAUNCHER_ICONS, LAUNCHER_SWATCHES, TARGET_KIND_ORDER, TARGET_PLACEHOLDER, canScanFolders, formatArgv, isHexColor, isLabelOnly, kindLabel, kindsForMode, launcherKinds, launcherRoots, opensFirst, previewArgv, routeLauncherId, sampleTarget, startModeOf, toggleKind } from '../shared/launchers'
import { dateLocale, t } from '../shared/i18n'
import { LauncherIcon } from './launcher-icon'
import { T } from './language'
import { ScanProgress, ScanSummary, alreadyRunning, type LocalScan } from './library-settings'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback
const fileName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path
const formatWhen = (time?: number) => time ? new Date(time).toLocaleString(dateLocale()) : t('folders.neverScanned')
const kindHints: Record<LauncherTargetKind, string> = {
  get file() { return t('folders.hintFile') },
  get folder() { return t('folders.hintFolder') },
  get identifier() { return t('folders.hintIdentifier') }
}

interface Draft extends LauncherInput {
  executablePath: string
  workingDirPath: string
}

const blankDraft = (): Draft => ({ name: '', iconKind: 'builtin', iconValue: 'gamepad-2', color: LAUNCHER_SWATCHES[0], argsTemplate: TARGET_PLACEHOLDER, targetKinds: ['file'], workingDir: 'executable', noProgram: false, startMode: 'openFirst', executablePath: '', workingDirPath: '' })
const draftOf = (launcher: CustomLauncher): Draft => ({ id: launcher.id, name: launcher.name, iconKind: launcher.iconKind, iconValue: launcher.iconValue, color: launcher.color, argsTemplate: launcher.argsTemplate, targetKinds: launcherKinds(launcher), workingDir: launcher.workingDir ? 'folder' : 'executable', noProgram: isLabelOnly(launcher), startMode: isLabelOnly(launcher) ? undefined : startModeOf(launcher), executablePath: launcher.executable, workingDirPath: launcher.workingDir ?? '' })
const startModes: Array<{ mode: LauncherStartMode; label: string; hint: string }> = [
  { mode: 'openFirst', get label() { return t('folders.modeOpenFirst') }, get hint() { return t('folders.modeOpenFirstHint') } },
  { mode: 'through', get label() { return t('folders.modeThrough') }, get hint() { return t('folders.modeThroughHint') } }
]

function LauncherEditor({ initial, gameCount, onSaved, onCancel }: { initial: Draft; gameCount: number; onSaved(list: CustomLauncher[]): void; onCancel(): void }) {
  const [draft, setDraft] = useState(initial)
  const [hex, setHex] = useState(initial.color)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const isNew = !initial.id
  const mode: LauncherStartMode = draft.startMode ?? 'openFirst'
  const set = (patch: Partial<Draft>) => setDraft(current => ({ ...current, ...patch }))
  const pick = async (action: () => Promise<void>, fallback: string) => {
    setError('')
    try { await action() } catch (caught) { setError(errorText(caught, fallback)) }
  }
  const browseExe = () => pick(async () => { const chosen = await window.lobby.launchers.browseExecutable(mode); if (chosen) set({ executablePath: chosen, useExecutablePick: true, noProgram: false }) }, t('folders.couldNotOpenFilePicker'))
  const browseFolder = () => pick(async () => { const chosen = await window.lobby.launchers.browseFolder(); if (chosen) set({ workingDir: 'folder', workingDirPath: chosen, useFolderPick: true }) }, t('folders.couldNotOpenFolderPicker'))
  const chooseIcon = () => pick(async () => { const name = await window.lobby.launchers.chooseIcon(); if (name) set({ iconKind: 'image', iconValue: name }) }, t('folders.couldNotUseImage'))
  const noProgram = !!draft.noProgram
  const through = !noProgram && mode === 'through'
  const shownKinds = noProgram ? draft.targetKinds : kindsForMode(draft.targetKinds, mode)
  const argv = useMemo(() => previewArgv(draft.argsTemplate, sampleTarget(draft.targetKinds[0] ?? 'file')), [draft.argsTemplate, draft.targetKinds])
  const program = draft.executablePath ? fileName(draft.executablePath) : 'launcher.exe'
  const commandScript = draft.executablePath.toLowerCase().endsWith('.cmd')
  const colorOk = isHexColor(draft.color)
  const programLocked = !isNew && gameCount > 0
  const submit = async () => {
    if (!colorOk) { setError(t('folders.enterColour')); return }
    if (!noProgram && draft.workingDir === 'folder' && !draft.workingDirPath) { setError(t('folders.chooseWorkingFolder')); return }
    setBusy(true); setError('')
    const input: LauncherInput = noProgram
      ? { id: draft.id, name: draft.name.trim(), iconKind: draft.iconKind, iconValue: draft.iconValue, color: draft.color, argsTemplate: '', targetKinds: draft.targetKinds, workingDir: 'executable', noProgram: true }
      : { id: draft.id, name: draft.name.trim(), iconKind: draft.iconKind, iconValue: draft.iconValue, color: draft.color, argsTemplate: draft.argsTemplate, targetKinds: shownKinds, workingDir: draft.workingDir, useExecutablePick: !!draft.useExecutablePick, useFolderPick: draft.workingDir === 'folder' && !!draft.useFolderPick, startMode: mode }
    try { onSaved(await window.lobby.launchers.save(input)) }
    catch (caught) { setError(errorText(caught, t('folders.launcherNotSaved'))) }
    finally { setBusy(false) }
  }
  return <form className="emulator-editor launcher-editor" onSubmit={event => { event.preventDefault(); void submit() }}>
    <h4>{isNew ? t('folders.addLauncherTitle') : t('folders.editName', { name: initial.name })}</h4>
    <label className="field-label">{t('folders.name')}<input value={draft.name} onChange={event => set({ name: event.target.value })} maxLength={64} placeholder={t('folders.launcherNamePlaceholder')} required /></label>

    <div className="field-label">{t('folders.icon')}
      <div className="launcher-icon-grid" role="group" aria-label={t('folders.builtInIcons')}>
        {LAUNCHER_ICONS.map(name => <button key={name} type="button" className={'launcher-icon-choice' + (draft.iconKind === 'builtin' && draft.iconValue === name ? ' active' : '')} aria-pressed={draft.iconKind === 'builtin' && draft.iconValue === name} title={name} onClick={() => set({ iconKind: 'builtin', iconValue: name })}>
          <LauncherIcon launcher={{ iconKind: 'builtin', iconValue: name, color: colorOk ? draft.color : 'currentColor', name }} size={18} />
        </button>)}
      </div>
      <span className="inline-field">
        <button type="button" className="secondary-button" onClick={() => void chooseIcon()}><ImagePlus size={16} /> {t('folders.useAnImage')}</button>
        {draft.iconKind === 'image' && <span className="launcher-icon-current"><LauncherIcon launcher={{ ...draft, name: draft.name }} size={22} /> {t('folders.yourImage')}</span>}
      </span>
      <small className="chip-hint">{t('folders.iconHelp')}</small>
    </div>

    <div className="field-label">{t('folders.colour')}
      <span className="inline-field launcher-colors">
        {LAUNCHER_SWATCHES.map(color => <button key={color} type="button" className={'launcher-swatch' + (draft.color.toLowerCase() === color ? ' active' : '')} style={{ background: color }} aria-label={t('folders.colourName', { color })} aria-pressed={draft.color.toLowerCase() === color} onClick={() => { set({ color }); setHex(color) }} />)}
        <input className="launcher-hex" value={hex} onChange={event => { setHex(event.target.value); set({ color: event.target.value.trim() }) }} aria-label={t('folders.colourAsHex')} aria-invalid={!colorOk} maxLength={7} spellCheck={false} />
      </span>
      {!colorOk && <small className="chip-hint text-warn">{t('folders.useHexColour')}</small>}
    </div>

    <label className="field-label">{t('folders.programOptional')}<span className="inline-field"><input value={noProgram ? '' : draft.executablePath} readOnly onClick={() => { if (!programLocked) void browseExe() }} placeholder={noProgram ? t('folders.noProgramPlaceholder') : t('folders.chooseProgramWithBrowse')} title={t('folders.programPickTitle')} spellCheck={false} disabled={programLocked && noProgram} />
      <button type="button" className="secondary-button" disabled={programLocked && noProgram} onClick={() => void browseExe()}>{t('common.browse')}</button>
      {!noProgram && <button type="button" className="secondary-button" disabled={programLocked} onClick={() => set({ noProgram: true, executablePath: '', useExecutablePick: false, argsTemplate: '', workingDir: 'executable' })}>{t('folders.noProgram')}</button>}</span>
      <small className="chip-hint">{t('folders.programHelp')}{programLocked ? ' ' + t('folders.programLocked') : ''}</small></label>

    {!noProgram && <div className="field-label">{t('folders.whenYouPlay')}
      <div className="launcher-modes" role="radiogroup" aria-label={t('folders.whenYouPlay')}>
        {startModes.map(option => <label key={option.mode} className={'launcher-mode' + (mode === option.mode ? ' active' : '')}>
          <input type="radio" name="launcher-start-mode" value={option.mode} checked={mode === option.mode} onChange={() => set({ startMode: option.mode, targetKinds: kindsForMode(draft.targetKinds, option.mode) })} />
          <span><b>{option.label}</b><small>{option.hint}</small></span>
        </label>)}
      </div>
      <small className="chip-hint">{t('folders.changingAsksConfirm')}</small>
    </div>}

    <div className="field-label">{t('folders.eachGameMayUse')}
      <div className="chip-group" role="group" aria-label={t('folders.whatEachGameMayUse')}>
        {TARGET_KIND_ORDER.filter(kind => noProgram || through || kind !== 'identifier').map(kind => { const on = shownKinds.includes(kind); return <button key={kind} type="button" role="checkbox" aria-checked={on} className={'chip ' + (on ? 'active' : '')} onClick={() => set({ targetKinds: toggleKind(shownKinds, kind) })}>{kindLabel(kind)}</button> })}
      </div>
      <small className="chip-hint">{shownKinds.map(kind => t('folders.kindHint', { kind: kindLabel(kind), hint: kindHints[kind] })).join('. ')}. {t('folders.kindsNeedOne')}{noProgram ? ' ' + t('folders.kindsNoProgram') : ''}{!noProgram && !through ? ' ' + t('folders.kindsFromFile') : ''}</small>
    </div>

    {through && <>
      <label className="field-label">{t('folders.arguments')}<input value={draft.argsTemplate} onChange={event => set({ argsTemplate: event.target.value })} placeholder={TARGET_PLACEHOLDER} spellCheck={false} maxLength={2048} />
        <small className="chip-hint"><T id="folders.launcherArgsHelp" tags={{ code: text => <code>{text}</code> }} /></small></label>
      <div className="launcher-preview" aria-live="polite">
        <span className="detail-label">{t('folders.preview')}</span>
        {argv ? <code>{program} {formatArgv(argv)}</code> : <span className="text-warn">{t('folders.previewInvalid', { target: TARGET_PLACEHOLDER })}</span>}
      </div>
    </>}
    {!noProgram && !through && <div className="launcher-preview" aria-live="polite">
      <span className="detail-label">{t('folders.preview')}</span>
      <code>{program}</code> <span>{commandScript ? t('folders.previewScript') : t('folders.previewOwnFile')} {t('folders.argsNotUsed')}</span>
    </div>}

    {!noProgram && <>
      <div className="field-label">{t('folders.workingFolder')}
        <div className="chip-group" role="radiogroup" aria-label={t('folders.workingFolder')}>
          <button type="button" role="radio" aria-checked={draft.workingDir === 'executable'} className={'chip ' + (draft.workingDir === 'executable' ? 'active' : '')} onClick={() => set({ workingDir: 'executable' })}>{t('folders.programsFolder')}</button>
          <button type="button" role="radio" aria-checked={draft.workingDir === 'folder'} className={'chip ' + (draft.workingDir === 'folder' ? 'active' : '')} onClick={() => draft.workingDirPath ? set({ workingDir: 'folder' }) : void browseFolder()}>{t('folders.anotherFolder')}</button>
        </div>
        {draft.workingDir === 'folder' && <span className="inline-field"><input value={draft.workingDirPath} readOnly onClick={() => void browseFolder()} aria-label={t('folders.workingFolder')} spellCheck={false} /><button type="button" className="secondary-button" onClick={() => void browseFolder()}>{t('common.browse')}</button></span>}
      </div>
    </>}

    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="settings-actions"><button type="submit" className="primary-button" disabled={busy || (through && !argv) || (!noProgram && !draft.executablePath)}>{busy ? t('common.saving') : t('common.save')}</button><button type="button" className="secondary-button" onClick={onCancel}>{t('common.cancel')}</button></div>
  </form>
}

function GamesFolders({ launcher, roots, scan, onRoots, onError }: { launcher: CustomLauncher; roots: LibraryRoot[]; scan: LocalScan; onRoots(next: LibraryRoot[]): void; onError(text: string): void }) {
  const [activeId, setActiveId] = useState<string | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [notNow, setNotNow] = useState<Set<string>>(() => new Set())
  const [mine, setMine] = useState(false)
  const scanning = activeId !== null || scan.running
  const folders = launcherRoots(roots, launcher.id)
  const rescan = async (id: string, full = false) => {
    setActiveId(id); setMine(true)
    try { scan.setSummary(await window.lobby.roots.rescan(id, { full })); onRoots(await window.lobby.roots.list()) }
    catch (caught) { onError(alreadyRunning(errorText(caught, t('folders.scanFailed')))) }
    finally { setActiveId(null) }
  }
  const add = async () => {
    try {
      const chosen = await window.lobby.launchers.browseGamesFolder(launcher.id)
      if (!chosen) return
      const next = await window.lobby.launchers.addFolder(launcher.id, chosen)
      onRoots(next)
      const added = next.find(root => root.launcherId === launcher.id && !roots.some(old => old.id === root.id))
      if (added) await rescan(added.id)
    } catch (caught) { onError(errorText(caught, t('folders.couldNotAddFolder'))) }
  }
  const remove = async (root: LibraryRoot, mode: 'keep' | 'remove') => {
    setConfirming(null)
    try { onRoots(await window.lobby.roots.remove(root.id, mode)) } catch (caught) { onError(errorText(caught, t('folders.couldNotRemoveFolder'))) }
  }
  if (!canScanFolders(launcher)) return <small className="chip-hint">{t('folders.needsFilesOrFolders')}</small>
  return <div className="launcher-folders">
    <div className="card-heading"><div><b>{t('folders.gamesFolders')}</b><small className="chip-hint">{isLabelOnly(launcher) ? t('folders.gamesFoldersIntroLabel', { name: launcher.name }) : opensFirst(launcher) ? t('folders.gamesFoldersIntroOpen', { name: launcher.name }) : t('folders.gamesFoldersIntroThrough', { name: launcher.name })}</small></div>
      <button type="button" className="secondary-button" disabled={scanning} onClick={() => void add()}><FolderPlus size={16} /> {t('folders.addFolder')}</button></div>
    {folders.length === 0 && <div className="empty-inline">{t('folders.noGamesFoldersYet')}</div>}
    {folders.map(root => {
      const games = root.lastResult?.games
      return <div className={'root-row' + (root.enabled ? '' : ' disabled')} key={root.id}>
        <div className="root-main">
          <div className="root-path" title={root.path}>{root.path}</div>
          <div className="root-meta">
            <span className={'status-pill ' + (root.online ? 'ok' : 'warn')}>{root.online ? t('folders.online') : t('folders.offline')}</span>
            <span>{formatWhen(root.lastScanAt)}</span>
            {root.lastResult && (root.lastResult.ok
              ? games && <span>{[t('folders.countAdded', { count: String(games.added) }), t('folders.countRoutesAdded', { count: String(games.routesAdded ?? 0) }), t('folders.countEmulators', { count: String(root.lastResult.emulators?.added ?? 0) }), t('folders.countToReview', { count: String(games.needsReview ?? 0) })].join(' · ')}</span>
              : <span className="text-warn">{t('folders.failed', { error: root.lastResult.error || t('folders.couldNotBeRead') })}</span>)}
          </div>
          {root.lastResult?.ok && root.lastResult.warning && <div className="inline-warning">{root.lastResult.warning}</div>}
        </div>
        <button type="button" className="secondary-button" disabled={!root.enabled || scanning} onClick={() => void rescan(root.id)}>{activeId === root.id ? t('folders.scanning') : t('folders.rescan')}</button>
        {confirming === root.id
          ? <span className="confirm-group"><span>{t('folders.removeThisFolder')}</span><button type="button" className="secondary-button" onClick={() => void remove(root, 'keep')} title={t('folders.keepGamesTitle')}>{t('folders.keepGames')}</button><button type="button" className="secondary-button danger" onClick={() => void remove(root, 'remove')} title={t('folders.removeGamesTitle')}>{t('folders.removeGames')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
          : <button type="button" className="secondary-button danger" onClick={() => setConfirming(root.id)}>{t('common.remove')}</button>}
      </div>
    })}
    {mine && scanning && <ScanProgress progress={scan.progress} />}
    {mine && !scanning && scan.summary && <ScanSummary summary={scan.summary} busy={scanning} notNow={notNow} onClose={() => { scan.dismiss(); setMine(false) }} onFullScan={id => void rescan(id, true)} onNotNow={id => setNotNow(current => new Set(current).add(id))} />}
  </div>
}

export function LaunchersSection({ scan, say }: { scan: LocalScan; say(text: string): void }) {
  const [launchers, setLaunchers] = useState<CustomLauncher[]>([])
  const [games, setGames] = useState<Game[]>([])
  const [roots, setRoots] = useState<LibraryRoot[]>([])
  const [editing, setEditing] = useState<{ draft: Draft; id?: string } | null>(null)
  const [confirming, setConfirming] = useState<string | null>(null)
  const [error, setError] = useState('')
  const reload = useCallback(() => Promise.all([
    window.lobby.launchers.list().then(setLaunchers),
    window.lobby.library.list().then(setGames),
    window.lobby.roots.list().then(setRoots)
  ]).catch(caught => setError(errorText(caught, t('folders.couldNotLoadLaunchers')))), [])
  useEffect(() => {
    void reload()
    const offLaunchers = window.lobby.launchers.onChanged(() => void reload())
    const offLibrary = window.lobby.library.onChanged(() => void reload())
    return () => { offLaunchers(); offLibrary() }
  }, [reload])
  const wasRunning = useRef(false)
  useEffect(() => { if (wasRunning.current && !scan.running) void reload(); wasRunning.current = scan.running }, [scan.running, reload])
  const counts = useMemo(() => {
    const map = new Map<string, number>()
    for (const game of games) {
      const ids = new Set(game.routes.map(routeLauncherId).filter((id): id is string => !!id))
      for (const id of ids) map.set(id, (map.get(id) ?? 0) + 1)
    }
    return map
  }, [games])
  const remove = async (launcher: CustomLauncher, mode: 'keep' | 'remove') => {
    setConfirming(null); setError('')
    try {
      setLaunchers(await window.lobby.launchers.remove(launcher.id, mode))
      say(t('folders.launcherDeleted', { name: launcher.name }))
      void reload()
    } catch (caught) { setError(errorText(caught, t('folders.couldNotDeleteLauncher'))) }
  }
  const saved = (list: CustomLauncher[]) => { setLaunchers(list); setEditing(null); say(t('folders.launcherSaved')) }
  return <div className="settings-card">
    <div className="card-heading"><div><h3>{t('folders.customLaunchers')}</h3><p>{t('folders.customLaunchersHelp')}</p></div>
      <button type="button" className="primary-button" onClick={() => setEditing({ draft: blankDraft() })}>{t('folders.addLauncherTitle')}</button></div>
    {error && <div className="form-error" role="alert">{error}</div>}
    {editing && !editing.id && <LauncherEditor initial={editing.draft} gameCount={0} onSaved={saved} onCancel={() => setEditing(null)} />}
    {launchers.length === 0 && !editing && <div className="empty-inline">{t('folders.noLaunchersYet')}</div>}
    {launchers.map(launcher => {
      const count = counts.get(launcher.id) ?? 0
      const folderCount = launcherRoots(roots, launcher.id).length
      const isEditing = editing?.id === launcher.id
      return <div className="emu-item" key={launcher.id}>
        <div className="emu-row">
          <span className="store-badge small"><LauncherIcon launcher={launcher} size={14} /></span>
          <div className="root-main">
            <div className="emu-name"><b>{launcher.name}</b>
              {launcherKinds(launcher).map(kind => <span className="status-pill" key={kind}>{kindLabel(kind)}</span>)}
              <span className="status-pill">{t('common.games', { count })}</span>
              {folderCount > 0 && <span className="status-pill">{t('folders.folderCount', { count: folderCount })}</span>}
              {isLabelOnly(launcher) && <span className="status-pill">{t('folders.noProgram')}</span>}
              {!launcher.available && <span className="status-pill warn">{t('folders.programNotFound')}</span>}
            </div>
            <div className="root-path" title={launcher.executable}>{isLabelOnly(launcher) ? t('folders.runDirectlyLabel', { name: launcher.name }) : opensFirst(launcher) ? t('folders.openedFirstPath', { program: launcher.executable }) : launcher.executable + (launcher.argsTemplate ? ' ' + launcher.argsTemplate : '')}</div>
          </div>
          <button type="button" className="secondary-button" onClick={() => setEditing(isEditing ? null : { draft: draftOf(launcher), id: launcher.id })}>{isEditing ? t('common.close') : t('common.edit')}</button>
          {confirming === launcher.id
            ? count === 0 && folderCount === 0
              ? <span className="confirm-group"><span>{t('folders.deleteThisLauncher')}</span><button type="button" className="secondary-button danger" onClick={() => void remove(launcher, 'keep')}>{t('common.delete')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
              : <span className="confirm-group"><span>{folderCount > 0 ? t('folders.gamesUseItFolders', { count }) : t('folders.gamesUseIt', { count })}</span><button type="button" className="secondary-button" onClick={() => void remove(launcher, 'keep')} title={t('folders.keepGamesLauncherTitle')}>{t('folders.keepGames')}</button><button type="button" className="secondary-button danger" onClick={() => void remove(launcher, 'remove')} title={t('folders.removeGamesLauncherTitle')}>{t('folders.removeGames')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
            : <button type="button" className="secondary-button danger" onClick={() => setConfirming(launcher.id)}>{t('common.delete')}</button>}
        </div>
        {isEditing && editing && <LauncherEditor initial={editing.draft} gameCount={count + folderCount} onSaved={saved} onCancel={() => setEditing(null)} />}
        <GamesFolders launcher={launcher} roots={roots} scan={scan} onRoots={setRoots} onError={setError} />
      </div>
    })}
  </div>
}
