// The storage view: install sizes and uninstall hand-offs (the backend confirms natively).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { HardDrive, RefreshCw } from 'lucide-react'
import type { StorageEntry, StorageProgress, StorageReport } from '../shared/types'
import { formatBytes, sortStorage, type StorageSort } from '../shared/storage'
import { t } from '../shared/i18n'
import { formatDate } from './format'

const SORT_KEY = 'gameLobby.storageSort'
const sorts: StorageSort[] = ['size', 'name', 'lastPlayed']
function storedSort(): StorageSort {
  try {
    const value = window.localStorage.getItem(SORT_KEY)
    return sorts.includes(value as StorageSort) ? value as StorageSort : 'size'
  } catch { return 'size' }
}

export function StorageView({ onOpen, onClose, notice }: { onOpen: (gameId: string) => void; onClose: () => void; notice: (message: string) => void }) {
  const [report, setReport] = useState<StorageReport | null>(null)
  const [sortBy, setSortByState] = useState<StorageSort>(storedSort)
  const [progress, setProgress] = useState<StorageProgress | null>(null)
  const [scanning, setScanning] = useState(false)
  const noticeRef = useRef(notice)
  noticeRef.current = notice
  const setSortBy = (value: StorageSort) => { setSortByState(value); try { window.localStorage.setItem(SORT_KEY, value) } catch {  } }

  const load = useCallback(() => window.lobby.storage.list().then(setReport).catch(error => noticeRef.current(error instanceof Error ? error.message : t('settings.sizesReadFailed'))), [])
  useEffect(() => {
    void load()
    const off = window.lobby.storage.onProgress(setProgress)
    const offLibrary = window.lobby.library.onChanged(() => void load())
    return () => { off(); offLibrary() }
  }, [load])

  const rescan = async () => {
    setScanning(true)
    try { setReport(await window.lobby.storage.rescan()) }
    catch (error) { notice(error instanceof Error ? error.message : t('settings.sizeScanFailed')) }
    finally { setScanning(false); setProgress(null) }
  }
  const uninstall = async (entry: StorageEntry) => {
    if (!entry.uninstall) return
    try { await window.lobby.storage.uninstall(entry.gameId, entry.uninstall.routeIndex) }
    catch (error) { notice(error instanceof Error ? error.message : t('settings.launcherOpenFailed')) }
  }
  const entries = useMemo(() => sortStorage(report?.entries ?? [], sortBy), [report, sortBy])
  const unknown = entries.filter(entry => entry.bytes === undefined).length

  return <div className="storage-view">
    <div className="toolbar" data-tauri-drag-region="deep">
      <h1>{t('settings.storage')}</h1>
      <div className="toolbar-actions">
        <button className="secondary-button" onClick={onClose}>{t('settings.backToLibraryButton')}</button>
        <button className="primary-button" onClick={() => void rescan()} disabled={scanning}><RefreshCw size={16} className={scanning ? 'spin' : ''} /> {scanning ? t('settings.scanning') : t('settings.rescanSizes')}</button>
      </div>
    </div>
    <div className="library-meta">
      <span className="meta-count">{t('settings.installedCount', { count: entries.length })}</span>
      <span className="storage-total"><HardDrive size={16} /> {t('settings.storageTotal', { size: formatBytes(report?.totalBytes ?? 0) }) + (unknown ? ' · ' + t('settings.storageUnknown', { count: unknown }) : '')}</span>
      <span className="meta-spacer" />
      <label className="sort-control">{t('settings.sort')}<select value={sortBy} onChange={event => setSortBy(event.target.value as StorageSort)}><option value="size">{t('settings.sortSize')}</option><option value="name">{t('settings.sortName')}</option><option value="lastPlayed">{t('settings.sortLastPlayed')}</option></select></label>
    </div>
    {scanning && progress && <div className="storage-progress" role="status"><div className="storage-bar"><span style={{ width: (progress.total ? Math.round(progress.done / progress.total * 100) : 0) + '%' }} /></div><small>{t('settings.progressOf', { done: progress.done, total: progress.total })}{progress.title ? ' · ' + progress.title : ''}</small></div>}
    <div className="storage-list">
      {report && !entries.length && <div className="empty"><HardDrive size={30} /><h3>{t('settings.noInstalled')}</h3><p>{t('settings.noInstalledHelp')}</p></div>}
      {entries.map(entry => <div className="storage-row" key={entry.gameId}>
        <button className="storage-title" onClick={() => onOpen(entry.gameId)} title={entry.installPath}>
          <strong>{entry.title}</strong>
          <small>{entry.store}{entry.installPath ? ' · ' + entry.installPath : ' · ' + t('settings.noInstallFolder')}{entry.lastPlayed ? ' · ' + t('settings.playedDate', { date: formatDate(entry.lastPlayed) }) : ''}</small>
        </button>
        <div className="storage-size" title={entry.measuredAt ? t(entry.source === 'manifest' ? 'settings.measuredManifest' : 'settings.measured', { date: formatDate(entry.measuredAt) }) : undefined}>
          {entry.bytes === undefined ? <span className="muted-text">{entry.installPath ? t('settings.notMeasured') : t('common.unknown')}</span> : <>{entry.partial ? '≥ ' : ''}{formatBytes(entry.bytes)}</>}
        </div>
        {entry.uninstall ? <button className="secondary-button" onClick={() => void uninstall(entry)}>{t('settings.uninstall')}</button> : <span />}
      </div>)}
    </div>
  </div>
}
