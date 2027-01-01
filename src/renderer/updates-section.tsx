// The Updates section of Settings.

import { useEffect, useState } from 'react'
import { CheckCircle2, ClipboardCopy, CloudDownload, FolderOpen, Gamepad2, RefreshCw } from 'lucide-react'
import type { UpdateInfo, UpdateProgress } from '../shared/types'
import { dateLocale, t } from '../shared/i18n'
import packageInfo from '../../package.json'

type Phase = 'idle' | 'checking' | 'installing' | 'restarting'

const message = (error: unknown, fallback: string) => error instanceof Error ? error.message : fallback

function formatBytes(bytes: number) {
  return bytes >= 1024 * 1024 ? (bytes / (1024 * 1024)).toFixed(1) + ' MB' : Math.max(0, Math.round(bytes / 1024)) + ' KB'
}

function DownloadProgress({ progress }: { progress: UpdateProgress | null }) {
  const total = progress?.total
  const percent = progress && total ? Math.min(100, Math.floor(progress.downloaded / total * 100)) : null
  return <div className="scan-progress" role="status" aria-live="polite">
    <div className="scan-bar" role="progressbar" aria-label={t('settings.updateDownload')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent ?? undefined}>
      {percent === null ? <span className="indeterminate" /> : <span style={{ width: percent + '%' }} />}
    </div>
    <div className="scan-line"><b>{t('settings.downloadingUpdate')}</b><span>{percent !== null ? percent + '%' : progress ? formatBytes(progress.downloaded) : t('settings.starting')}</span></div>
  </div>
}

async function copyText(text: string) {
  try { await navigator.clipboard.writeText(text); return }
  catch {  }
  const area = document.createElement('textarea')
  area.value = text
  area.setAttribute('readonly', '')
  area.style.position = 'fixed'
  area.style.opacity = '0'
  document.body.appendChild(area)
  area.select()
  const copied = document.execCommand('copy')
  area.remove()
  if (!copied) throw new Error(t('settings.clipboardUnavailable'))
}

function SupportCard() {
  const [status, setStatus] = useState<{ text: string; error: boolean } | null>(null)
  const [busy, setBusy] = useState(false)
  const copyDiagnostics = async () => {
    setBusy(true)
    setStatus(null)
    try {
      await copyText(await window.lobby.diagnostics.report())
      setStatus({ text: t('settings.copied'), error: false })
    } catch (reason) { setStatus({ text: message(reason, t('settings.diagnosticsCopyFailed')), error: true }) }
    finally { setBusy(false) }
  }
  const openLogs = async () => {
    setStatus(null)
    try { await window.lobby.diagnostics.openLogs() }
    catch (reason) { setStatus({ text: message(reason, t('settings.logsOpenFailed')), error: true }) }
  }
  return <div className="settings-card">
    <div className="card-heading">
      <div><h3>{t('settings.support')}</h3><p>{t('settings.supportHelp')}</p></div>
    </div>
    <div className="settings-actions">
      <button type="button" className="secondary-button" disabled={busy} onClick={() => void copyDiagnostics()}><ClipboardCopy size={16} /> {t('settings.copyDiagnostics')}</button>
      <button type="button" className="secondary-button" onClick={() => void openLogs()}><FolderOpen size={16} /> {t('settings.openLogs')}</button>
    </div>
    {status && (status.error
      ? <div className="form-error" role="alert">{status.text}</div>
      : <div className="update-status" role="status"><CheckCircle2 size={16} /> {status.text}</div>)}
  </div>
}

export function UpdatesSection({ autoCheck, onAutoCheckChange }: { autoCheck: boolean; onAutoCheckChange(enabled: boolean): void }) {
  const [phase, setPhase] = useState<Phase>('idle')
  const [info, setInfo] = useState<UpdateInfo | null>(null)
  const [error, setError] = useState('')
  const [progress, setProgress] = useState<UpdateProgress | null>(null)

  useEffect(() => {
    void window.lobby.updates.last().then(found => { if (found) setInfo(current => current ?? found) }).catch(() => undefined)
    const offProgress = window.lobby.updates.onProgress(setProgress)
    const offReady = window.lobby.updates.onReady(() => setPhase('restarting'))
    return () => { offProgress(); offReady() }
  }, [])

  const busy = phase !== 'idle'
  const check = async () => {
    setPhase('checking')
    setError('')
    try { setInfo(await window.lobby.updates.check()) }
    catch (reason) { setError(message(reason, t('settings.updateCheckFailed'))) }
    finally { setPhase(current => current === 'checking' ? 'idle' : current) }
  }
  const install = async () => {
    setPhase('installing')
    setError('')
    setProgress(null)
    try { await window.lobby.updates.install() }
    catch (reason) {
      setError(message(reason, t('settings.updateInstallFailed')))
      setPhase('idle')
    }
  }

  const date = info?.date ? new Date(info.date).toLocaleDateString(dateLocale(), { year: 'numeric', month: 'long', day: 'numeric' }) : ''
  return <>
    <div className="settings-card">
      <div className="about-mark"><Gamepad2 /></div><h2>GameLobbies</h2>
      <p>{t('settings.aboutVersion', { version: info?.currentVersion ?? packageInfo.version })}</p>
      <p>{t('settings.aboutBuilt')}</p>
      <p>{t('settings.aboutLicense')}</p>
      <p>{t('settings.aboutCredits')}</p>
    </div>
    <div className="settings-card updates-card">
      <div className="card-heading">
        <div><h3>{t('settings.updates')}</h3><p>{t('settings.updatesHelp')}</p></div>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void check()}>
          {phase === 'checking' ? <><RefreshCw size={16} className="spin" /> {t('settings.checking')}</> : <><RefreshCw size={16} /> {t('settings.checkForUpdates')}</>}
        </button>
      </div>
      {error && <div className="form-error" role="alert">{error}</div>}
      {info && !info.available && phase !== 'checking' && <div className="update-status" role="status"><CheckCircle2 size={16} /> {t('settings.upToDate')}</div>}
      {info?.available && <div className="update-available">
        <div className="update-title"><b>{t('settings.updateAvailable', { version: info.version ?? '' })}</b>{date && <span>{t('settings.updateReleased', { date })}</span>}</div>
        {info.notes && <div className="update-notes" tabIndex={0} aria-label={t('settings.releaseNotes')}>{info.notes}</div>}
        {phase === 'installing' && <DownloadProgress progress={progress} />}
        {phase === 'restarting' && <div className="update-status" role="status"><RefreshCw size={16} className="spin" /> {t('settings.restarting')}</div>}
        {phase !== 'installing' && phase !== 'restarting' && <div className="settings-actions">
          <button type="button" className="primary-button" disabled={busy} onClick={() => void install()}><CloudDownload size={16} /> {t('settings.downloadInstall')}</button>
        </div>}
        <small className="update-hint">{t('settings.updateHint')}</small>
      </div>}
      <div className="toggle-row"><div><b>{t('settings.autoCheck')}</b><small>{t('settings.autoCheckHelp')}</small></div><input type="checkbox" checked={autoCheck} onChange={event => onAutoCheckChange(event.target.checked)} /></div>
    </div>
    <SupportCard />
  </>
}
