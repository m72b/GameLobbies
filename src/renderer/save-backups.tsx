// Save backups on the game page: the section, the folders dialog, the history sheet and the restore dialog.
// The sheet and the dialogs are portalled to the page body because .game-page contains fixed elements.
// A dialog opened from the sheet stays inside it so the sheet's focus trap and Escape handling keep working.
// Wording and gating come from shared/save-backups.ts; failures are always shown, never swallowed.

import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Check, CircleOff, Download, FileText, FolderCog, History, LoaderCircle, Pencil, Pin, PinOff, Plus, RotateCcw, ShieldCheck, TriangleAlert, Undo2, Upload, X } from 'lucide-react'
import type { ImportOutcome, RestoreOutcome, RestorePlan, SaveBackupOutcome, SaveBackupOverride, SaveBackupsView, SaveCandidate, SaveJob, SaveMapping, SaveSnapshot, SaveSnapshotFiles } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { t } from '../shared/i18n'
import { MAX_LABEL, actionBlocks, addFolder, automaticLine, backupSummary, capRows, changedFiles, deleteConfirm, draftDirty, draftFromMapping, draftProblems, draftToInput, emptyDraft, emulatedWarning, folderName, folderSample, importNotice, jobPercent, jobText, keptLine, latestRestorable, moreText, newestFirst, operationText, pairsOf, pairsProblem, reasonText, removeMappingText, restoreBlock, restoreConfirmation, restoreHeadline, resultText, routeText, saveBackupState, sourceText, stateInfo, type FolderPairs, type MappingDraft, type SaveState } from '../shared/save-backups'
import { T } from './language'
import { Fold } from './fold'
import { Sheet } from './sheet'
import { formatDate, formatTime } from './format'
import './save-backups.css'

const errorText = (error: unknown, fallback = t('saves.wentWrong')) => error instanceof Error && error.message ? error.message : fallback
const api = () => window.lobby.saveBackups
const when = (ms: number) => t('saves.dateAt', { date: formatDate(ms), time: formatTime(ms) })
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
    return api().get(gameId).then(next => { if (ticket.current === mine) adopt(next) }).catch(caught => { if (ticket.current === mine) setError(errorText(caught, t('saves.loadFailed'))) })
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
      <button type="button" className="secondary-button" data-autofocus onClick={onCancel} disabled={busy}>{t('common.cancel')}</button>
      <button type="button" className={'primary-button' + (danger ? ' sb-danger' : '')} onClick={onConfirm} disabled={busy}>{busy ? t('saves.workingDots') : confirm}</button>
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
      {job.cancellable && onCancel && <button type="button" className="secondary-button sb-small" onClick={onCancel} disabled={cancelling}>{cancelling ? t('saves.cancelling') : t('common.cancel')}</button>}</div>
    <div className={'sb-bar' + (percent === null ? ' indeterminate' : '')} role="progressbar" aria-label={operationText(job.operation)} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined}><span style={percent === null ? undefined : { width: percent + '%' }} /></div>
  </div>
}

export function PathList({ roots }: { roots: Array<{ id: string; path: string; exists?: boolean }> }) {
  return <ul className="sb-paths">{roots.map(root => <li key={root.id}><code>{root.path}</code>{root.exists === false && <span className="sb-tag warn">{t('saves.notFound')}</span>}</li>)}</ul>
}

export function SaveBackupsSection({ gameId, title }: { gameId: string; title: string }) {
  const sb = useSaveBackups(gameId)
  const { view, error } = sb
  const { busy, status, setStatus, run } = useActions()
  const [configure, setConfigure] = useState<{ initial?: MappingDraft } | null>(null)
  const [history, setHistory] = useState<{ restore: boolean } | null>(null)
  const [cancelling, setCancelling] = useState(false)
  const reasonId = useId()
  const state = view ? saveBackupState(view) : null
  const blocks = view ? actionBlocks(view) : null
  useEffect(() => { if (!view?.job) setCancelling(false) }, [view?.job])

  if (!view || !state || !blocks) return <Fold name="saves" title={t('saves.title')} className="sb-section"
    after={error && <div className="form-error" role="alert">{error} <button type="button" className="sb-link" onClick={() => void sb.reload()}>{t('common.retry')}</button></div>}>
    {!error && <p className="muted-text" role="status">{t('saves.loadingBackups')}</p>}
  </Fold>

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
    if (picked) setConfigure({ initial: { ...addFolder(emptyDraft(), picked).draft, label: 'Save files' } }) // i18n-same: saved as the folder name
  })
  const backup = () => run('backup', async () => {
    const outcome = await api().create(gameId)
    sb.adopt(outcome.view)
    return backupOutcomeText(outcome)
  })
  const reasons = [blocks.backup && blocks.backup === blocks.restore ? t('saves.bothUnavailable', { reason: blocks.backup }) : '', blocks.backup && blocks.backup !== blocks.restore ? t('saves.backupUnavailable', { reason: blocks.backup }) : '', blocks.restore && blocks.backup !== blocks.restore ? t('saves.restoreUnavailable', { reason: blocks.restore }) : ''].filter(Boolean)

  const interrupted = view.interrupted && <div className="sb-alert" role="alert">
      <TriangleAlert size={16} aria-hidden="true" />
      <div>
        <b>{t('saves.interruptedTitle')}</b>
        <p>{t('saves.interruptedBody', { when: when(view.interrupted.startedAt), replaced: t('saves.files', { count: String(view.interrupted.replaced) }), added: t('saves.files', { count: String(view.interrupted.added) }) })}</p>
        <p>{t('saves.interruptedHelp')}</p>
        <div className="sb-actions">
          <button type="button" className="primary-button" disabled={frozen} onClick={() => void run('recover', async () => { sb.adopt(await api().recover(view.interrupted!.id, 'undo')); return t('saves.restoreUndone') })}><Undo2 size={16} /> {t('saves.undoRestore')}</button>
          <button type="button" className="secondary-button" disabled={frozen} onClick={() => void run('recover', async () => { sb.adopt(await api().recover(view.interrupted!.id, 'keep')); return t('saves.filesKept') })}>{t('saves.keepFiles')}</button>
        </div>
      </div>
    </div>

  return <Fold name="saves" title={t('saves.title')} className="sb-section" busy={!!job} summary={<StateBadge state={state} job={job} />} before={interrupted} after={<>
    <StatusLine status={status} />
    {configure && <ConfigureDialog gameId={gameId} view={view} initial={configure.initial} adopt={sb.adopt} onClose={() => setConfigure(null)} />}
    <SaveHistorySheet gameId={gameId} title={title} open={!!history} restoreLatest={history?.restore} onClose={() => setHistory(null)} />
  </>}>
    {info.hint && state !== 'interrupted' && <p className="sb-hint">{info.hint}</p>}

    {job && <JobBar job={job} cancelling={cancelling} onCancel={() => void cancel(job.id)} />}

    {(view.mappings.length > 0 || view.snapshots.length > 0) && <dl className="sb-facts">
      <div><dt>{t('saves.lastBackup')}</dt><dd>{view.lastBackupAt ? when(view.lastBackupAt) : t('common.never')}</dd></div>
      <div><dt>{t('saves.backupsLabel')}</dt><dd>{backupSummary(view.snapshots.length, view.totalBytes, formatBytes)}</dd></div>
      {last && <div className="wide"><dt>{t('saves.lastResult')}</dt><dd className={last.state === 'failed' || last.state === 'interrupted' ? 'sb-result bad' : 'sb-result'}>{(last.state === 'failed' || last.state === 'interrupted') && <TriangleAlert size={16} aria-hidden="true" />}{resultText(last)} <span className="muted-text">({when(last.finishedAt)})</span></dd></div>}
    </dl>}

    {view.mappings.length > 0 && <ul className="sb-maps" aria-label={t('saves.saveFolders')}>
      {view.mappings.map(mapping => <li key={mapping.id} className="sb-map">
        <div className="sb-map-head"><b>{mapping.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(mapping)}</span><span className="sb-tag">{sourceText(mapping)}</span>{!mapping.enabled && <span className="sb-tag warn">{t('saves.turnedOff')}</span>}{mapping.missing && <span className="sb-tag warn">{t('saves.folderNotFound')}</span>}</span></div>
        <PathList roots={mapping.roots} />
        <small className="muted-text">{mapping.snapshotCount === 0 ? t('saves.noBackups') : t('saves.backups', { count: String(mapping.snapshotCount) })}{mapping.lastBackupAt ? ' · ' + t('saves.lastDate', { date: formatDate(mapping.lastBackupAt) }) : ''}</small>
      </li>)}
    </ul>}

    {state === 'none' && <SetupPanel gameId={gameId} frozen={frozen} onUse={(candidate: SaveCandidate) => run('use', async () => { sb.adopt(await api().useCandidate(gameId, candidate.id)); return t('saves.nowBackingUp', { label: candidate.label }) })} onChoose={() => void chooseFolder()} />}

    {view.emulated && <div className="sb-warning" role="note"><TriangleAlert size={16} aria-hidden="true" /><span>{emulatedWarning()}</span></div>}

    <div className="sb-auto">
      <label className="sb-field"><span>{t('saves.autoForGame')}</span>
        <select value={view.override} disabled={frozen} onChange={event => { const value = event.target.value as SaveBackupOverride; void run('override', async () => { sb.adopt(await api().setOverride(gameId, value)) }) }}>
          <option value="default">{t('saves.overrideDefault')}</option><option value="on">{t('saves.overrideOn')}</option><option value="off">{t('saves.overrideOff')}</option>
        </select>
      </label>
      <p className="muted-text">{auto.text}</p>
      {auto.note && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> {auto.note}</p>}
    </div>

    <div className="sb-actions" role="group" aria-label={t('saves.actionsLabel')}>
      <button type="button" className="primary-button" disabled={!!blocks.backup || frozen} aria-describedby={reasons.length ? reasonId : undefined} onClick={() => void backup()}>{busy === 'backup' ? <><LoaderCircle size={16} className="spin" /> {t('saves.backingUp')}</> : <>{t('saves.backUpNow')}</>}</button>
      <button type="button" className="secondary-button" onClick={() => setHistory({ restore: false })}><History size={16} /> {t('saves.viewHistory')}</button>
      <button type="button" className="secondary-button" disabled={!!blocks.configure || frozen} aria-describedby={blocks.configure ? reasonId : undefined} onClick={() => setConfigure({})}><FolderCog size={16} /> {t('saves.configureFolders')}</button>
      <button type="button" className="secondary-button" disabled={!!blocks.restore || frozen} aria-describedby={reasons.length ? reasonId : undefined} onClick={() => setHistory({ restore: true })}><RotateCcw size={16} /> {t('saves.restoreButton')}</button>
    </div>
    <div id={reasonId} className="sb-reasons">{reasons.map(text => <p key={text} className="muted-text">{text}</p>)}{blocks.configure && <p className="muted-text">{t('saves.configureUnavailable', { reason: blocks.configure })}</p>}</div>
  </Fold>
}

function backupOutcomeText(outcome: SaveBackupOutcome): string {
  const base = outcome.created > 0 ? t('saves.backupsMade', { count: String(outcome.created) }) : outcome.unchanged > 0 ? t('saves.nothingChanged') : t('saves.noBackupMade')
  return outcome.warning ? base + ' ' + outcome.warning : base
}

function SetupPanel({ gameId, frozen, onUse, onChoose }: { gameId: string; frozen: boolean; onUse(candidate: SaveCandidate): void; onChoose(): void }) {
  const [list, setList] = useState<SaveCandidate[] | null>(null)
  const [error, setError] = useState('')
  const [again, setAgain] = useState(0)
  useEffect(() => {
    let live = true
    setList(null); setError('')
    api().detect(gameId).then(next => { if (live) setList(next) }).catch(caught => { if (live) setError(errorText(caught, t('saves.detectFailed'))) })
    return () => { live = false }
  }, [gameId, again])
  const usable = (list ?? []).filter(item => item.confidence !== 'notFound')
  const exact = usable.filter(item => item.confidence === 'exact')
  const intro = !list ? '' : exact.length ? t('saves.introExact') : usable.length ? t('saves.introMaybe') : list.length ? t('saves.introNone') : t('saves.introUnknown')
  return <div className="sb-setup">
    {!list && !error && <p className="muted-text" role="status">{t('saves.lookingFolders')}</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {intro && <p>{intro}</p>}
    {list && list.length > 0 && <ul className="sb-cands">
      {list.map(item => <li key={item.id} className={'sb-cand ' + item.confidence}>
        <div className="sb-map-head"><b>{item.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(item)}</span><span className={'sb-tag' + (item.confidence === 'exact' ? ' ok' : ' warn')}>{item.confidence === 'exact' ? t('saves.looksRight') : item.confidence === 'choose' ? t('saves.notSure') : t('saves.notFound')}</span></span></div>
        {item.confidence === 'notFound' && <p className="muted-text">{t('saves.expectedBelow', { count: item.roots.length })}</p>}
        <PathList roots={item.roots} />
        {item.note && <p className="muted-text">{item.note}</p>}
        {item.confidence !== 'notFound' && <button type="button" className={item.confidence === 'exact' ? 'primary-button' : 'secondary-button'} disabled={frozen} aria-label={t('saves.useFolderFor', { label: item.label })} onClick={() => onUse(item)}>{t('saves.useFolder')}</button>}
      </li>)}
    </ul>}
    <div className="sb-actions">
      <button type="button" className="secondary-button" disabled={frozen} onClick={onChoose}><Plus size={16} /> {t('saves.chooseFolder')}</button>
      <button type="button" className="secondary-button" disabled={frozen || (!list && !error)} onClick={() => setAgain(value => value + 1)}>{t('saves.searchAgain')}</button>
    </div>
  </div>
}

function folderMeta(folder: MappingDraft['folders'][number]): string {
  if (folder.exists === false) return t('saves.notFoundNow')
  return folder.files === undefined ? '' : t('saves.files', { count: String(folder.files) }) + ' · ' + formatBytes(folder.bytes ?? 0)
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
      return { draft: { ...next.draft, label: next.draft.label || 'Save files' }, base: current?.base ?? emptyDraft() } // i18n-same
    })
    return undefined
  })
  const save = () => run('save', async () => {
    if (!editing || draftProblems(editing.draft).length) return
    adopt(await api().setMapping(gameId, draftToInput(editing.draft)))
    setEditing(null)
    return t('saves.savedDot')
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
    <ModalDialog title={editing ? (editing.draft.id ? t('saves.editLocation') : t('saves.addLocation')) : t('saves.saveFolders')} wide onRequestClose={request}>
      {!editing && <>
        {view.mappings.length === 0 && <p className="muted-text">{t('saves.noFolders')}</p>}
        <ul className="sb-maps">
          {view.mappings.map(mapping => <li key={mapping.id} className="sb-map">
            <div className="sb-map-head"><b>{mapping.label}</b><span className="sb-tags"><span className="sb-tag">{routeText(mapping)}</span><span className="sb-tag">{sourceText(mapping)}</span>{!mapping.enabled && <span className="sb-tag warn">{t('saves.turnedOff')}</span>}{mapping.missing && <span className="sb-tag warn">{t('saves.folderNotFound')}</span>}</span></div>
            <PathList roots={mapping.roots} />
            <div className="sb-actions">
              <button type="button" className="secondary-button sb-small" onClick={() => setEditing({ draft: draftFromMapping(mapping), base: draftFromMapping(mapping) })}><Pencil size={16} /> {t('common.edit')}</button>
              <button type="button" className="secondary-button sb-small" onClick={() => { setRemoveError(''); setRemoving(mapping) }}>{t('saves.removeDots')}</button>
            </div>
          </li>)}
        </ul>
        <StatusLine status={status} />
        <div className="modal-actions">
          <button type="button" className="secondary-button" disabled={!!busy} onClick={() => void pick()}><Plus size={16} /> {t('saves.addFolder')}</button>
          <button type="button" className="primary-button" data-autofocus onClick={onClose}>{t('common.done')}</button>
        </div>
      </>}
      {editing && draft && <form className="sb-form" onSubmit={event => { event.preventDefault(); void save() }}>
        <label>{t('saves.name')}<input data-autofocus value={draft.label} maxLength={MAX_LABEL} onChange={event => change({ label: event.target.value })} placeholder={t('saves.namePlaceholder')} /></label>
        <label>{t('saves.gameVersion')}
          <select value={draft.routeKey} onChange={event => change({ routeKey: event.target.value })}>
            <option value="">{t('saves.anyVersion')}</option>
            {!routeKnown && <option value={draft.routeKey}>{t('saves.versionGone', { version: draft.routeKey })}</option>}
            {view.routes.map(item => <option key={item.key} value={item.key}>{item.label}</option>)}
          </select>
          <small className="sb-help">{t('saves.versionHelp')}</small>
        </label>
        <div className="sb-folders" role="group" aria-label={t('saves.folders')}>
          <div className="detail-label">{t('saves.folders')}</div>
          <ul>
            {draft.folders.map(folder => <li key={folder.path}>
              <div className="sb-folder-main"><code className="sb-path">{folder.path}</code>{folderMeta(folder) && <small className="muted-text">{folderMeta(folder)}</small>}
                {folder.warning && <p className="inline-warning">{folder.warning}</p>}
                {folder.tooLarge && <p className="sb-too-large">{t('saves.tooLarge')}</p>}</div>
              <button type="button" className="sb-icon" aria-label={t('saves.removeFolderPath', { path: folder.path })} title={draft.folders.length <= 1 ? t('saves.folderNeeded') : t('saves.removeFolder')} disabled={draft.folders.length <= 1 || !!busy} onClick={() => change({ folders: draft.folders.filter(item => item.path !== folder.path) })}><X size={16} /></button>
            </li>)}
          </ul>
          <button type="button" className="secondary-button sb-small" disabled={!!busy} onClick={() => void pick()}><Plus size={16} /> {busy === 'browse' ? t('saves.choosing') : t('saves.addFolder')}</button>
        </div>
        <label>{t('saves.leaveOut')}<textarea rows={3} value={draft.exclusions} onChange={event => change({ exclusions: event.target.value })} placeholder={t('saves.leaveOutPlaceholder')} /></label>
        <label className="toggle-row"><span><b>{t('saves.backUpFolder')}</b><small>{t('saves.backUpFolderHelp')}</small></span><input type="checkbox" checked={draft.enabled} onChange={event => change({ enabled: event.target.checked })} /></label>
        {problems.length > 0 && <ul className="sb-problems" aria-label={t('saves.toFix')}>{problems.map(text => <li key={text}>{text}</li>)}</ul>}
        <StatusLine status={status} />
        {discard
          ? <div className="sb-discard" role="alert"><span>{t('saves.discardQuestion')}</span>
            <div className="sb-actions"><button type="button" className="secondary-button" autoFocus onClick={() => setDiscard(false)}>{t('saves.keepEditing')}</button>
              <button type="button" className="primary-button sb-danger" onClick={() => { setDiscard(false); if (initial && !editing.draft.id) onClose(); else setEditing(null) }}>{t('saves.discardChanges')}</button></div></div>
          : <div className="modal-actions">
            <button type="button" className="secondary-button" disabled={!!busy} onClick={() => { if (dirty) setDiscard(true); else if (initial && !draft.id) onClose(); else setEditing(null) }}>{t('common.cancel')}</button>
            <button type="submit" className="primary-button" disabled={problems.length > 0 || !!busy}>{busy === 'save' ? t('common.saving') : t('common.save')}</button>
          </div>}
      </form>}
    </ModalDialog>
    {removing && (() => {
      const text = removeMappingText(removing)
      return <ConfirmDialog title={text.title} confirm={t('saves.stopBacking')} danger busy={removeBusy} error={removeError} onConfirm={() => void remove()} onCancel={() => setRemoving(null)}><p>{text.message}</p></ConfirmDialog>
    })()}
  </>
}

export function SaveHistorySheet({ gameId, title, open, onClose, restoreLatest }: { gameId: string; title: string; open: boolean; onClose(): void; restoreLatest?: boolean }) {
  const close = useCallback(() => { if (!closeTopDialog()) onClose() }, [onClose])
  return createPortal(<InSheet.Provider value><Sheet open={open} title={t('saves.historyTitle')} subtitle={title} onClose={close}><HistoryContent gameId={gameId} title={title} restoreLatest={restoreLatest} /></Sheet></InSheet.Provider>, document.body)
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

  if (!view) return <div className="sb-history">{error ? <div className="form-error" role="alert">{error} <button type="button" className="sb-link" onClick={() => void sb.reload()}>{t('common.retry')}</button></div> : <p className="muted-text" role="status">{t('saves.loadingHistory')}</p>}</div>

  const frozen = !!busy || !!view.job
  const toggle = (id: string) => setSelected(current => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next })
  const allSelected = snaps.length > 0 && snaps.every(item => selected.has(item.id))
  const pin = (item: SaveSnapshot) => run('pin:' + item.id, async () => { sb.adopt(await api().update(item.id, item.label ?? null, !item.pinned)); return item.pinned ? t('saves.unpinned') : t('saves.pinned') })
  const rename = (item: SaveSnapshot, text: string) => run('rename:' + item.id, async () => { sb.adopt(await api().update(item.id, text.trim() || null, item.pinned)); setRenaming(null); return text.trim() ? t('saves.renamed') : t('saves.nameRemoved') })
  const exportOne = (item: SaveSnapshot) => run('export:' + item.id, async () => { const path = await api().export(item.id); return path ? t('saves.savedTo', { path }) : undefined })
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
      setStatus({ error: false, text: t('saves.deleted', { count: String(deleting.length) }) })
      setDeleting(null)
    } catch (caught) { setDeleteError(errorText(caught)) }
    finally { setDeleteBusy(false) }
  }
  const text = deleting ? deleteConfirm(deleting) : null

  return <div className="sb-history">
    <div className="sb-toolbar">
      <span className="sb-count">{backupSummary(snaps.length, view.totalBytes, formatBytes)}</span>
      <div className="sb-actions">
        <button type="button" className="secondary-button sb-small" disabled={frozen} onClick={() => void importOne()}><Upload size={16} /> {busy === 'import' ? t('saves.importing') : t('saves.importDots')}</button>
      </div>
    </div>
    {view.job && <JobBar job={view.job} />}
    {snaps.length > 0 && <div className="sb-selectbar">
      <label className="sb-check-row"><input type="checkbox" checked={allSelected} onChange={() => setSelected(allSelected ? new Set() : new Set(snaps.map(item => item.id)))} /> {t('saves.selectAll')}</label>
      <span role="status" className="muted-text">{selected.size > 0 ? t('saves.selectedCount', { count: String(selected.size) }) : ''}</span>
      {selected.size > 0 && <div className="sb-actions">
        <button type="button" className="secondary-button sb-small sb-danger-text" disabled={frozen} onClick={() => { setDeleteError(''); setDeleting(snaps.filter(item => selected.has(item.id))) }}>{t('saves.deleteDots')}</button>
        <button type="button" className="secondary-button sb-small" onClick={() => setSelected(new Set())}>{t('saves.clearSelection')}</button>
      </div>}
    </div>}
    {imported && <div className={'sb-alert' + (imported.warning ? '' : ' info')} role={imported.warning ? 'alert' : 'status'}>
      {imported.warning ? <TriangleAlert size={16} aria-hidden="true" /> : <Check size={16} aria-hidden="true" />}
      <div><p>{imported.text}</p>{imported.warning && <p><b>{imported.warning}</b></p>}<button type="button" className="sb-link" onClick={() => setImported(null)}>{t('saves.dismiss')}</button></div>
    </div>}
    <StatusLine status={status} />
    {snaps.length === 0
      ? <div className="gp-empty">{t('saves.historyEmpty')}</div>
      : <ul className="sb-snaps">
        {snaps.map(item => {
          const stamp = when(item.createdAt)
          const editing = renaming?.id === item.id
          return <li key={item.id} className={'sb-snap' + (item.missing ? ' missing' : '')}>
            <input type="checkbox" className="sb-check" checked={selected.has(item.id)} onChange={() => toggle(item.id)} aria-label={t('saves.selectBackup', { stamp })} />
            <div className="sb-snap-main">
              <div className="sb-snap-title"><b>{stamp}</b>{item.label && !editing && <span className="sb-snap-label">{item.label}</span>}</div>
              <div className="sb-tags"><span className="sb-tag">{reasonText(item.reason)}</span><span className="sb-tag">{routeText(item)}</span>{item.pinned && <span className="sb-tag ok">{t('saves.pinnedTag')}</span>}{item.missing && <span className="sb-tag warn">{t('saves.filesMissing')}</span>}</div>
              <small className="muted-text">{t('saves.files', { count: String(item.files) })} · {formatBytes(item.bytes)}</small>
              {item.missing && <p className="inline-warning">{t('saves.missingWarning')}</p>}
              {editing && renaming && <form className="sb-rename" onSubmit={event => { event.preventDefault(); void rename(item, renaming.text) }}>
                <input data-autofocus value={renaming.text} maxLength={80} aria-label={t('saves.backupName')} placeholder={t('saves.nameBackup')} onChange={event => setRenaming({ id: item.id, text: event.target.value })} />
                <button type="submit" className="primary-button sb-small" disabled={frozen}>{t('common.save')}</button>
                <button type="button" className="secondary-button sb-small" onClick={() => setRenaming(null)}>{t('common.cancel')}</button>
              </form>}
            </div>
            <div className="sb-snap-actions">
              <button type="button" className="sb-icon" aria-pressed={item.pinned} aria-label={item.pinned ? t('saves.unpinBackup', { stamp }) : t('saves.pinBackup', { stamp })} title={item.pinned ? t('saves.unpin') : t('saves.pinTitle')} disabled={frozen} onClick={() => void pin(item)}>{item.pinned ? <PinOff size={16} /> : <Pin size={16} />}</button>
              <button type="button" className="sb-icon" aria-label={t('saves.renameBackup', { stamp })} title={t('saves.rename')} disabled={frozen} onClick={() => setRenaming({ id: item.id, text: item.label ?? '' })}><Pencil size={16} /></button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => setViewing(item)}><FileText size={16} /> {t('saves.viewFiles')}</button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => void exportOne(item)}><Download size={16} /> {busy === 'export:' + item.id ? t('saves.exporting') : t('saves.export')}</button>
              <button type="button" className="secondary-button sb-small" disabled={item.missing || frozen} onClick={() => setRestoring(item)}><RotateCcw size={16} /> {t('saves.restoreButton')}</button>
            </div>
          </li>
        })}
      </ul>}

    {viewing && <FilesDialog snapshot={viewing} view={view} onClose={() => setViewing(null)} />}
    {restoring && <RestoreDialog key={restoring.id} snapshot={restoring} view={view} onRestored={outcome => sb.adopt(outcome.view)} onClose={() => setRestoring(null)} />}
    {deleting && text && <ConfirmDialog title={text.title} confirm={text.confirm} danger busy={deleteBusy} error={deleteError} onConfirm={() => void confirmDelete()} onCancel={() => setDeleting(null)}>
      <p>{text.message}</p>
      {text.pinnedMessage && <p className="sb-pinned-note"><Pin size={16} aria-hidden="true" /> <b>{text.pinnedMessage}</b> {t('saves.pinnedDeleted')}</p>}
    </ConfirmDialog>}
  </div>
}

function FilesDialog({ snapshot, view, onClose }: { snapshot: SaveSnapshot; view: SaveBackupsView; onClose(): void }) {
  const [data, setData] = useState<SaveSnapshotFiles | null>(null)
  const [error, setError] = useState('')
  useEffect(() => {
    let live = true
    api().files(snapshot.id).then(next => { if (live) setData(next) }).catch(caught => { if (live) setError(errorText(caught, t('saves.filesFailed'))) })
    return () => { live = false }
  }, [snapshot.id])
  const roots = useMemo(() => new Map(view.mappings.filter(mapping => mapping.id === snapshot.mappingId).flatMap(mapping => mapping.roots.map(root => [root.id, root.path] as const))), [view.mappings, snapshot.mappingId])
  const capped = data ? capRows(data.files, 500, data.total) : null
  const several = new Set(data?.files.map(file => file.rootId)).size > 1
  return <ModalDialog title={t('saves.filesTitle')} wide onRequestClose={onClose}>
    <p className="muted-text">{when(snapshot.createdAt)} · {t('saves.files', { count: String(snapshot.files) })} · {formatBytes(snapshot.bytes)}</p>
    {!data && !error && <p className="muted-text" role="status">{t('saves.loadingFiles')}</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {capped && data && <>
      {data.files.length === 0 && <p className="muted-text">{t('saves.noFiles')}</p>}
      <ul className="sb-files" tabIndex={0} aria-label={t('saves.filesTitle')}>
        {capped.shown.map(file => <li key={file.rootId + '|' + file.path}><code>{several ? folderName(roots.get(file.rootId) ?? file.rootId) + ' / ' : ''}{file.path}</code><small>{formatBytes(file.bytes)} · {formatDate(file.modifiedAt)}</small></li>)}
        {capped.hidden > 0 && <li className="sb-more">{moreText(capped.hidden)}</li>}
      </ul>
    </>}
    <div className="modal-actions"><button type="button" className="primary-button" data-autofocus onClick={onClose}>{t('common.close')}</button></div>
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
    api().previewRestore(snapshot.id, target, pairs ?? undefined).then(next => { if (live) { setPlan(next); setDraftPairs(pairsOf(next)) } }).catch(caught => { if (live) setPlanError(errorText(caught, t('saves.previewFailed'))) }).finally(() => { if (live) setLoading(false) })
    return () => { live = false }
  }, [snapshot.id, target, nonce, pairs])

  const pairsChanged = !!pairs && JSON.stringify(pairs) !== JSON.stringify(draftPairs)
  const block = result ? '' : pairsChanged ? t('saves.pressUseFolders') : restoreBlock(plan, choice, submitting)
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
  const rootName = (id: string) => folderName(plan?.roots.find(root => root.id === id)?.path ?? t('saves.folder'))
  const severalRoots = (plan?.roots.length ?? 0) > 1
  const toChange = plan ? plan.add + plan.replace : 0
  const reasonId = useId()
  const destination = view.mappings.find(mapping => mapping.id === (plan?.mappingId ?? target))

  if (result) return <ModalDialog title={t('saves.restoreFinished')} onRequestClose={onClose}>
    <p role="status"><b>{t('saves.filesRestored', { count: String(result.restored) })}</b></p>
    <p>{result.preRestoreId ? t('saves.restoredBackedUp') : t('saves.restoredNoBackup')}</p>
    <p className="muted-text">{t('saves.cloudSync')}</p>
    <div className="modal-actions"><button type="button" className="primary-button" data-autofocus onClick={onClose}>{t('common.done')}</button></div>
  </ModalDialog>

  return <ModalDialog title={t('saves.restoreTitle')} wide onRequestClose={() => { if (!submitting) onClose() }}>
    <p><T id="saves.backupFrom" values={{ when: when(snapshot.createdAt), reason: reasonText(snapshot.reason), route: routeText(snapshot), files: t('saves.files', { count: String(snapshot.files) }), size: formatBytes(snapshot.bytes) }} tags={{ b: text => <b>{text}</b> }} /></p>
    {view.mappings.length === 0
      ? <div className="form-error" role="alert">{t('saves.noRestoreFolder')}</div>
      : showPicker
        ? <label>{t('saves.restoreInto')}
          <select data-autofocus value={mappingId} onChange={event => { setPairs(null); setMappingId(event.target.value) }} disabled={submitting}>
            {!own && <option value="">{t('saves.chooseAFolder')}</option>}
            {view.mappings.map(mapping => <option key={mapping.id} value={mapping.id}>{mapping.label} · {routeText(mapping)}{mapping.id === snapshot.mappingId ? ' ' + t('saves.whereMade') : ''}</option>)}
          </select>
          {!own && <small className="sb-help">{t('saves.folderGone')}</small>}
        </label>
        : null}

    {loading && <p className="muted-text" role="status">{t('saves.checking')}</p>}
    {planError && <div className="form-error" role="alert">{planError} <button type="button" className="sb-link" onClick={() => setNonce(value => value + 1)}>{t('common.retry')}</button></div>}

    {plan && <>
      {(plan.foldersUnsure || pairs) && destination ? <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div>
        <p>{t('saves.unsureParts')}</p>
        {plan.roots.map((root, index) => <label key={root.id}>{t('saves.partOf', { index: index + 1, files: folderSample(plan, root.id) })}
          <select value={draftPairs[root.id] ?? ''} disabled={submitting} onChange={event => setDraftPairs(current => ({ ...current, [root.id]: event.target.value }))}>
            {destination.roots.map(folder => <option key={folder.id} value={folder.id}>{folder.path}</option>)}
          </select>
        </label>)}
        {pairsProblem(draftPairs) && <p role="alert">{pairsProblem(draftPairs)}</p>}
        <button type="button" className="secondary-button sb-small" disabled={submitting || !!pairsProblem(draftPairs) || (!!pairs && !pairsChanged)} onClick={() => setPairs({ ...draftPairs })}>{pairs && !pairsChanged ? t('saves.foldersChosen') : t('saves.useTheseFolders')}</button>
      </div></div> : <div className="sb-dest"><div className="detail-label">{t('saves.restoringInto')}</div><PathList roots={plan.roots} /></div>}
      <p role="status"><b>{restoreHeadline(plan)}</b>{keptLine(plan) && ' ' + keptLine(plan)}</p>
      <dl className="sb-counts"><div><dt>{t('saves.countAdded')}</dt><dd>{plan.add}</dd></div><div><dt>{t('saves.countReplaced')}</dt><dd>{plan.replace}</dd></div><div><dt>{t('saves.countSame')}</dt><dd>{plan.same}</dd></div><div><dt>{t('saves.countKept')}</dt><dd>{plan.kept}</dd></div></dl>
      {changes.length > 0 && <>
        <div className="detail-label">{t('saves.willChange')}</div>
        <ul className="sb-files" tabIndex={0} aria-label={t('saves.willChange')}>
          {capped.shown.map(file => <li key={file.rootId + '|' + file.path}><span className={'sb-act ' + file.action}>{file.action === 'add' ? t('saves.actAdd') : t('saves.actReplace')}</span><code>{severalRoots ? rootName(file.rootId) + ' / ' : ''}{file.path}</code><small>{formatBytes(file.bytes)}</small></li>)}
          {capped.hidden > 0 && <li className="sb-more">{moreText(capped.hidden)}</li>}
        </ul>
      </>}

      {plan.running === 'running' && <div className="sb-alert" role="alert"><TriangleAlert size={16} aria-hidden="true" /><div><b>{t('saves.gameRunning')}</b><p>{plan.runningDetail || t('saves.closeGame')}</p><button type="button" className="secondary-button sb-small" disabled={loading} onClick={() => setNonce(value => value + 1)}>{t('saves.checkAgain')}</button></div></div>}
      {plan.running === 'unknown' && <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div><p>{plan.runningDetail || t('saves.cantTell')}</p>
        <label className="sb-check-row"><input type="checkbox" checked={closed} onChange={event => setClosed(event.target.checked)} disabled={submitting} /> {t('saves.iClosed')}</label></div></div>}
      {plan.differentRoute && <div className="sb-warning"><TriangleAlert size={16} aria-hidden="true" /><div><p>{snapshot.routeLabel ? t('saves.madeFromRoute', { route: snapshot.routeLabel }) : t('saves.madeFromOther')}</p>
        <label className="sb-check-row"><input type="checkbox" checked={route} onChange={event => setRoute(event.target.checked)} disabled={submitting} /> {t('saves.restoreAnyway', { target: (destination?.label ?? t('saves.thisFolder')) + (destination ? ' · ' + routeText(destination) : '') })}</label></div></div>}
      {view.emulated && <div className="sb-warning" role="note"><TriangleAlert size={16} aria-hidden="true" /><span>{emulatedWarning()}</span></div>}
      <ul className="sb-notes">
        <li>{t('saves.noteBackedUp')}</li>
        <li>{t('saves.noteCloud')}</li>
      </ul>
    </>}

    {restoreError && <div className="form-error" role="alert">{restoreError}</div>}
    {block && plan && !submitting && plan.running !== 'running' && <p id={reasonId} className="muted-text sb-reasons">{block}</p>}
    <div className="modal-actions">
      <button type="button" className="secondary-button" disabled={submitting} onClick={onClose}>{t('common.cancel')}</button>
      {restoreError && <button type="button" className="secondary-button" disabled={submitting} onClick={() => setNonce(value => value + 1)}>{t('saves.refreshPreview')}</button>}
      <button type="button" className="primary-button" disabled={!plan || !!block || submitting} aria-describedby={block && plan?.running !== 'running' ? reasonId : undefined} onClick={() => void submit()}>{submitting ? t('saves.restoring') : toChange > 0 ? t('saves.restoreFiles', { count: String(toChange) }) : t('saves.restore')}</button>
    </div>
  </ModalDialog>
}
