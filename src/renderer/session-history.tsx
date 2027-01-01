// Play session history and journal on the game page. "Added from Steam" entries are never sessions.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { BookOpen, Copy, Download, ExternalLink, History, Pencil, RefreshCw, Share2, Trash2, X } from 'lucide-react'
import { coverUrl } from './lobby-api'
import { sessionsApi } from './sessions-api'
import { elapsedSeconds, formatClock, formatDate, formatSession, formatTime, useNow } from './format'
import { backloggdSearchUrl, durationSeconds, editProblem, formatRange, fromLocalInput, MAX_NOTE_CHARS, MAX_SESSION_SCREENSHOTS, noteLength, sourceLabel, toLocalInput, utcOffsetMinutes, type SessionCursor, type SessionEntry, type ShareFormat, type StoreAddition } from '../shared/sessions'
import type { RunningGame, Screenshot } from '../shared/types'
import { addedTooltip, mergeActivity } from '../shared/store-time'
import { SteamAddedText, SteamTag } from './steam-added'
import { t } from '../shared/i18n'
import { T } from './language'

const PAGE_SIZE = 50
const errorText = (error: unknown, fallback: string) => error instanceof Error && error.message ? error.message : fallback

type Mode = 'edit' | 'journal' | 'share'

export function SessionHistory({ gameId, title, running, onClose }: { gameId?: string; title?: string; running: RunningGame[]; onClose(): void }) {
  const [sessions, setSessions] = useState<SessionEntry[]>([])
  const [next, setNext] = useState<SessionCursor | undefined>()
  const [storeEntries, setStoreEntries] = useState<StoreAddition[]>([])
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [open, setOpen] = useState<{ id: number; mode: Mode } | null>(null)
  const runningIds = useMemo(() => new Set(running.filter(item => item.state === 'running').map(item => item.gameId)), [running])
  const runKey = running.map(item => item.gameId + ':' + item.state + ':' + item.startedAt).join('|')
  const now = useNow(sessions.some(session => !session.endedAt && runningIds.has(session.gameId)))

  const load = useCallback(async (cursor: SessionCursor | null) => {
    setLoading(true); setError('')
    try {
      const page = await sessionsApi.page(gameId ?? null, cursor, PAGE_SIZE)
      setSessions(current => cursor ? [...current, ...page.sessions.filter(item => !current.some(have => have.id === item.id))] : page.sessions)
      setNext(page.next)
      if (!cursor) setStoreEntries(page.storeEntries ?? [])
    } catch (e) {
      setError(errorText(e, t('stats.historyLoadFailed')))
    } finally {
      setLoading(false)
    }
  }, [gameId])
  useEffect(() => { void load(null) }, [load, runKey])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') onClose() }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  const replace = (entry: SessionEntry) => setSessions(current => current.map(item => item.id === entry.id ? entry : item).sort((a, b) => b.startedAt - a.startedAt || b.id - a.id))
  const remove = async (session: SessionEntry) => {
    const what = (gameId ? '' : session.gameTitle + ', ') + t('stats.sessionWhen', { date: formatDate(session.startedAt), time: formatTime(session.startedAt), duration: formatSession(session.seconds) })
    if (!window.confirm(t('stats.deleteSessionConfirm', { what }))) return
    try {
      await sessionsApi.remove(session.id)
      setSessions(current => current.filter(item => item.id !== session.id))
      if (open?.id === session.id) setOpen(null)
    } catch (e) {
      setError(errorText(e, t('stats.deleteFailed')))
    }
  }
  const toggle = (id: number, mode: Mode) => setOpen(current => current?.id === id && current.mode === mode ? null : { id, mode })

  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal sh-modal" role="dialog" aria-label={t('stats.playHistory')}>
      <div className="modal-head">
        <h2><History size={16} /> {t('stats.playHistory')}{title ? ' · ' + title : ' · ' + t('stats.allGamesLower')}</h2>
        <div className="sh-head-actions">
          <button type="button" title={t('stats.reload')} aria-label={t('stats.reload')} onClick={() => void load(null)} disabled={loading}><RefreshCw size={16} className={loading ? 'spin' : ''} /></button>
          <button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button>
        </div>
      </div>
      <details className="sh-about">
        <summary>{t('stats.aboutHistory')}</summary>
        <p>{t('stats.about1')}</p>
        <p><T id="stats.about2" tags={{ b: text => <b>{text}</b> }} /></p>
        <p><T id="stats.about3" tags={{ b: text => <b>{text}</b> }} /></p>
        <p>{t('stats.about4')}</p>
      </details>
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="sh-list">
        {!loading && sessions.length === 0 && storeEntries.length === 0 && !error && <div className="empty-inline">{t('stats.noSessionsYet')}</div>}
        {mergeActivity(sessions, storeEntries).map(row => {
          if (row.kind === 'steam') return <div key={'steam-' + row.entry.gameId} className="sh-row sh-steam-row" title={addedTooltip(row.entry)}>
            <div className="sh-main">
              <SteamAddedText entry={row.entry} showGame={!gameId} />
              <div className="sh-tags"><SteamTag source={row.entry.source} /></div>
              <span className="gp-dur" />
              <div className="sh-actions" />
            </div>
          </div>
          const session = row.session
          const live = !session.endedAt
          const isRunning = live && runningIds.has(session.gameId)
          const mode = open?.id === session.id ? open.mode : null
          return <div key={session.id} className={'sh-row' + (live ? ' live' : '')}>
            <div className="sh-main">
              <div className="sh-when">
                {!gameId && <b className="sh-game">{session.gameTitle}</b>}
                <b>{formatDate(session.startedAt)}</b>
                <small>{formatRange(session.startedAt, live ? undefined : session.endedAt, formatTime)}</small>
              </div>
              <div className="sh-tags">
                <span className="gp-tag">{sourceLabel(session.source)}</span>
                {live && <span className="gp-tag sh-running">{isRunning ? t('game.running') : t('stats.inProgress')}</span>}
                {session.interrupted && <span className="gp-tag sh-warn" title={t('stats.interruptedTitle')}>{t('game.interrupted')}</span>}
                {session.edited && <span className="gp-tag" title={t('stats.editedTitle')}>{t('game.edited')}</span>}
              </div>
              <span className="gp-dur">{isRunning ? <><span className="gp-live-dot" /> {formatClock(elapsedSeconds(session.startedAt, now))}</> : formatSession(session.seconds)}</span>
              <div className="sh-actions">
                <button type="button" title={live ? t('stats.editAfterEnd') : t('stats.correctTimes')} aria-label={t('stats.editTimes')} disabled={live} aria-pressed={mode === 'edit'} onClick={() => toggle(session.id, 'edit')}><Pencil size={16} /></button>
                <button type="button" title={t('stats.noteAndShots')} aria-label={t('stats.journal')} aria-pressed={mode === 'journal'} onClick={() => toggle(session.id, 'journal')}><BookOpen size={16} /></button>
                <button type="button" title={t('stats.shareSession')} aria-label={t('stats.shareSession')} aria-pressed={mode === 'share'} onClick={() => toggle(session.id, 'share')}><Share2 size={16} /></button>
                <button type="button" className="danger" title={live ? t('stats.deleteAfterEnd') : t('stats.deleteSession')} aria-label={t('stats.deleteSession')} disabled={live} onClick={() => void remove(session)}><Trash2 size={16} /></button>
              </div>
            </div>
            {(session.note || session.screenshots.length > 0) && mode !== 'journal' && <div className="sh-journal-view">
              {session.note && <p>{session.note}</p>}
              {session.screenshots.length > 0 && <div className="sh-shots">{session.screenshots.map(shot => <img key={shot.id} src={coverUrl(shot.src)} alt="" loading="lazy" />)}</div>}
            </div>}
            {mode === 'edit' && <EditTimes session={session} onSaved={entry => { replace(entry); setOpen(null) }} onCancel={() => setOpen(null)} />}
            {mode === 'journal' && <Journal session={session} onSaved={entry => { replace(entry); setOpen(null) }} onCancel={() => setOpen(null)} />}
            {mode === 'share' && <Share session={session} />}
          </div>
        })}
      </div>
      <div className="modal-actions">
        {next && <button type="button" className="secondary-button" disabled={loading} onClick={() => void load(next)}>{loading ? t('common.loading') : t('game.loadMore')}</button>}
        <button type="button" className="secondary-button" onClick={onClose}>{t('common.close')}</button>
      </div>
    </div>
  </div>
}

function EditTimes({ session, onSaved, onCancel }: { session: SessionEntry; onSaved(entry: SessionEntry): void; onCancel(): void }) {
  const originalStart = toLocalInput(session.startedAt)
  const originalEnd = toLocalInput(session.endedAt ?? session.startedAt)
  const [start, setStart] = useState(originalStart)
  const [end, setEnd] = useState(originalEnd)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const startMs = start === originalStart ? session.startedAt : fromLocalInput(start)
  const endMs = end === originalEnd ? session.endedAt ?? null : fromLocalInput(end)
  const problem = editProblem(startMs, endMs, Date.now())
  const save = async () => {
    if (problem || startMs === null || endMs === null) return setError(problem ?? '')
    setBusy(true); setError('')
    try { onSaved(await sessionsApi.update(session.id, startMs, endMs)) } catch (e) { setError(errorText(e, t('stats.saveSessionFailed'))) } finally { setBusy(false) }
  }
  return <form className="sh-panel" onSubmit={event => { event.preventDefault(); void save() }}>
    <div className="sh-fields">
      <label>{t('stats.start')}<input type="datetime-local" value={start} max={toLocalInput(Date.now())} onChange={event => setStart(event.target.value)} /></label>
      <label>{t('stats.end')}<input type="datetime-local" value={end} max={toLocalInput(Date.now())} onChange={event => setEnd(event.target.value)} /></label>
      <div className="sh-new-dur"><span>{t('stats.duration')}</span><b>{startMs !== null && endMs !== null && endMs > startMs ? formatSession(durationSeconds(startMs, endMs)) : '–'}</b></div>
    </div>
    <p className="sh-hint">{t('stats.editHint')}</p>
    {(error || (problem && (start !== originalStart || end !== originalEnd))) && <div className="form-error" role="alert">{error || problem}</div>}
    <div className="sh-panel-actions">
      <button type="button" className="secondary-button" onClick={onCancel}>{t('common.cancel')}</button>
      <button className="primary-button" disabled={busy || !!problem || (start === originalStart && end === originalEnd)}>{t('stats.saveTimes')}</button>
    </div>
  </form>
}

function Journal({ session, onSaved, onCancel }: { session: SessionEntry; onSaved(entry: SessionEntry): void; onCancel(): void }) {
  const [note, setNote] = useState(session.note ?? '')
  const [chosen, setChosen] = useState<string[]>(session.screenshots.map(shot => shot.id))
  const [shots, setShots] = useState<Screenshot[] | null>(null)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let live = true
    window.lobby.screenshots.list(session.gameId).then(list => { if (live) setShots(list) }).catch(() => { if (live) setShots([]) })
    return () => { live = false }
  }, [session.gameId])
  const length = noteLength(note)
  const pick = (id: string) => setChosen(current => current.includes(id) ? current.filter(item => item !== id) : current.length >= MAX_SESSION_SCREENSHOTS ? current : [...current, id])
  const save = async () => {
    setBusy(true); setError('')
    try { onSaved(await sessionsApi.setJournal(session.id, note, chosen)) } catch (e) { setError(errorText(e, t('stats.saveNoteFailed'))) } finally { setBusy(false) }
  }
  return <form className="sh-panel" onSubmit={event => { event.preventDefault(); void save() }}>
    <label className="sh-note">{t('game.note')}
      <textarea value={note} rows={4} placeholder={t('stats.sessionNotePlaceholder')} onChange={event => setNote(event.target.value)} />
      <small className={length > MAX_NOTE_CHARS ? 'sh-over' : ''}>{length} / {MAX_NOTE_CHARS}</small>
    </label>
    <div className="detail-label">{t('stats.screenshotsCount', { chosen: String(chosen.length), max: String(MAX_SESSION_SCREENSHOTS) })}</div>
    {shots === null ? <div className="muted-text">{t('stats.loadingShots')}</div>
      : shots.length === 0 ? <div className="muted-text">{t('stats.noShotsYet')}</div>
        : <div className="sh-shot-picker">{shots.map(shot => <button type="button" key={shot.id} className={'sh-shot' + (chosen.includes(shot.id) ? ' chosen' : '')} aria-pressed={chosen.includes(shot.id)} title={shot.missing ? t('stats.fileMissing') : undefined} onClick={() => pick(shot.id)}>
          {!shot.missing && <img src={coverUrl(shot.src)} alt="" loading="lazy" />}
        </button>)}</div>}
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="sh-panel-actions">
      <button type="button" className="secondary-button" onClick={onCancel}>{t('common.cancel')}</button>
      <button className="primary-button" disabled={busy || length > MAX_NOTE_CHARS}>{t('stats.saveJournal')}</button>
    </div>
  </form>
}

function Share({ session }: { session: SessionEntry }) {
  const [format, setFormat] = useState<ShareFormat>('txt')
  const [text, setText] = useState('')
  const [status, setStatus] = useState('')
  const offset = utcOffsetMinutes(session.startedAt)
  useEffect(() => {
    let live = true
    setText('')
    sessionsApi.shareText(session.id, offset, format).then(value => { if (live) setText(value) }).catch(e => { if (live) setStatus(errorText(e, t('stats.summaryFailed'))) })
    return () => { live = false }
  }, [session.id, session.note, session.startedAt, session.endedAt, offset, format])
  const copy = async () => {
    try { await navigator.clipboard.writeText(text); setStatus(t('stats.copiedClipboard')) } catch { setStatus(t('stats.copyFailed')) }
  }
  const save = async () => {
    try {
      const path = await sessionsApi.export(session.id, offset, format)
      setStatus(path ? t('stats.savedTo', { path }) : '')
    } catch (e) { setStatus(errorText(e, t('stats.saveFileFailed'))) }
  }
  return <div className="sh-panel">
    <div className="sh-share-head">
      <div className="segmented" role="group" aria-label={t('stats.summaryFormat')}>
        <button type="button" className={format === 'txt' ? 'active' : ''} aria-pressed={format === 'txt'} onClick={() => setFormat('txt')}>{t('stats.formatText')}</button>
        <button type="button" className={format === 'md' ? 'active' : ''} aria-pressed={format === 'md'} onClick={() => setFormat('md')}>{t('stats.formatMarkdown')}</button>
      </div>
      <button type="button" className="secondary-button" disabled={!text} onClick={() => void copy()}><Copy size={16} /> {t('game.copy')}</button>
      <button type="button" className="secondary-button" disabled={!text} onClick={() => void save()}><Download size={16} /> {t('stats.saveAs', { format })}</button>
      <a className="external-link sh-link" href={backloggdSearchUrl(session.gameTitle)} title={t('stats.backloggdTitle')}>{t('stats.openBackloggd')} <ExternalLink size={16} /></a>
    </div>
    <textarea className="sh-preview" readOnly value={text} rows={Math.min(14, Math.max(6, text.split('\n').length + 1))} aria-label={t('stats.summaryPreview')} />
    {status && <div className="sh-hint" role="status">{status}</div>}
  </div>
}
