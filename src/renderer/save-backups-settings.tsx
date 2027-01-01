// Settings cards for save backups: the library search (save-search.tsx), automatic backups, limits, the backup location and the games that have backups.
// Number fields are committed on blur or Enter, never on each keystroke. This is separate from the library export.

import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { FolderOpen, LoaderCircle, TriangleAlert } from 'lucide-react'
import type { SaveBackupOverview, SaveBackupSettings, SaveJob } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { t } from '../shared/i18n'
import { KEEP_MAX, KEEP_MIN, budgetGbText, jobText, overviewSummary, parseBudgetGb, parseKeep } from '../shared/save-backups'
import { SAVE_LIST_LICENCE } from '../shared/save-list-licence'
import { ConfirmDialog, SaveHistorySheet } from './save-backups'
import { SaveSearchCard } from './save-search'
import { formatDate } from './format'

const errorText = (error: unknown) => error instanceof Error && error.message ? error.message : t('saves.wentWrong')
const api = () => window.lobby.saveBackups

export function SaveBackupsSettings({ say }: { say(text: string): void }) {
  const [overview, setOverview] = useState<SaveBackupOverview | null>(null)
  const [loadError, setLoadError] = useState('')
  const [error, setError] = useState('')
  const [saving, setSaving] = useState(false)
  const [keepText, setKeepText] = useState('')
  const [keepError, setKeepError] = useState('')
  const [budgetText, setBudgetText] = useState('')
  const [budgetError, setBudgetError] = useState('')
  const [moveJob, setMoveJob] = useState<SaveJob | null>(null)
  const [moving, setMoving] = useState(false)
  const [deleteOld, setDeleteOld] = useState<{ busy: boolean; error: string } | null>(null)
  const [history, setHistory] = useState<{ gameId: string; title: string } | null>(null)
  const [historyOpen, setHistoryOpen] = useState(false)
  const ticket = useRef(0)
  const lock = useRef(false)
  const ids = { keep: useId(), budget: useId() }

  const adopt = useCallback((next: SaveBackupOverview) => {
    setOverview(next)
    setLoadError('')
    setKeepText(String(next.settings.keep))
    setBudgetText(budgetGbText(next.settings.budgetMb))
    setKeepError(''); setBudgetError('')
  }, [])
  const load = useCallback(() => {
    const mine = ++ticket.current
    return api().overview().then(next => { if (ticket.current === mine) adopt(next) }).catch(caught => { if (ticket.current === mine) setLoadError(errorText(caught)) })
  }, [adopt])
  useEffect(() => {
    void load()
    const offChanged = api().onChanged(() => void load())
    const offProgress = api().onProgress(job => { if (job.operation === 'move') setMoveJob(job) })
    return () => { ticket.current++; offChanged(); offProgress() }
  }, [load])

  if (!overview) return <div className="settings-card sb-settings"><h3>{t('saves.settingsTitle')}</h3>
    {loadError ? <div className="form-error" role="alert">{loadError} <button type="button" className="sb-link" onClick={() => void load()}>{t('common.retry')}</button></div> : <p className="muted-text" role="status">{t('common.loading')}</p>}
  </div>

  const settings = overview.settings
  const job = overview.job ? (moveJob?.id === overview.job.id ? moveJob : overview.job) : null
  const locked = saving || moving || !!job
  const save = async (patch: Partial<Pick<SaveBackupSettings, 'automatic' | 'keep' | 'budgetMb' | 'notifySuccess' | 'notifyFailure'>>) => {
    if (lock.current) return
    lock.current = true; setSaving(true); setError('')
    try { adopt(await api().setSettings(patch)) }
    catch (caught) { setError(errorText(caught)); void load() }
    finally { lock.current = false; setSaving(false) }
  }
  const commitKeep = () => {
    const parsed = parseKeep(keepText)
    if (!parsed.ok) { setKeepError(parsed.error); return }
    setKeepError('')
    if (parsed.value === settings.keep) { setKeepText(String(settings.keep)); return }
    void save({ keep: parsed.value })
  }
  const commitBudget = () => {
    const parsed = parseBudgetGb(budgetText)
    if (!parsed.ok) { setBudgetError(parsed.error); return }
    setBudgetError('')
    if (parsed.value === settings.budgetMb) { setBudgetText(budgetGbText(settings.budgetMb)); return }
    void save({ budgetMb: parsed.value })
  }
  const enter = (commit: () => void, revert: () => void) => (event: React.KeyboardEvent) => {
    if (event.key === 'Enter') { event.preventDefault(); commit() }
    else if (event.key === 'Escape') { revert() }
  }
  const change = async () => {
    if (lock.current) return
    lock.current = true; setMoving(true); setError('')
    try {
      const next = await api().moveStorage()
      if (next) { adopt(next); say(t('saves.movedSaid')) }
    } catch (caught) { setError(errorText(caught)); void load() }
    finally { lock.current = false; setMoving(false); setMoveJob(null) }
  }
  const openFolder = async () => { try { await api().openFolder() } catch (caught) { setError(errorText(caught)) } }
  const removeOld = async () => {
    setDeleteOld({ busy: true, error: '' })
    try { const next = await api().removeOldStorage(); adopt(next); setDeleteOld(null); say(next.message ?? t('saves.oldDeletedSaid')) }
    catch (caught) { setDeleteOld({ busy: false, error: errorText(caught) }) }
  }
  const games = [...overview.games].sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' }))

  const blocked = !overview.available ? t('saves.blockedUnavailable') : moving || job?.operation === 'move' ? t('saves.blockedMoving') : ''

  return <>
    <SaveSearchCard automatic={settings.automatic} blocked={blocked} />
    <div className="settings-card sb-settings">
      <h3>{t('saves.settingsTitle')}</h3>
      <p>{t('saves.settingsIntro')}</p>
      {!overview.available && <div className="sb-alert" role="alert"><TriangleAlert size={16} aria-hidden="true" /><div><b>{t('saves.unavailableTitle')}</b><p>{t('saves.unavailableBody')}</p></div></div>}
      {overview.trackingOff && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> {t('saves.trackingOff')}</p>}
      <label className="toggle-row"><span><b>{t('saves.autoTitle')}</b><small>{t('saves.autoHelp')}</small></span>
        <input type="checkbox" checked={settings.automatic} disabled={locked} onChange={event => void save({ automatic: event.target.checked })} /></label>
      <label className="toggle-row"><span><b>{t('saves.tellMade')}</b><small>{t('saves.tellMadeHelp')}</small></span>
        <input type="checkbox" checked={settings.notifySuccess} disabled={locked} onChange={event => void save({ notifySuccess: event.target.checked })} /></label>
      <label className="toggle-row"><span><b>{t('saves.tellFailed')}</b><small>{t('saves.tellFailedHelp')}</small></span>
        <input type="checkbox" checked={settings.notifyFailure} disabled={locked} onChange={event => void save({ notifyFailure: event.target.checked })} /></label>
      <div className="setting-row">
        <label htmlFor={ids.keep}><span>{t('saves.keepLabel')}</span><small className="setting-help">{t('saves.keepHelp', { min: String(KEEP_MIN), max: String(KEEP_MAX) })}</small></label>
        <div className="sb-numfield">
          <input id={ids.keep} className="sb-num" inputMode="numeric" value={keepText} disabled={locked} aria-invalid={!!keepError} aria-describedby={keepError ? ids.keep + '-e' : undefined}
            onChange={event => { setKeepText(event.target.value); setKeepError('') }} onBlur={commitKeep} onKeyDown={enter(commitKeep, () => { setKeepText(String(settings.keep)); setKeepError('') })} />
          {keepError && <small id={ids.keep + '-e'} className="sb-field-error" role="alert">{keepError}</small>}
        </div>
      </div>
      <div className="setting-row">
        <label htmlFor={ids.budget}><span>{t('saves.budgetLabel')}</span><small className="setting-help">{t('saves.budgetHelp')}</small></label>
        <div className="sb-numfield">
          <input id={ids.budget} className="sb-num" inputMode="decimal" value={budgetText} disabled={locked} aria-invalid={!!budgetError} aria-describedby={budgetError ? ids.budget + '-e' : undefined}
            onChange={event => { setBudgetText(event.target.value); setBudgetError('') }} onBlur={commitBudget} onKeyDown={enter(commitBudget, () => { setBudgetText(budgetGbText(settings.budgetMb)); setBudgetError('') })} />
          {budgetError && <small id={ids.budget + '-e'} className="sb-field-error" role="alert">{budgetError}</small>}
        </div>
      </div>
      {overview.overBudget && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> {t('saves.overBudget')}</p>}
      <div className="setting-row"><span>{t('saves.spaceUsed')}</span><b>{overviewSummary(overview, formatBytes)}</b></div>
      {error && <div className="form-error" role="alert">{error}</div>}
      {saving && <p className="muted-text" role="status">{t('common.saving')}</p>}
    </div>

    <div className="settings-card sb-settings">
      <h3>{t('saves.locationTitle')}</h3>
      <p>{t(settings.customLocation ? 'saves.locationCustom' : 'saves.locationKept')}</p>
      <code className="sb-path block">{settings.location}</code>
      {job && <div className="sb-job"><div className="sb-job-line"><span role="status"><LoaderCircle size={16} className="spin" /> {jobText(job)}</span></div></div>}
      <div className="settings-actions">
        <button type="button" className="secondary-button" disabled={!overview.available} onClick={() => void openFolder()}><FolderOpen size={16} /> {t('saves.openFolder')}</button>
        <button type="button" className="secondary-button" disabled={locked} onClick={() => void change()}>{moving ? t('saves.moving') : t('saves.changeLocation')}</button>
      </div>
      <p className="muted-text sb-help">{t('saves.changeHelp')}</p>
      {settings.previousLocation && <div className="sb-prev">
        <div className="detail-label">{t('saves.oldCopy')}</div>
        <code className="sb-path block">{settings.previousLocation}</code>
        <p className="muted-text">{t('saves.oldCopyHelp')}</p>
        <button type="button" className="secondary-button" disabled={locked} onClick={() => setDeleteOld({ busy: false, error: '' })}>{t('saves.deleteOld')}</button>
      </div>}
    </div>

    <div className="settings-card sb-settings">
      <h3>{t('saves.gamesTitle')}</h3>
      {games.length === 0
        ? <p className="muted-text">{t('saves.gamesEmpty')}</p>
        : <ul className="sb-games">
          {games.map(game => <li key={game.gameId}>
            <div className="sb-game-main"><b>{game.title}</b>{!game.inLibrary && <span className="sb-tag warn">{t('saves.notInLibrary')}</span>}
              <small className="muted-text">{t('saves.backups', { count: String(game.snapshots) })} · {formatBytes(game.bytes)} · {t('saves.lastBackupOn', { date: formatDate(game.lastBackupAt) })}</small></div>
            <button type="button" className="secondary-button sb-small" aria-label={t('saves.historyFor', { title: game.title })} onClick={() => { setHistory({ gameId: game.gameId, title: game.title }); setHistoryOpen(true) }}>{t('saves.viewHistory')}</button>
          </li>)}
        </ul>}
    </div>

    <div className="settings-card sb-settings">
      <h3>{t('saves.sourceTitle')}</h3>
      <p>{t('saves.sourceBody')}</p>
      <details><summary>{t('saves.licence')}</summary>{SAVE_LIST_LICENCE.map(text => <p key={text} className="muted-text">{text}</p>)}</details>
    </div>

    {deleteOld && settings.previousLocation && <ConfirmDialog title={t('saves.deleteOldTitle')} confirm={t('saves.deleteOld')} danger busy={deleteOld.busy} error={deleteOld.error} onConfirm={() => void removeOld()} onCancel={() => setDeleteOld(null)}>
      <p>{t('saves.deleteOldIn')}</p>
      <code className="sb-path block">{settings.previousLocation}</code>
      <p>{t('saves.deleteOldWarn')}</p>
    </ConfirmDialog>}
    {history && <SaveHistorySheet gameId={history.gameId} title={history.title} open={historyOpen} onClose={() => setHistoryOpen(false)} />}
  </>
}
