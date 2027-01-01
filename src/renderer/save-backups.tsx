// Save backups on the game page: the section, the folders dialog, the history sheet and the restore dialog.
// The sheet and the dialogs are portalled to the page body because .game-page contains fixed elements.
// A dialog opened from the sheet stays inside it so the sheet's focus trap and Escape handling keep working.
// Wording and gating come from shared/save-backups.ts; failures are always shown, never swallowed.

import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Check, CircleOff, Download, FileText, FolderCog, History, LoaderCircle, Pencil, Pin, PinOff, Plus, RotateCcw, ShieldCheck, TriangleAlert, Undo2, Upload, X } from 'lucide-react'
import type { ImportOutcome, RestoreOutcome, RestorePlan, SaveBackupOutcome, SaveBackupOverride, SaveBackupsView, SaveCandidate, SaveJob, SaveMapping, SaveSnapshot, SaveSnapshotFiles } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { EMULATED_WARNING, MAX_LABEL, actionBlocks, addFolder, automaticLine, backupSummary, capRows, changedFiles, countText, deleteConfirm, draftDirty, draftFromMapping, draftProblems, draftToInput, emptyDraft, folderName, folderSample, importNotice, jobPercent, jobText, keptLine, latestRestorable, moreText, newestFirst, operationText, pairsOf, pairsProblem, reasonText, removeMappingText, restoreBlock, restoreConfirmation, restoreHeadline, resultText, routeText, saveBackupState, sourceText, stateInfo, type FolderPairs, type MappingDraft, type SaveState } from '../shared/save-backups'
import { Sheet } from './sheet'
import { formatDate, formatTime } from './format'
import './save-backups.css'

const errorText = (error: unknown, fallback = 'Something went wrong') => error instanceof Error && error.message ? error.message : fallback
const api = () => window.lobby.saveBackups
const when = (ms: number) => formatDate(ms) + ' at ' + formatTime(ms)
interface Status { error: boolean; text: string }

export function useSaveBackups(gameId: string, active = true) {
  const [view, setView] = useState<SaveBackupsView | null>(null)
  const [progress, setProgress] = useState<SaveJob | null>(null)
  const [error, setError] = useState('')
  const current = useRef(gameId)
  current.current = gameId
  const ticket = useRef(0)
  const seen = useRef(new Set<string>())
  const ended = useRef(new Set<string>())
  const adopt = useCallback((next: SaveBackupsView) => {
    if (next.gameId !== current.current) return
    if (!next.job) { seen.current.forEach(id => ended.current.add(id)); setProgress(null) }
    else setProgress(job => job && job.id === next.job?.id ? job : null)
    setView(next)
    setError('')
  }, [])
  const load = useCallback(() => {
    const mine = ++ticket.current
    return api().get(gameId).then(next => { if (ticket.current === mine) adopt(next) }).catch(caught => { if (ticket.current === mine) setError(errorText(caught, 'Could not load save backups')) })
  }, [gameId, adopt])
  useEffect(() => {
    if (!active) return
    setView(null); setProgress(null); setError('')
    seen.current = new Set(); ended.current = new Set()
    void load()
    const offChanged = api().onChanged(event => { if (!event.gameId || event.gameId === gameId) void load() })
    const offProgress = api().onProgress(job => {
      if (job.gameId !== gameId || ended.current.has(job.id)) return
      seen.current.add(job.id)
      setProgress(job)
    })
    return () => { ticket.current++; offChanged(); offProgress() }
  }, [gameId, active, load])
  const merged = useMemo(() => view ? { ...view, job: progress ?? view.job } : null, [view, progress])
  return { view: merged, error, reload: load, adopt }
}

function useActions() {
  const [busy, setBusy] = useState('')
  const [status, setStatus] = useState<Status | null>(null)
  const lock = useRef('')
  const mounted = useRef(true)
  useEffect(() => { mounted.current = true; return () => { mounted.current = false } }, [])
  const run = useCallback(async (name: string, work: () => Promise<string | void>) => {
    if (lock.current) return
    lock.current = name; setBusy(name); setStatus(null)
    try { const text = await work(); if (mounted.current && text) setStatus({ error: false, text }) }
    catch (caught) { if (mounted.current) setStatus({ error: true, text: errorText(caught) }) }
    finally { lock.current = ''; if (mounted.current) setBusy('') }
  }, [])
  return { busy, status, setStatus, run }
}

function StatusLine({ status }: { status: Status | null }) {
  return status?.error ? <div className="form-error" role="alert">{status.text}</div> : <div className="sb-status" role="status">{status?.text}</div>
}

const FOCUSABLE = 'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])'
const dialogs: Array<() => void> = []
export const closeTopDialog = () => { const top = dialogs[dialogs.length - 1]; if (!top) return false; top(); return true }
const InSheet = createContext(false)

export function ModalDialog({ title, wide, role = 'dialog', onRequestClose, children }: { title: string; wide?: boolean; role?: 'dialog' | 'alertdialog'; onRequestClose(): void; children: ReactNode }) {
  const id = useId()
  const box = useRef<HTMLDivElement>(null)
  const request = useRef(onRequestClose)
  request.current = onRequestClose
  const inSheet = useContext(InSheet)
  useEffect(() => {
    const entry = () => request.current()
    dialogs.push(entry)
    const back = document.activeElement instanceof HTMLElement ? document.activeElement : null
    const items = () => [...(box.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])].filter(item => item.offsetParent !== null)
    ;(box.current?.querySelector<HTMLElement>('[data-autofocus]') ?? items()[0] ?? box.current)?.focus({ preventScroll: true })
    const key = (event: KeyboardEvent) => {
      if (dialogs[dialogs.length - 1] !== entry) return
      if (event.key === 'Escape') { event.preventDefault(); event.stopImmediatePropagation(); entry(); return }
      if (event.key !== 'Tab' || !box.current) return
      const list = items()
      if (!list.length) { event.preventDefault(); return }
      const active = document.activeElement
      if (!box.current.contains(active)) { event.preventDefault(); list[0].focus(); return }
      if (event.shiftKey && active === list[0]) { event.preventDefault(); list[list.length - 1].focus() }
      else if (!event.shiftKey && active === list[list.length - 1]) { event.preventDefault(); list[0].focus() }
    }
    window.addEventListener('keydown', key, true)
    return () => {
      window.removeEventListener('keydown', key, true)
      const at = dialogs.indexOf(entry)
      if (at >= 0) dialogs.splice(at, 1)
      if (back?.isConnected) back.focus({ preventScroll: true })
    }
  }, [])
  const node = <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) request.current() }}>
    <div className={'modal sb-dialog' + (wide ? ' wide' : '')} role={role} aria-modal="true" aria-labelledby={id} ref={box} tabIndex={-1}>
      <div className="modal-head"><h2 id={id}>{title}</h2></div>
      {children}
    </div>
  </div>
  return inSheet ? node : createPortal(node, document.body)
}

export function ConfirmDialog({ title, children, confirm, danger, busy, error, onConfirm, onCancel }: { title: string; children: ReactNode; confirm: string; danger?: boolean; busy?: boolean; error?: string; onConfirm(): void; onCancel(): void }) {
  return <ModalDialog title={title} role="alertdialog" onRequestClose={() => { if (!busy) onCancel() }}>
    {children}
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="modal-actions">
      <button type="button" className="secondary-button" data-autofocus onClick={onCancel} disabled={busy}>Cancel</button>
      <button type="button" className={'primary-button' + (danger ? ' sb-danger' : '')} onClick={onConfirm} disabled={busy}>{busy ? 'Working…' : confirm}</button>
    </div>
  </ModalDialog>
}

const toneIcon = { ok: ShieldCheck, busy: LoaderCircle, warn: TriangleAlert, error: TriangleAlert, off: CircleOff }
function StateBadge({ state, job }: { state: SaveState; job?: SaveJob }) {
  const info = stateInfo(state)
  const Icon = toneIcon[info.tone]
  return <span className={'sb-badge ' + info.tone}><Icon size={16} className={info.tone === 'busy' ? 'spin' : ''} aria-hidden="true" /> {state === 'busy' && job ? operationText(job.operation) : info.label}</span>
}

function JobBar({ job, onCancel, cancelling }: { job: SaveJob; onCancel?(): void; cancelling?: boolean }) {
  const percent = jobPercent(job)
  return <div className="sb-job">
    <div className="sb-job-line"><span role="status">{jobText(job)}{job.message ? ' · ' + job.message : ''}</span>
      {job.cancellable && onCancel && <button type="button" className="secondary-button sb-small" onClick={onCancel} disabled={cancelling}>{cancelling ? 'Cancelling…' : 'Cancel'}</button>}</div>
    <div className={'sb-bar' + (percent === null ? ' indeterminate' : '')} role="progressbar" aria-label={operationText(job.operation)} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined}><span style={percent === null ? undefined : { width: percent + '%' }} /></div>
  </div>
}

export function PathList({ roots }: { roots: Array<{ id: string; path: string; exists?: boolean }> }) {
  return <ul className="sb-paths">{roots.map(root => <li key={root.id}><code>{root.path}</code>{root.exists === false && <span className="sb-tag warn">Not found</span>}</li>)}</ul>
}

export function SaveBackupsSection({ gameId, title }: { gameId: string; title: string }) {
  const sb = useSaveBackups(gameId)
  const { view, error } = sb
  const { busy, status, setStatus, run } = useActions()
  const [configure, setConfigure] = useState<{ initial?: MappingDraft } | null>(null)
  const [history, setHistory] = useState<{ restore: boolean } | null>(null)
  const [cancelling, setCancelling] = useState(false)
  const headId = useId()
  const reasonId = useId()
  const state = view ? saveBackupState(view) : null
  const blocks = view ? actionBlocks(view) : null
  useEffect(() => { if (!view?.job) setCancelling(false) }, [view?.job])

  const head = <div className="sb-head"><h2 id={headId}>Save backups</h2>{view && state && <StateBadge state={state} job={view.job} />}</div>
  if (!view || !state || !blocks) return <section className="yn-section sb-section" aria-labelledby={headId}>{head}
    {error ? <div className="form-error" role="alert">{error} <button type="button" className="sb-link" onClick={() => void sb.reload()}>Try again</button></div> : <p className="muted-text" role="status">Loading save backups…</p>}
  </section>

  const info = stateInfo(state)
  const job = view.job
  const last = view.lastResult
  const auto = automaticLine(view)
  const frozen = !!busy
  const cancel = async (id: string) => {
    setCancelling(true)
    try { await api().cancel(id) } catch (caught) { setCancelling(false); setStatus({ error: true, text: errorText(caught) }) }
  }
  const chooseFolder = () => run('browse', async () => {
    const picked = await api().browseFolder(gameId)
    if (picked) setConfigure({ initial: { ...addFolder(emptyDraft(), picked).draft, label: 'Save files' } })
  })
  const backup = () => run('backup', async () => {
    const outcome = await api().create(gameId)
    sb.adopt(outcome.view)
    return backupOutcomeText(outcome)
  })
  const reasons = [blocks.backup && blocks.backup === blocks.restore ? 'Back up now and Restore are unavailable: ' + blocks.backup : '', blocks.backup && blocks.backup !== blocks.restore ? 'Back up now is unavailable: ' + blocks.backup : '', blocks.restore && blocks.backup !== blocks.restore ? 'Restore is unavailable: ' + blocks.restore : ''].filter(Boolean)

  return <section className="yn-section sb-section" aria-labelledby={headId} aria-busy={!!job}>
    {head}
    {info.hint && state !== 'interrupted' && <p className="sb-hint">{info.hint}</p>}

    {view.interrupted && <div className="sb-alert" role="alert">
      <TriangleAlert size={16} aria-hidden="true" />
      <div>
        <b>A restore was interrupted</b>
        <p>The restore started on {when(view.interrupted.startedAt)} and did not finish. It was going to replace {countText(view.interrupted.replaced, 'file')} and add {countText(view.interrupted.added, 'file')}, so your save folder may hold a mix of old and restored files.</p>
        <p>Undo puts back the files from the backup made just before the restore. Files that changed since then are left alone. Keeping them leaves the folder exactly as it is now.</p>
        <div className="sb-actions">
          <button type="button" className="primary-button" disabled={frozen} onClick={() => void run('recover', async () => { sb.adopt(await api().recover(view.interrupted!.id, 'undo')); return 'The restore was undone.' })}><Undo2 size={16} /> Undo the restore</button>
          <button type="button" className="secondary-button" disabled={frozen} onClick={() => void run('recover', async () => { sb.adopt(await api().recover(view.interrupted!.id, 'keep')); return 'The files were kept as they are.' })}>Keep files as they are</button>
        </div>
      </div>
    </div>}

    {job && <JobBar job={job} cancelling={cancelling} onCancel={() => void cancel(job.id)} />}

    {(view.mappings.length > 0 || view.snapshots.length > 0) && <dl className="sb-facts">
      <div><dt>Last backup</dt><dd>{view.lastBackupAt ? when(view.lastBackupAt) : 'Never'}</dd></div>
      <div><dt>Backups</dt><dd>{backupSummary(view.snapshots.length, view.totalBytes, formatBytes)}</dd></div>
      {last && <div className="wide"><dt>Last result</dt><dd className={last.state === 'failed' || last.state === 'interrupted' ? 'sb-result bad' : 'sb-result'}>{(last.state === 'failed' || last.state === 'interrupted') && <TriangleAlert size={16} aria-hidden="true" />}{resultText(last)} <span className="muted-text">({when(last.finishedAt)})</span></dd></div>}
    </dl>}

    {view.mappings.length > 0 && <ul className="sb-maps" aria-label="Save folders">
      {view.mappings.map(mapping => <li key={mapping.id} className="sb-map">
        <div className="sb-map-head"><b>{mapping.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(mapping)}</span><span className="sb-tag">{sourceText(mapping)}</span>{!mapping.enabled && <span className="sb-tag warn">Turned off</span>}{mapping.missing && <span className="sb-tag warn">Folder not found</span>}</span></div>
        <PathList roots={mapping.roots} />
        <small className="muted-text">{mapping.snapshotCount === 0 ? 'No backups yet' : countText(mapping.snapshotCount, 'backup')}{mapping.lastBackupAt ? ' · last ' + formatDate(mapping.lastBackupAt) : ''}</small>
      </li>)}
    </ul>}

    {state === 'none' && <SetupPanel gameId={gameId} frozen={frozen} onUse={(candidate: SaveCandidate) => run('use', async () => { sb.adopt(await api().useCandidate(gameId, candidate.id)); return 'Now backing up "' + candidate.label + '".' })} onChoose={() => void chooseFolder()} />}

    {view.emulated && <div className="sb-warning" role="note"><TriangleAlert size={16} aria-hidden="true" /><span>{EMULATED_WARNING}</span></div>}

    <div className="sb-auto">
      <label className="sb-field"><span>Automatic backup for this game</span>
        <select value={view.override} disabled={frozen} onChange={event => { const value = event.target.value as SaveBackupOverride; void run('override', async () => { sb.adopt(await api().setOverride(gameId, value)) }) }}>
          <option value="default">Use the general setting</option><option value="on">Always back up</option><option value="off">Never back up</option>
        </select>
      </label>
      <p className="muted-text">{auto.text}</p>
      {auto.note && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> {auto.note}</p>}
    </div>

    <div className="sb-actions" role="group" aria-label="Save backup actions">
      <button type="button" className="primary-button" disabled={!!blocks.backup || frozen} aria-describedby={reasons.length ? reasonId : undefined} onClick={() => void backup()}>{busy === 'backup' ? <><LoaderCircle size={16} className="spin" /> Backing up…</> : <>Back up now</>}</button>
      <button type="button" className="secondary-button" onClick={() => setHistory({ restore: false })}><History size={16} /> View history</button>
      <button type="button" className="secondary-button" disabled={!!blocks.configure || frozen} aria-describedby={blocks.configure ? reasonId : undefined} onClick={() => setConfigure({})}><FolderCog size={16} /> Configure folders</button>
      <button type="button" className="secondary-button" disabled={!!blocks.restore || frozen} aria-describedby={reasons.length ? reasonId : undefined} onClick={() => setHistory({ restore: true })}><RotateCcw size={16} /> Restore…</button>
    </div>
    <div id={reasonId} className="sb-reasons">{reasons.map(text => <p key={text} className="muted-text">{text}</p>)}{blocks.configure && <p className="muted-text">Configure folders is unavailable: {blocks.configure}</p>}</div>
    <StatusLine status={status} />

    {configure && <ConfigureDialog gameId={gameId} view={view} initial={configure.initial} adopt={sb.adopt} onClose={() => setConfigure(null)} />}
    <SaveHistorySheet gameId={gameId} title={title} open={!!history} restoreLatest={history?.restore} onClose={() => setHistory(null)} />
  </section>
}

function backupOutcomeText(outcome: SaveBackupOutcome): string {
  const base = outcome.created > 0 ? countText(outcome.created, 'backup') + ' made.' : outcome.unchanged > 0 ? 'Nothing has changed since the last backup, so no new backup was made.' : 'No backup was made.'
  return outcome.warning ? base + ' ' + outcome.warning : base
}

function SetupPanel({ gameId, frozen, onUse, onChoose }: { gameId: string; frozen: boolean; onUse(candidate: SaveCandidate): void; onChoose(): void }) {
  const [list, setList] = useState<SaveCandidate[] | null>(null)
  const [error, setError] = useState('')
  const [again, setAgain] = useState(0)
  useEffect(() => {
    let live = true
    setList(null); setError('')
    api().detect(gameId).then(next => { if (live) setList(next) }).catch(caught => { if (live) setError(errorText(caught, 'Could not look for save folders')) })
    return () => { live = false }
  }, [gameId, again])
  const usable = (list ?? []).filter(item => item.confidence !== 'notFound')
  const exact = usable.filter(item => item.confidence === 'exact')
  const intro = !list ? '' : exact.length ? "GameLobbies found a save folder for this game. Check it looks right, then use it." : usable.length ? "GameLobbies found folders that might hold this game's saves, but it isn't sure which is right. Check each one before you use it, or choose a folder yourself." : list.length ? "GameLobbies didn't find saves where it expected. You can choose the folder yourself." : "GameLobbies doesn't know where this game keeps its saves. Choose the folder yourself."
  return <div className="sb-setup">
    {!list && !error && <p className="muted-text" role="status">Looking for save folders…</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {intro && <p>{intro}</p>}
    {list && list.length > 0 && <ul className="sb-cands">
      {list.map(item => <li key={item.id} className={'sb-cand ' + item.confidence}>
        <div className="sb-map-head"><b>{item.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(item)}</span><span className={'sb-tag' + (item.confidence === 'exact' ? ' ok' : ' warn')}>{item.confidence === 'exact' ? 'Looks right' : item.confidence === 'choose' ? 'Not sure' : 'Not found'}</span></span></div>
        {item.confidence === 'notFound' && <p className="muted-text">Expected in the folder{item.roots.length === 1 ? '' : 's'} below, but nothing was found there.</p>}
        <PathList roots={item.roots} />
        {item.note && <p className="muted-text">{item.note}</p>}
        {item.confidence !== 'notFound' && <button type="button" className={item.confidence === 'exact' ? 'primary-button' : 'secondary-button'} disabled={frozen} aria-label={'Use this folder: ' + item.label} onClick={() => onUse(item)}>Use this folder</button>}
      </li>)}
    </ul>}
    <div className="sb-actions">
      <button type="button" className="secondary-button" disabled={frozen} onClick={onChoose}><Plus size={16} /> Choose folder…</button>
      <button type="button" className="secondary-button" disabled={frozen || (!list && !error)} onClick={() => setAgain(value => value + 1)}>Search again</button>
    </div>
  </div>
}

function folderMeta(folder: MappingDraft['folders'][number]): string {
  if (folder.exists === false) return 'Not found right now'
  return folder.files === undefined ? '' : countText(folder.files, 'file') + ' · ' + formatBytes(folder.bytes ?? 0)
}

function ConfigureDialog({ gameId, view, initial, adopt, onClose }: { gameId: string; view: SaveBackupsView; initial?: MappingDraft; adopt(view: SaveBackupsView): void; onClose(): void }) {
  const [editing, setEditing] = useState<{ draft: MappingDraft; base: MappingDraft } | null>(initial ? { draft: initial, base: emptyDraft() } : null)
  const [removing, setRemoving] = useState<SaveMapping | null>(null)
  const [removeError, setRemoveError] = useState('')
  const [removeBusy, setRemoveBusy] = useState(false)
  const [discard, setDiscard] = useState(false)
  const { busy, status, run } = useActions()
  const dirty = !!editing && draftDirty(editing.draft, editing.base)
  const request = () => {
    if (busy || removeBusy) return
    if (discard) { setDiscard(false); return }
    if (editing && dirty) setDiscard(true)
    else onClose()
  }
  const change = (patch: Partial<MappingDraft>) => setEditing(current => current ? { ...current, draft: { ...current.draft, ...patch } } : current)
  const pick = () => run('browse', async () => {
    const picked = await api().browseFolder(gameId)
    if (!picked) return
    setEditing(current => {
      const base = current?.draft ?? emptyDraft()
      const next = addFolder(base, picked)
      return { draft: { ...next.draft, label: next.draft.label || 'Save files' }, base: current?.base ?? emptyDraft() }
    })
    return undefined
  })
  const save = () => run('save', async () => {
    if (!editing || draftProblems(editing.draft).length) return
    adopt(await api().setMapping(gameId, draftToInput(editing.draft)))
    setEditing(null)
    return 'Saved.'
  })
  const remove = async () => {
    if (!removing || removeBusy) return
    setRemoveBusy(true); setRemoveError('')
    try { adopt(await api().removeMapping(gameId, removing.id)); setRemoving(null) }
    catch (caught) { setRemoveError(errorText(caught)) }
    finally { setRemoveBusy(false) }
  }
  const draft = editing?.draft
  const problems = draft ? draftProblems(draft) : []
  const routeKnown = !draft?.routeKey || view.routes.some(item => item.key === draft.routeKey)
  return <>
    <ModalDialog title={editing ? (editing.draft.id ? 'Edit save location' : 'Add a save location') : 'Save folders'} wide onRequestClose={request}>
      {!editing && <>
        {view.mappings.length === 0 && <p className="muted-text">No save folders are set up for this game.</p>}
        <ul className="sb-maps">
          {view.mappings.map(mapping => <li key={mapping.id} className="sb-map">
            <div className="sb-map-head"><b>{mapping.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(mapping)}</span><span className="sb-tag">{sourceText(mapping)}</span>{!mapping.enabled && <span className="sb-tag warn">Turned off</span>}{mapping.missing && <span className="sb-tag warn">Folder not found</span>}</span></div>
            <PathList roots={mapping.roots} />
            <div className="sb-actions">
              <button type="button" className="secondary-button sb-small" onClick={() => setEditing({ draft: draftFromMapping(mapping), base: draftFromMapping(mapping) })}><Pencil size={16} /> Edit</button>
              <button type="button" className="secondary-button sb-small" onClick={() => { setRemoveError(''); setRemoving(mapping) }}>Remove…</button>
            </div>
          </li>)}
        </ul>
        <StatusLine status={status} />
        <div className="modal-actions">
          <button type="button" className="secondary-button" disabled={!!busy} onClick={() => void pick()}><Plus size={16} /> Add a folder…</button>
          <button type="button" className="primary-button" data-autofocus onClick={onClose}>Done</button>
        </div>
      </>}
      {editing && draft && <form className="sb-form" onSubmit={event => { event.preventDefault(); void save() }}>
        <label>Name<input data-autofocus value={draft.label} maxLength={MAX_LABEL} onChange={event => change({ label: event.target.value })} placeholder="For example, Save files" /></label>
        <label>Game version
          <select value={draft.routeKey} onChange={event => change({ routeKey: event.target.value })}>
            <option value="">Any version</option>
            {!routeKnown && <option value={draft.routeKey}>{draft.routeKey} (no longer on this game)</option>}
            {view.routes.map(item => <option key={item.key} value={item.key}>{item.label}</option>)}
          </select>
          <small className="sb-help">Pick a version if these saves belong to just one of them.</small>
        </label>
        <div className="sb-folders" role="group" aria-label="Folders">
          <div className="detail-label">Folders</div>
          <ul>
            {draft.folders.map(folder => <li key={folder.path}>
              <div className="sb-folder-main"><code className="sb-path">{folder.path}</code>{folderMeta(folder) && <small className="muted-text">{folderMeta(folder)}</small>}
                {folder.warning && <p className="inline-warning">{folder.warning}</p>}
                {folder.tooLarge && <p className="sb-too-large">Too large to back up. Choose a smaller folder.</p>}</div>
              <button type="button" className="sb-icon" aria-label={'Remove folder ' + folder.path} title={draft.folders.length <= 1 ? 'At least one folder is needed' : 'Remove folder'} disabled={draft.folders.length <= 1 || !!busy} onClick={() => change({ folders: draft.folders.filter(item => item.path !== folder.path) })}><X size={16} /></button>
            </li>)}
          </ul>
          <button type="button" className="secondary-button sb-small" disabled={!!busy} onClick={() => void pick()}><Plus size={16} /> {busy === 'browse' ? 'Choosing…' : 'Add a folder…'}</button>
        </div>
        <label>Leave out (one per line)<textarea rows={3} value={draft.exclusions} onChange={event => change({ exclusions: event.target.value })} placeholder="Files or folders to skip, like cache or logs" /></label>
        <label className="toggle-row"><span><b>Back up this folder</b><small>Turn off to keep it set up without backing it up.</small></span><input type="checkbox" checked={draft.enabled} onChange={event => change({ enabled: event.target.checked })} /></label>
        {problems.length > 0 && <ul className="sb-problems" aria-label="To fix before saving">{problems.map(text => <li key={text}>{text}</li>)}</ul>}
        <StatusLine status={status} />
        {discard
          ? <div className="sb-discard" role="alert"><span>Discard your changes?</span>
            <div className="sb-actions"><button type="button" className="secondary-button" autoFocus onClick={() => setDiscard(false)}>Keep editing</button>
              <button type="button" className="primary-button sb-danger" onClick={() => { setDiscard(false); if (initial && !editing.draft.id) onClose(); else setEditing(null) }}>Discard changes</button></div></div>
          : <div className="modal-actions">
            <button type="button" className="secondary-button" disabled={!!busy} onClick={() => { if (dirty) setDiscard(true); else if (initial && !draft.id) onClose(); else setEditing(null) }}>Cancel</button>
            <button type="submit" className="primary-button" disabled={problems.length > 0 || !!busy}>{busy === 'save' ? 'Saving…' : 'Save'}</button>
          </div>}
      </form>}
    </ModalDialog>
    {removing && (() => {
      const text = removeMappingText(removing)
      return <ConfirmDialog title={text.title} confirm="Stop backing up" danger busy={removeBusy} error={removeError} onConfirm={() => void remove()} onCancel={() => setRemoving(null)}><p>{text.message}</p></ConfirmDialog>
    })()}
  </>
}

export function SaveHistorySheet({ gameId, title, open, onClose, restoreLatest }: { gameId: string; title: string; open: boolean; onClose(): void; restoreLatest?: boolean }) {
  const close = useCallback(() => { if (!closeTopDialog()) onClose() }, [onClose])
  return createPortal(<InSheet.Provider value><Sheet open={open} title="Save backup history" subtitle={title} onClose={close}><HistoryContent gameId={gameId} title={title} restoreLatest={restoreLatest} /></Sheet></InSheet.Provider>, document.body)
}

function HistoryContent({ gameId, title, restoreLatest }: { gameId: string; title: string; restoreLatest?: boolean }) {
  const sb = useSaveBackups(gameId)
  const { view, error } = sb
  const { busy, status, setStatus, run } = useActions()
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set())
  const [imported, setImported] = useState<{ text: string; warning: string } | null>(null)
  const [renaming, setRenaming] = useState<{ id: string; text: string } | null>(null)
  const [restoring, setRestoring] = useState<SaveSnapshot | null>(null)
  const [viewing, setViewing] = useState<SaveSnapshot | null>(null)
  const [deleting, setDeleting] = useState<SaveSnapshot[] | null>(null)
  const [deleteError, setDeleteError] = useState('')
  const [deleteBusy, setDeleteBusy] = useState(false)
  const started = useRef(false)
  const snaps = useMemo(() => newestFirst(view?.snapshots ?? []), [view?.snapshots])
  const name = view?.title || title

  useEffect(() => {
    if (!view) return
    const ids = new Set(view.snapshots.map(item => item.id))
    setSelected(current => { const next = new Set([...current].filter(id => ids.has(id))); return next.size === current.size ? current : next })
  }, [view?.snapshots])
  useEffect(() => {
    if (!restoreLatest || started.current || !view) return
    started.current = true
    const latest = latestRestorable(view.snapshots)
    if (latest) setRestoring(latest)
  }, [restoreLatest, view])

  if (!view) return <div className="sb-history">{error ? <div className="form-error" role="alert">{error} <button type="button" className="sb-link" onClick={() => void sb.reload()}>Try again</button></div> : <p className="muted-text" role="status">Loading backups…</p>}</div>

  const frozen = !!busy || !!view.job
  const toggle = (id: string) => setSelected(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next })
  const allSelected = snaps.length > 0 && snaps.every(item => selected.has(item.id))
  const pin = (item: SaveSnapshot) => run('pin:' + item.id, async () => { sb.adopt(await api().update(item.id, item.label ?? null, !item.pinned)); return item.pinned ? 'Unpinned.' : 'Pinned. It will not be removed to make room.' })
  const rename = (item: SaveSnapshot, text: string) => run('rename:' + item.id, async () => { sb.adopt(await api().update(item.id, text.trim() || null, item.pinned)); setRenaming(null); return text.trim() ? 'Renamed.' : 'Name removed.' })
  const exportOne = (item: SaveSnapshot) => run('export:' + item.id, async () => { const path = await api().export(item.id); return path ? 'Saved to ' + path : undefined })
  const importOne = () => run('import', async () => {
    const outcome: ImportOutcome | null = await api().import(gameId)
    if (!outcome) return
    sb.adopt(outcome.view)
    setImported(importNotice(outcome, name))
  })
  const confirmDelete = async () => {
    if (!deleting || deleteBusy) return
    setDeleteBusy(true); setDeleteError('')
    try {
      sb.adopt(await api().delete(deleting.map(item => item.id)))
      setStatus({ error: false, text: 'Deleted ' + countText(deleting.length, 'backup') + '.' })
      setDeleting(null)
    } catch (caught) { setDeleteError(errorText(caught)) }
    finally { setDeleteBusy(false) }
  }
  const text = deleting ? deleteConfirm(deleting) : null

  return <div className="sb-history">
    <div className="sb-toolbar">
      <span className="sb-count">{backupSummary(snaps.length, view.totalBytes, formatBytes)}</span>
      <div className="sb-actions">
        <button type="button" className="secondary-button sb-small" disabled={frozen} onClick={() => void importOne()}><Upload size={16} /> {busy === 'import' ? 'Importing…' : 'Import…'}</button>
      </div>
    </div>
    {view.job && <JobBar job={view.job} />}
    {snaps.length > 0 && <div className="sb-selectbar">
      <label className="sb-check-row"><input type="checkbox" checked={allSelected} onChange={() => setSelected(allSelected ? new Set() : new Set(snaps.map(item => item.id)))} /> Select all</label>
      <span role="status" className="muted-text">{selected.size > 0 ? selected.size + ' selected' : ''}</span>
      {selected.size > 0 && <div className="sb-actions">
        <button type="button" className="secondary-button sb-small sb-danger-text" disabled={frozen} onClick={() => { setDeleteError(''); setDeleting(snaps.filter(item => selected.has(item.id))) }}>Delete…</button>
        <button type="button" className="secondary-button sb-small" onClick={() => setSelected(new Set())}>Clear selection</button>
      </div>}
    </div>}
    {imported && <div className={'sb-alert' + (imported.warning ? '' : ' info')} role={imported.warning ? 'alert' : 'status'}>
      {imported.warning ? <TriangleAlert size={16} aria-hidden="true" /> : <Check size={16} aria-hidden="true" />}
      <div><p>{imported.text}</p>{imported.warning && <p><b>{imported.warning}</b></p>}<button type="button" className="sb-link" onClick={() => setImported(null)}>Dismiss</button></div>
    </div>}
    <StatusLine status={status} />
    {snaps.length === 0
      ? <div className="gp-empty">No backups yet. Use Back up now on the game page, or import a backup file.</div>
      : <ul className="sb-snaps">
        {snaps.map(item => {
          const stamp = when(item.createdAt)
          const editing = renaming?.id === item.id
          return <li key={item.id} className={'sb-snap' + (item.missing ? ' missing' : '')}>
            <input type="checkbox" className="sb-check" checked={selected.has(item.id)} onChange={() => toggle(item.id)} aria-label={'Select the backup from ' + stamp} />
            <div className="sb-snap-main">
              <div className="sb-snap-title"><b>{stamp}</b>{item.label && !editing && <span className="sb-snap-label">{item.label}</span>}</div>
              <div className="sb-tags"><span className="sb-tag">{reasonText(item.reason)}</span><span className="sb-tag">{routeText(item)}</span>{item.pinned && <span className="sb-tag ok">Pinned</span>}{item.missing && <span className="sb-tag warn">Files missing</span>}</div>
              <small className="muted-text">{countText(item.files, 'file')} · {formatBytes(item.bytes)}</small>
              {item.missing && <p className="inline-warning">This backup's files can't be found in the backup location. It can't be restored or exported, but you can delete it.</p>}
              {editing && renaming && <form className="sb-rename" onSubmit={event => { event.preventDefault(); void rename(item, renaming.text) }}>
                <input data-autofocus value={renaming.text} maxLength={80} aria-label="Backup name" placeholder="Name this backup" onChange={event => setRenaming({ id: item.id, text: event.target.value })} />
                <button type="submit" className="primary-button sb-small" disabled={frozen}>Save</button>
                <button type="button" className="secondary-button sb-small" onClick={() => setRenaming(null)}>Cancel</button>
              </form>}
            </div>
            <div className="sb-snap-actions">
              <button type="button" className="sb-icon" aria-pressed={item.pinned} aria-label={item.pinned ? 'Unpin the backup from ' + stamp : 'Pin the backup from ' + stamp} title={item.pinned ? 'Unpin' : 'Pin so it is never removed to make room'} disabled={frozen} onClick={() => void pin(item)}>{item.pinned ? <PinOff size={16} /> : <Pin size={16} />}</button>
              <button type="button" className="sb-icon" aria-label={'Rename the backup from ' + stamp} title="Rename" disabled={frozen} onClick={() => setRenaming({ id: item.id, text: item.label ?? '' })}><Pencil size={16} /></button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => setViewing(item)}><FileText size={16} /> View files</button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => void exportOne(item)}><Download size={16} /> {busy === 'export:' + item.id ? 'Exporting…' : 'Export'}</button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => setRestoring(item)}><RotateCcw size={16} /> Restore…</button>
            </div>
          </li>
        })}
      </ul>}

    {viewing && <FilesDialog snapshot={viewing} view={view} onClose={() => setViewing(null)} />}
    {restoring && <RestoreDialog key={restoring.id} snapshot={restoring} view={view} onRestored={outcome => sb.adopt(outcome.view)} onClose={() => setRestoring(null)} />}
    {deleting && text && <ConfirmDialog title={text.title} confirm={text.confirm} danger busy={deleteBusy} error={deleteError} onConfirm={() => void confirmDelete()} onCancel={() => setDeleting(null)}>
      <p>{text.message}</p>
      {text.pinnedMessage && <p className="sb-pinned-note"><Pin size={16} aria-hidden="true" /> <b>{text.pinnedMessage}</b> Pinned backups are deleted too.</p>}
    </ConfirmDialog>}
  </div>
}

function FilesDialog({ snapshot, view, onClose }: { snapshot: SaveSnapshot; view: SaveBackupsView; onClose(): void }) {
  const [data, setData] = useState<SaveSnapshotFiles | null>(null)
  const [error, setError] = useState('')
  useEffect(() => {
    let live = true
    api().files(snapshot.id).then(next => { if (live) setData(next) }).catch(caught => { if (live) setError(errorText(caught, 'Could not list the files')) })
    return () => { live = false }
  }, [snapshot.id])
  const roots = useMemo(() => new Map(view.mappings.filter(mapping => mapping.id === snapshot.mappingId).flatMap(mapping => mapping.roots.map(root => [root.id, root.path] as const))), [view.mappings, snapshot.mappingId])
  const capped = data ? capRows(data.files, 500, data.total) : null
  const several = new Set(data?.files.map(file => file.rootId)).size > 1
  return <ModalDialog title="Files in this backup" wide onRequestClose={onClose}>
    <p className="muted-text">{when(snapshot.createdAt)} · {countText(snapshot.files, 'file')} · {formatBytes(snapshot.bytes)}</p>
    {!data && !error && <p className="muted-text" role="status">Loading files…</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {capped && data && <>
      {data.files.length === 0 && <p className="muted-text">This backup has no files.</p>}
      <ul className="sb-files" tabIndex={0} aria-label="Files in this backup">
        {capped.shown.map(file => <li key={file.rootId + '|' + file.path}><code>{several ? folderName(roots.get(file.rootId) ?? file.rootId) + ' / ' : ''}{file.path}</code><small>{formatBytes(file.bytes)} · {formatDate(file.modifiedAt)}</small></li>)}
        {capped.hidden > 0 && <li className="sb-more">{moreText(capped.hidden)}</li>}
      </ul>
    </>}
    <div className="modal-actions"><button type="button" className="primary-button" data-autofocus onClick={onClose}>Close</button></div>
  </ModalDialog>
}

function RestoreDialog({ snapshot, view, onRestored, onClose }: { snapshot: SaveSnapshot; view: SaveBackupsView; onRestored(outcome: RestoreOutcome): void; onClose(): void }) {
  const own = view.mappings.find(mapping => mapping.id === snapshot.mappingId)
  const showPicker = view.mappings.length > 1 || (view.mappings.length === 1 && !own)
  const [mappingId, setMappingId] = useState(own?.id ?? '')
  const [plan, setPlan] = useState<RestorePlan | null>(null)
  const [planError, setPlanError] = useState('')
  const [loading, setLoading] = useState(false)
  const [nonce, setNonce] = useState(0)
  const [closed, setClosed] = useState(false)
  const [route, setRoute] = useState(false)
  const [pairs, setPairs] = useState<FolderPairs | null>(null)
  const [draftPairs, setDraftPairs] = useState<FolderPairs>({})
  const [submitting, setSubmitting] = useState(false)
  const [restoreError, setRestoreError] = useState('')
  const [result, setResult] = useState<RestoreOutcome | null>(null)
  const lock = useRef(false)
  const choice = { confirmedClosed: closed, differentRoute: route }
  const target = showPicker ? mappingId : (own?.id ?? view.mappings[0]?.id ?? '')

  useEffect(() => {
    setClosed(false); setRoute(false); setRestoreError('')
    if (!target) { setPlan(null); setLoading(false); return }
    let live = true
    setLoading(true); setPlan(null); setPlanError('')
    api().previewRestore(snapshot.id, target, pairs ?? undefined).then(next => { if (live) { setPlan(next); setDraftPairs(pairsOf(next)) } }).catch(caught => { if (live) setPlanError(errorText(caught, 'Could not preview the restore')) }).finally(() => { if (live) setLoading(false) })
    return () => { live = false }
  }, [snapshot.id, target, nonce, pairs])

  const pairsChanged = !!pairs && JSON.stringify(pairs) !== JSON.stringify(draftPairs)
  const block = result ? '' : pairsChanged ? 'Press Use these folders to check your new choice.' : restoreBlock(plan, choice, submitting)
  const submit = async () => {
    if (!plan || lock.current || pairsChanged || restoreBlock(plan, choice)) return
    lock.current = true; setSubmitting(true); setRestoreError('')
    try {
      const outcome = await api().restore(snapshot.id, plan.mappingId, { ...restoreConfirmation(plan, choice), ...(pairs ? { folders: pairs } : {}) })
      onRestored(outcome)
      setResult(outcome)
    } catch (caught) { setRestoreError(errorText(caught)) }
    finally { lock.current = false; setSubmitting(false) }
  }
  const changes = plan ? changedFiles(plan) : []
  const capped = capRows(changes, 500)
  const rootName = (id: string) => folderName(plan?.roots.find(root => root.id === id)?.path ?? 'Folder')
  const severalRoots = (plan?.roots.length ?? 0) > 1
  const toChange = plan ? plan.add + plan.replace : 0
  const reasonId = useId()
  const destination = view.mappings.find(mapping => mapping.id === (plan?.mappingId ?? target))

  if (result) return <ModalDialog title="Restore finished" onRequestClose={onClose}>
    <p role="status"><b>{countText(result.restored, 'file')} restored.</b></p>
    <p>{result.preRestoreId ? 'Your previous save files were backed up first. That backup is in your history as "Before a restore", so you can go back to it. Files that this restore added would stay.' : 'There were no save files in the folder before, so no extra backup was needed.'}</p>
    <p className="muted-text">If cloud sync is on for this game, check the store's sync state before you play, so it doesn't overwrite the restored files.</p>
    <div className="modal-actions"><button type="button" className="primary-button" data-autofocus onClick={onClose}>Done</button></div>
  </ModalDialog>

  return <ModalDialog title="Restore a backup" wide onRequestClose={() => { if (!submitting) onClose() }}>
    <p>Backup from <b>{when(snapshot.createdAt)}</b> · {reasonText(snapshot.reason)} · {routeText(snapshot)} · {countText(snapshot.files, 'file')} · {formatBytes(snapshot.bytes)}</p>
    {view.mappings.length === 0
      ? <div className="form-error" role="alert">There is no save folder to restore into. Close this and use Configure folders to set one up.</div>
      : showPicker
        ? <label>Restore into
          <select data-autofocus value={mappingId} onChange={event => { setPairs(null); setMappingId(event.target.value) }} disabled={submitting}>
            {!own && <option value="">Choose a folder…</option>}
            {view.mappings.map(mapping => <option key={mapping.id} value={mapping.id}>{mapping.label} · {routeText(mapping)}{mapping.id === snapshot.mappingId ? ' (where it was made)' : ''}</option>)}
          </select>
          {!own && <small className="sb-help">The folder this backup came from is no longer set up, so choose where it should go.</small>}
        </label>
        : null}

    {loading && <p className="muted-text" role="status">Checking what would change…</p>}
    {planError && <div className="form-error" role="alert">{planError} <button type="button" className="sb-link" onClick={() => setNonce(value => value + 1)}>Try again</button></div>}

    {plan && <>
      {(plan.foldersUnsure || pairs) && destination ? <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div>
        <p>This backup wasn't made from this save location, so GameLobbies can't tell where each part belongs. Check the file names and choose the right folder for each.</p>
        {plan.roots.map((root, index) => <label key={root.id}>Part {index + 1}: {folderSample(plan, root.id)}
          <select value={draftPairs[root.id] ?? ''} disabled={submitting} onChange={event => setDraftPairs(current => ({ ...current, [root.id]: event.target.value }))}>
            {destination.roots.map(folder => <option key={folder.id} value={folder.id}>{folder.path}</option>)}
          </select>
        </label>)}
        {pairsProblem(draftPairs) && <p role="alert">{pairsProblem(draftPairs)}</p>}
        <button type="button" className="secondary-button sb-small" disabled={submitting || !!pairsProblem(draftPairs) || (!!pairs && !pairsChanged)} onClick={() => setPairs({ ...draftPairs })}>{pairs && !pairsChanged ? 'Folders chosen' : 'Use these folders'}</button>
      </div></div> : <div className="sb-dest"><div className="detail-label">Restoring into</div><PathList roots={plan.roots} /></div>}
      <p role="status"><b>{restoreHeadline(plan)}</b>{keptLine(plan) && ' ' + keptLine(plan)}</p>
      <dl className="sb-counts"><div><dt>Added</dt><dd>{plan.add}</dd></div><div><dt>Replaced</dt><dd>{plan.replace}</dd></div><div><dt>Already the same</dt><dd>{plan.same}</dd></div><div><dt>Left alone</dt><dd>{plan.kept}</dd></div></dl>
      {changes.length > 0 && <>
        <div className="detail-label">Files that will change</div>
        <ul className="sb-files" tabIndex={0} aria-label="Files that will change">
          {capped.shown.map(file => <li key={file.rootId + '|' + file.path}><span className={'sb-act ' + file.action}>{file.action === 'add' ? 'Add' : 'Replace'}</span><code>{severalRoots ? rootName(file.rootId) + ' / ' : ''}{file.path}</code><small>{formatBytes(file.bytes)}</small></li>)}
          {capped.hidden > 0 && <li className="sb-more">{moreText(capped.hidden)}</li>}
        </ul>
      </>}

      {plan.running === 'running' && <div className="sb-alert" role="alert"><TriangleAlert size={16} aria-hidden="true" /><div><b>The game is running</b><p>{plan.runningDetail || 'Close the game before restoring, so its files are not in use.'}</p><button type="button" className="secondary-button sb-small" disabled={loading} onClick={() => setNonce(value => value + 1)}>Check again</button></div></div>}
      {plan.running === 'unknown' && <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div><p>{plan.runningDetail || "GameLobbies can't tell whether the game is running."}</p>
        <label className="sb-check-row"><input type="checkbox" checked={closed} onChange={event => setClosed(event.target.checked)} disabled={submitting} /> I've closed the game</label></div></div>}
      {plan.differentRoute && <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div><p>This backup was made from {snapshot.routeLabel ? '"' + snapshot.routeLabel + '"' : 'a different version of the game'}, not from the folder you are restoring into.</p>
        <label className="sb-check-row"><input type="checkbox" checked={route} onChange={event => setRoute(event.target.checked)} disabled={submitting} /> Restore into "{destination?.label ?? 'this folder'}{destination ? ' · ' + routeText(destination) : ''}" anyway</label></div></div>}
      {view.emulated && <div className="sb-warning" role="note"><TriangleAlert size={16} aria-hidden="true" /><span>{EMULATED_WARNING}</span></div>}
      <ul className="sb-notes">
        <li>Your current save files are backed up first. If that backup fails, the restore stops and nothing is changed.</li>
        <li>Cloud sync, like Steam Cloud, can overwrite restored files the next time it syncs. Check the store's sync state first. GameLobbies doesn't control it.</li>
      </ul>
    </>}

    {restoreError && <div className="form-error" role="alert">{restoreError}</div>}
    {block && plan && !submitting && plan.running !== 'running' && <p id={reasonId} className="muted-text sb-reasons">{block}</p>}
    <div className="modal-actions">
      <button type="button" className="secondary-button" disabled={submitting} onClick={onClose}>Cancel</button>
      {restoreError && <button type="button" className="secondary-button" disabled={submitting} onClick={() => setNonce(value => value + 1)}>Refresh preview</button>}
      <button type="button" className="primary-button" disabled={!plan || !!block || submitting} aria-describedby={block && plan?.running !== 'running' ? reasonId : undefined} onClick={() => void submit()}>{submitting ? 'Restoring…' : toChange > 0 ? 'Restore ' + countText(toChange, 'file') : 'Restore'}</button>
    </div>
  </ModalDialog>
}
