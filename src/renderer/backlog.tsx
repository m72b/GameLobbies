// Status, the Finished panel and the completion history on the game page.
// Ticking Finished is the only thing that opens the panel; closing it without saving changes nothing.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { Pencil, RotateCcw, Trash2, X } from 'lucide-react'
import { MAX_COMPLETION_NOTE, OUTCOMES, STATUS_NAMES, finishSeconds, hoursOptions, hoursText, isFinished, parseHours, parseHoursMemory, rememberChoice, secondsAfter, sessionDay, startingChoice, type Completion, type CompletionInput, type FinishInfo, type FinishMoment, type GameBacklog, type HoursChoice, type Outcome, type StatusEntry } from '../shared/backlog'
import { formatDate, formatSession, formatTotal } from './format'
import { formatDay, todayIso } from './game-notes'
import { Fold } from './fold'
import './backlog.css'

const HOURS_KEY = 'gameLobby.finishHours'
const LISTED_SESSIONS = 50
const readHours = () => { try { return parseHoursMemory(window.localStorage.getItem(HOURS_KEY)) } catch { return parseHoursMemory(null) } }
const errorText = (error: unknown) => error instanceof Error ? error.message : 'Could not save'

export function useStatuses() {
  const [list, setList] = useState<StatusEntry[]>([])
  const reload = useCallback(async () => { try { setList(await window.lobby.backlog.list()) } catch { /* the side menu shows no statuses */ } }, [])
  useEffect(() => window.lobby.backlog.onChanged(() => void reload()), [reload])
  return { list, reload }
}

export function useGameBacklog(gameId: string, libraryVersion: number) {
  const [data, setData] = useState<GameBacklog | null>(null)
  useEffect(() => { setData(null) }, [gameId])
  useEffect(() => {
    let live = true
    const load = () => window.lobby.backlog.get(gameId).then(next => { if (live) setData(next) }).catch(() => {})
    void load()
    const off = window.lobby.backlog.onChanged(event => { if (event.gameId === gameId) void load() })
    return () => { live = false; off() }
  }, [gameId, libraryVersion])
  return { data, setData }
}

function OutcomePicker({ value, onChange }: { value: Outcome; onChange(next: Outcome): void }) {
  return <div className="segmented bk-outcomes" role="group" aria-label="How did it end?">
    {OUTCOMES.map(item => <button key={item} type="button" className={value === item ? 'active' : ''} aria-pressed={value === item} onClick={() => onChange(item)}>{STATUS_NAMES[item]}</button>)}
  </div>
}

function FinishDialog({ gameId, title, onClose, onSaved }: { gameId: string; title: string; onClose(): void; onSaved(next: GameBacklog): void }) {
  const [info, setInfo] = useState<FinishInfo | null>(null)
  const [outcome, setOutcome] = useState<Outcome>('completed')
  const [when, setWhen] = useState('')
  const [day, setDay] = useState(todayIso())
  const [hours, setHours] = useState<HoursChoice>('page')
  const [own, setOwn] = useState('')
  const [forAll, setForAll] = useState(false)
  const [full, setFull] = useState(false)
  const [note, setNote] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let live = true
    window.lobby.backlog.finishInfo(gameId).then(next => {
      if (!live) return
      setInfo(next)
      setWhen(next.sessions[0] ? 's' + next.sessions[0].id : 'day')
      setHours(startingChoice(readHours(), gameId, hoursOptions(next)))
    }).catch(caught => { if (live) setError(errorText(caught)) })
    return () => { live = false }
  }, [gameId])

  const options = useMemo(() => info ? hoursOptions(info) : [], [info])
  const moment: FinishMoment = when === 'day' ? { kind: 'day', day } : when.startsWith('s') ? { kind: 'session', id: Number(when.slice(1)) } : { kind: 'unknown' }
  const session = moment.kind === 'session' ? info?.sessions.find(item => item.id === moment.id) : undefined
  const total = hours === 'own' ? parseHours(own) : options.find(item => item.id === hours)?.seconds ?? null
  const badHours = hours === 'own' && own.trim() !== '' && total === null
  const after = info ? secondsAfter(info.sessions, moment) : 0
  const result = info ? finishSeconds(total, info.sessions, moment) : null
  const completed = outcome === 'completed'

  const save = async () => {
    if (badHours) { setError('Type the hours as a number, for example 46 or 46.5.'); return }
    setBusy(true); setError('')
    try {
      const next = await window.lobby.backlog.finish(gameId, {
        outcome, full: completed && full, note,
        date: moment.kind === 'day' ? day : session ? sessionDay(session) : null,
        sessionId: session?.id ?? null,
        finishSeconds: result || null
      })
      try { window.localStorage.setItem(HOURS_KEY, JSON.stringify(rememberChoice(readHours(), gameId, hours, forAll))) } catch { /* asks again next time */ }
      onSaved(next)
    } catch (caught) { setError(errorText(caught)); setBusy(false) }
  }

  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <form className="modal bk-finish" role="dialog" aria-modal="true" aria-label={'Finished ' + title} onSubmit={event => { event.preventDefault(); void save() }} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>Finished {title}</h2><button type="button" aria-label="Close" onClick={onClose}><X size={16} /></button></div>
      <div className="bk-question">How did it end?</div>
      <OutcomePicker value={outcome} onChange={setOutcome} />
      {info && <>
        <label>{completed ? 'Which session is the finish date?' : 'Which session was your last?'}
          <select value={when} autoFocus onChange={event => setWhen(event.target.value)}>
            {info.sessions.slice(0, LISTED_SESSIONS).map(item => <option key={item.id} value={'s' + item.id}>{formatDate(item.startedAt)} · {formatSession(item.seconds)}</option>)}
            <option value="day">{info.sessions.length > 0 ? 'Another date' : 'Choose a date'}</option>
            <option value="unknown">I don’t know</option>
          </select>
        </label>
        {when === 'day' && <label>Date<input type="date" value={day} min="1970-01-01" max="2200-12-31" required onChange={event => setDay(event.target.value)} /></label>}
        <label>Hours
          <select value={hours} onChange={event => { setHours(event.target.value as HoursChoice); setForAll(false) }}>
            {options.map(item => <option key={item.id} value={item.id}>{item.name}{item.seconds === null ? '' : ' · ' + formatTotal(item.seconds)}</option>)}
          </select>
        </label>
        {hours === 'own' && <label>Hours in total<input inputMode="decimal" value={own} placeholder="For example 46.5" aria-invalid={badHours} onChange={event => { setOwn(event.target.value); setError('') }} /></label>}
        {!!result && <p className="muted-text bk-result">{completed ? 'Time to finish: ' : 'Played until then: '}<b>{formatTotal(result)}</b>{after > 0 && total !== null ? ' (' + formatTotal(total) + ' minus ' + formatTotal(after) + ' played after it)' : ''}. Older hours without a date count as played before it.</p>}
        {hours !== 'own' && options.length > 2 && <label className="toggle-row"><span>Use these hours for all games</span><input type="checkbox" checked={forAll} onChange={event => setForAll(event.target.checked)} /></label>}
        {completed && <label className="toggle-row"><span>100% complete</span><input type="checkbox" checked={full} onChange={event => setFull(event.target.checked)} /></label>}
        <label>Note (optional)<textarea value={note} rows={2} maxLength={MAX_COMPLETION_NOTE} onChange={event => setNote(event.target.value)} /></label>
        <p className="muted-text">This is saved only in GameLobbies.</p>
      </>}
      {!info && !error && <div className="empty-inline">Preparing…</div>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="modal-actions"><button type="button" className="secondary-button" onClick={onClose}>Cancel</button><button className="primary-button" disabled={!info || busy}>Save</button></div>
    </form>
  </div>
}

export function StatusBlock({ gameId, title, backlog }: { gameId: string; title: string; backlog: ReturnType<typeof useGameBacklog> }) {
  const { data, setData } = backlog
  const [finishing, setFinishing] = useState(false)
  const [error, setError] = useState('')
  useEffect(() => { setFinishing(false); setError('') }, [gameId])
  const status = data?.status ?? null
  const finished = isFinished(status)
  const change = (next: 'backlog' | 'playing' | null) => {
    setError('')
    window.lobby.backlog.setStatus(gameId, next).then(setData).catch(caught => setError(errorText(caught)))
  }
  return <>
    <div className="chip-group compact bk-status" role="group" aria-label="Status">
      {(['backlog', 'playing'] as const).map(item => <button key={item} type="button" className={'chip' + (status === item ? ' active' : '')} aria-pressed={status === item} disabled={!data || finished} title={finished ? 'Untick Finished first' : status === item ? 'Click again to clear' : undefined} onClick={() => change(status === item ? null : item)}>{STATUS_NAMES[item]}</button>)}
    </div>
    <label className="bk-finished"><input type="checkbox" checked={finished} disabled={!data} onChange={() => finished ? change('playing') : setFinishing(true)} /> Finished{finished && <span className="muted-text"> · {STATUS_NAMES[status]}</span>}</label>
    {finished && <button type="button" className="yn-link bk-replay" title="Unticks Finished for a new round. The history stays." onClick={() => change('playing')}><RotateCcw size={12} /> Start a replay</button>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {finishing && <FinishDialog gameId={gameId} title={title} onClose={() => setFinishing(false)} onSaved={next => { setData(next); setFinishing(false) }} />}
  </>
}

export function StatusDialog({ game, libraryVersion, onClose }: { game: { id: string; title: string }; libraryVersion: number; onClose(): void }) {
  const backlog = useGameBacklog(game.id, libraryVersion)
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal" role="dialog" aria-modal="true" aria-label={'Status of ' + game.title} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>Status of {game.title}</h2><button type="button" aria-label="Close" onClick={onClose}><X size={16} /></button></div>
      <StatusBlock gameId={game.id} title={game.title} backlog={backlog} />
      <div className="modal-actions"><button type="button" autoFocus className="secondary-button" onClick={onClose}>Done</button></div>
    </div>
  </div>
}

function EntryForm({ gameId, entry, onClose, onSaved }: { gameId: string; entry: Completion; onClose(): void; onSaved(next: GameBacklog): void }) {
  const startHours = entry.finishSeconds === null ? '' : hoursText(entry.finishSeconds)
  const [draft, setDraft] = useState<CompletionInput>({ outcome: entry.outcome, date: entry.date, sessionId: entry.sessionId, finishSeconds: entry.finishSeconds, full: entry.full, note: entry.note })
  const [hours, setHours] = useState(startHours)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const save = async () => {
    const seconds = hours === startHours ? entry.finishSeconds : hours.trim() === '' ? null : parseHours(hours)
    if (hours.trim() !== '' && hours !== startHours && seconds === null) { setError('Type the hours as a number, for example 46 or 46.5.'); return }
    setBusy(true); setError('')
    try { onSaved(await window.lobby.backlog.saveCompletion(gameId, entry.id, { ...draft, finishSeconds: seconds, full: draft.outcome === 'completed' && draft.full, sessionId: draft.date === entry.date ? entry.sessionId : null })) }
    catch (caught) { setError(errorText(caught)); setBusy(false) }
  }
  return <form className="yn-fields bk-edit" onSubmit={event => { event.preventDefault(); void save() }}>
    <OutcomePicker value={draft.outcome} onChange={outcome => setDraft({ ...draft, outcome })} />
    <label>Date (empty if unknown)<input type="date" value={draft.date ?? ''} min="1970-01-01" max="2200-12-31" onChange={event => setDraft({ ...draft, date: event.target.value || null })} /></label>
    <label>Hours<input inputMode="decimal" value={hours} onChange={event => { setHours(event.target.value); setError('') }} /></label>
    {draft.outcome === 'completed' && <label className="bk-check"><input type="checkbox" checked={draft.full} onChange={event => setDraft({ ...draft, full: event.target.checked })} /> 100% complete</label>}
    <label>Note<textarea value={draft.note} rows={2} maxLength={MAX_COMPLETION_NOTE} onChange={event => setDraft({ ...draft, note: event.target.value })} /></label>
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="yn-form-actions"><button type="button" className="secondary-button" onClick={onClose}>Cancel</button><button className="primary-button" disabled={busy}>Save</button></div>
  </form>
}

const entryDate = (entry: Pick<Completion, 'date'>) => entry.date ? formatDay(entry.date) : 'Unknown date'

export function CompletionHistory({ gameId, backlog }: { gameId: string; backlog: ReturnType<typeof useGameBacklog> }) {
  const { data, setData } = backlog
  const [editing, setEditing] = useState<number | null>(null)
  const [error, setError] = useState('')
  useEffect(() => { setEditing(null); setError('') }, [gameId])
  const list = data?.completions ?? []
  if (list.length === 0) return null
  const remove = (entry: Completion) => {
    if (!window.confirm('Delete this entry from the completion history? The status of the game stays as it is.')) return
    setError('')
    window.lobby.backlog.deleteCompletion(gameId, entry.id).then(setData).catch(caught => setError(errorText(caught)))
  }
  return <Fold side name="completions" title="Finish history" summary={list.length > 1 ? list.length + ' · ' + entryDate(list[0]) : entryDate(list[0])} after={error && <div className="form-error" role="alert">{error}</div>}>
    <ul className="bk-history">{list.map(entry => <li key={entry.id}>
      {editing === entry.id
        ? <EntryForm gameId={gameId} entry={entry} onClose={() => setEditing(null)} onSaved={next => { setData(next); setEditing(null) }} />
        : <>
          <div className="bk-entry"><b>{STATUS_NAMES[entry.outcome]}{entry.full ? ' · 100%' : ''}</b><small>{entryDate(entry)}{entry.finishSeconds !== null ? ' · ' + formatTotal(entry.finishSeconds) : ''}</small>{entry.note && <p>{entry.note}</p>}</div>
          <button type="button" className="gp-icon" title="Edit entry" aria-label={'Edit the entry of ' + entryDate(entry)} onClick={() => setEditing(entry.id)}><Pencil size={16} /></button>
          <button type="button" className="gp-icon" title="Delete entry" aria-label={'Delete the entry of ' + entryDate(entry)} onClick={() => remove(entry)}><Trash2 size={16} /></button>
        </>}
    </li>)}</ul>
  </Fold>
}
