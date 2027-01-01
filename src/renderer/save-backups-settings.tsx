// Settings cards for save backups: the library search (save-search.tsx), automatic backups, limits, the backup location and the games that have backups.
// Number fields are committed on blur or Enter, never on each keystroke. This is separate from the library export.

import { useCallback, useEffect, useId, useRef, useState } from 'react'
import { FolderOpen, LoaderCircle, TriangleAlert } from 'lucide-react'
import type { SaveBackupOverview, SaveBackupSettings, SaveJob } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { KEEP_MAX, KEEP_MIN, budgetGbText, countText, jobText, overviewSummary, parseBudgetGb, parseKeep } from '../shared/save-backups'
import { SAVE_LIST_LICENCE } from '../shared/save-list-licence'
import { ConfirmDialog, SaveHistorySheet } from './save-backups'
import { SaveSearchCard } from './save-search'
import { formatDate } from './format'

const errorText = (error: unknown) => error instanceof Error && error.message ? error.message : 'Something went wrong'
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

  if (!overview) return <div className="settings-card sb-settings"><h3>Game save backups</h3>
    {loadError ? <div className="form-error" role="alert">{loadError} <button type="button" className="sb-link" onClick={() => void load()}>Try again</button></div> : <p className="muted-text" role="status">Loading…</p>}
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
      if (next) { adopt(next); say('Backups now use the new location. The old copy was kept.') }
    } catch (caught) { setError(errorText(caught)); void load() }
    finally { lock.current = false; setMoving(false); setMoveJob(null) }
  }
  const openFolder = async () => { try { await api().openFolder() } catch (caught) { setError(errorText(caught)) } }
  const removeOld = async () => {
    setDeleteOld({ busy: true, error: '' })
    try { const next = await api().removeOldStorage(); adopt(next); setDeleteOld(null); say(next.message ?? 'The old copy was deleted.') }
    catch (caught) { setDeleteOld({ busy: false, error: errorText(caught) }) }
  }
  const games = [...overview.games].sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: 'base' }))

  const blocked = !overview.available ? "The backup location isn't available, so backups can't be made right now." : moving || job?.operation === 'move' ? 'Backups are being moved. Wait until that has finished.' : ''

  return <>
    <SaveSearchCard automatic={settings.automatic} blocked={blocked} />
    <div className="settings-card sb-settings">
      <h3>Game save backups</h3>
      <p>Copies the save files of your games, so you can go back to an earlier save. This is separate from the library export above, which keeps only your list of games and settings, never save files.</p>
      {!overview.available && <div className="sb-alert" role="alert"><TriangleAlert size={16} aria-hidden="true" /><div><b>The backup location isn't available</b><p>The drive may be disconnected or the folder may have moved. Reconnect it or choose another location below. Backups can't run until then.</p></div></div>}
      {overview.trackingOff && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> Playtime tracking is off, so automatic backups can't run. Turn it on under Playtime and stats.</p>}
      <label className="toggle-row"><span><b>Back up automatically</b><small>A backup is made after a game closes, but only for games GameLobbies tracked while they ran. You can change this for a single game on its page.</small></span>
        <input type="checkbox" checked={settings.automatic} disabled={locked} onChange={event => void save({ automatic: event.target.checked })} /></label>
      <label className="toggle-row"><span><b>Tell me when a backup is made</b><small>Shows a short notice in the corner.</small></span>
        <input type="checkbox" checked={settings.notifySuccess} disabled={locked} onChange={event => void save({ notifySuccess: event.target.checked })} /></label>
      <label className="toggle-row"><span><b>Tell me when a backup fails or is delayed</b><small>These notices stay until you close them.</small></span>
        <input type="checkbox" checked={settings.notifyFailure} disabled={locked} onChange={event => void save({ notifyFailure: event.target.checked })} /></label>
      <div className="setting-row">
        <label htmlFor={ids.keep}><span>Backups to keep for each game</span><small className="setting-help">From {KEEP_MIN} to {KEEP_MAX}. Older backups are removed first. Pinned ones are kept.</small></label>
        <div className="sb-numfield">
          <input id={ids.keep} className="sb-num" inputMode="numeric" value={keepText} disabled={locked} aria-invalid={!!keepError} aria-describedby={keepError ? ids.keep + '-e' : undefined}
            onChange={event => { setKeepText(event.target.value); setKeepError('') }} onBlur={commitKeep} onKeyDown={enter(commitKeep, () => { setKeepText(String(settings.keep)); setKeepError('') })} />
          {keepError && <small id={ids.keep + '-e'} className="sb-field-error" role="alert">{keepError}</small>}
        </div>
      </div>
      <div className="setting-row">
        <label htmlFor={ids.budget}><span>Space limit in GB</span><small className="setting-help">0 means no limit.</small></label>
        <div className="sb-numfield">
          <input id={ids.budget} className="sb-num" inputMode="decimal" value={budgetText} disabled={locked} aria-invalid={!!budgetError} aria-describedby={budgetError ? ids.budget + '-e' : undefined}
            onChange={event => { setBudgetText(event.target.value); setBudgetError('') }} onBlur={commitBudget} onKeyDown={enter(commitBudget, () => { setBudgetText(budgetGbText(settings.budgetMb)); setBudgetError('') })} />
          {budgetError && <small id={ids.budget + '-e'} className="sb-field-error" role="alert">{budgetError}</small>}
        </div>
      </div>
      {overview.overBudget && <p className="sb-note"><TriangleAlert size={16} aria-hidden="true" /> Backups use more space than the limit. Pinned backups and the last remaining backup of each game are always kept, so the total can stay above it.</p>}
      <div className="setting-row"><span>Space used</span><b>{overviewSummary(overview, formatBytes)}</b></div>
      {error && <div className="form-error" role="alert">{error}</div>}
      {saving && <p className="muted-text" role="status">Saving…</p>}
    </div>

    <div className="settings-card sb-settings">
      <h3>Backup location</h3>
      <p>Where your save backups are kept{settings.customLocation ? ', chosen by you.' : '.'}</p>
      <code className="sb-path block">{settings.location}</code>
      {job && <div className="sb-job"><div className="sb-job-line"><span role="status"><LoaderCircle size={16} className="spin" /> {jobText(job)}</span></div></div>}
      <div className="settings-actions">
        <button type="button" className="secondary-button" disabled={!overview.available} onClick={() => void openFolder()}><FolderOpen size={16} /> Open folder</button>
        <button type="button" className="secondary-button" disabled={locked} onClick={() => void change()}>{moving ? 'Moving…' : 'Change location…'}</button>
      </div>
      <p className="muted-text sb-help">When you change the location, your backups are copied there and checked first. The old copy stays where it is until you delete it.</p>
      {settings.previousLocation && <div className="sb-prev">
        <div className="detail-label">Old copy</div>
        <code className="sb-path block">{settings.previousLocation}</code>
        <p className="muted-text">Your backups were copied to the location above. This old copy is not used any more but still takes up space.</p>
        <button type="button" className="secondary-button" disabled={locked} onClick={() => setDeleteOld({ busy: false, error: '' })}>Delete the old copy</button>
      </div>}
    </div>

    <div className="settings-card sb-settings">
      <h3>Games with backups</h3>
      {games.length === 0
        ? <p className="muted-text">No backups yet. Use Find saves in your library above, or open a game and choose its save folder.</p>
        : <ul className="sb-games">
          {games.map(game => <li key={game.gameId}>
            <div className="sb-game-main"><b>{game.title}</b>{!game.inLibrary && <span className="sb-tag warn">Not in your library</span>}
              <small className="muted-text">{countText(game.snapshots, 'backup')} · {formatBytes(game.bytes)} · Last backup {formatDate(game.lastBackupAt)}</small></div>
            <button type="button" className="secondary-button sb-small" aria-label={'View history for ' + game.title} onClick={() => { setHistory({ gameId: game.gameId, title: game.title }); setHistoryOpen(true) }}>View history</button>
          </li>)}
        </ul>}
    </div>

    <div className="settings-card sb-settings">
      <h3>Where folder suggestions come from</h3>
      <p>Source: PCGamingWiki (pcgamingwiki.com), through the community-made Ludusavi manifest by Matthew T. Kennerly. A few more games come from BloodShed's extra manifests for Ludusavi. The lists are part of GameLobbies and are updated with new versions; nothing is looked up online.</p>
      <details><summary>Licence of both lists (MIT)</summary>{SAVE_LIST_LICENCE.map(text => <p key={text} className="muted-text">{text}</p>)}</details>
    </div>

    {deleteOld && settings.previousLocation && <ConfirmDialog title="Delete the old copy?" confirm="Delete the old copy" danger busy={deleteOld.busy} error={deleteOld.error} onConfirm={() => void removeOld()} onCancel={() => setDeleteOld(null)}>
      <p>This deletes the old backup files in:</p>
      <code className="sb-path block">{settings.previousLocation}</code>
      <p>Your backups now live in the new location. Deleting the old copy is permanent and can't be undone.</p>
    </ConfirmDialog>}
    {history && <SaveHistorySheet gameId={history.gameId} title={history.title} open={historyOpen} onClose={() => setHistoryOpen(false)} />}
  </>
}
