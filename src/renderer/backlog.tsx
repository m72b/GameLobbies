// Status, the Finished panel and the completion history on the game page.
// Only ticking Finished or choosing Use Backloggd's status opens the panel; closing it without saving changes nothing.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Pencil, RotateCcw, Trash2, X } from 'lucide-react'
import { MAX_COMPLETION_NOTE, OUTCOMES, STATUS_NAMES, finishSeconds, hoursOptions, hoursText, isFinished, parseHours, parseHoursMemory, rememberChoice, secondsAfter, sessionDay, startingChoice, type Completion, type CompletionInput, type FinishInfo, type FinishMoment, type GameBacklog, type HoursChoice, type Outcome, type StatusEntry } from '../shared/backlog'
import { formatDate, formatSession, formatTotal } from './format'
import { formatDay, todayIso } from './game-notes'
import { BackloggdList, HOURS_KEY, useBackloggdList, type StatusOffer } from './backloggd-fields'
import { Fold } from './fold'
import { t } from '../shared/i18n'
import { T, useLanguage } from './language'
import './backlog.css'

const LISTED_SESSIONS = 50
const readHours = () => { try { return parseHoursMemory(window.localStorage.getItem(HOURS_KEY)) } catch { return parseHoursMemory(null) } }
const errorText = (error: unknown) => error instanceof Error ? error.message : t('game.couldNotSave')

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
  return <div className="segmented bk-outcomes" role="group" aria-label={t('game.howEnded')}>
    {OUTCOMES.map(item => <button key={item} type="button" className={value === item ? 'active' : ''} aria-pressed={value === item} onClick={() => onChange(item)}>{STATUS_NAMES[item]}</button>)}
  </div>
}

function FinishDialog({ gameId, title, start, canAdd, onClose, onSaved }: { gameId: string; title: string; start?: { outcome: Outcome; day: string | null }; canAdd: boolean; onClose(): void; onSaved(next: GameBacklog): void }) {
  const [info, setInfo] = useState<FinishInfo | null>(null)
  const [outcome, setOutcome] = useState<Outcome>(start?.outcome ?? 'completed')
  const [when, setWhen] = useState('')
  const [day, setDay] = useState(start?.day || todayIso())
  const [hours, setHours] = useState<HoursChoice>('page')
  const [own, setOwn] = useState('')
  const [forAll, setForAll] = useState(false)
  const [full, setFull] = useState(false)
  const [note, setNote] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [offer, setOffer] = useState(false)
  const [add, setAdd] = useState(false)
  const [saved, setSaved] = useState(false)
  const dialogRef = useRef<HTMLFormElement>(null)
  useEffect(() => {
    setOffer(false)
    if (!canAdd) return
    let live = true
    window.lobby.backloggd.game(gameId).then(game => { if (live) setOffer(!!game.page && !game.excluded) }).catch(() => undefined)
    return () => { live = false }
  }, [gameId, canAdd])
  useEffect(() => {
    let live = true
    window.lobby.backlog.finishInfo(gameId).then(next => {
      if (!live) return
      setInfo(next)
      setWhen(start?.day ? 'day' : next.sessions[0] ? 's' + next.sessions[0].id : 'day')
      setHours(startingChoice(readHours(), gameId, hoursOptions(next)))
    }).catch(caught => { if (live) setError(errorText(caught)) })
    return () => { live = false }
  }, [gameId])

  const language = useLanguage()
  const options = useMemo(() => info ? hoursOptions(info) : [], [info, language])
  const moment: FinishMoment = when === 'day' ? { kind: 'day', day } : when.startsWith('s') ? { kind: 'session', id: Number(when.slice(1)) } : { kind: 'unknown' }
  const session = moment.kind === 'session' ? info?.sessions.find(item => item.id === moment.id) : undefined
  const total = hours === 'own' ? parseHours(own) : options.find(item => item.id === hours)?.seconds ?? null
  const badHours = hours === 'own' && own.trim() !== '' && total === null
  const after = info ? secondsAfter(info.sessions, moment) : 0
  const result = info ? finishSeconds(total, info.sessions, moment) : null
  const completed = outcome === 'completed'
  const resultDetail = result && after > 0 && total !== null ? ' ' + t('game.minusAfter', { total: formatTotal(total), after: formatTotal(after) }) : ''

  const entry: CompletionInput = {
    outcome, full: completed && full, note,
    date: moment.kind === 'day' ? day : session ? sessionDay(session) : null,
    sessionId: session?.id ?? null,
    finishSeconds: result || null
  }
  const adding = offer && add
  const list = useBackloggdList(gameId, adding, { completion: { ...entry, id: 0 }, seconds: total })
  useEffect(() => { if (saved) dialogRef.current?.focus() }, [saved, list.queued])

  // Saving here never waits for Backloggd. If its list is still loading, the panel stays open with it.
  const save = async () => {
    if (saved) return
    if (badHours) { setError(t('game.hoursBad')); return }
    const ready = !list.loading && list.view !== null
    setBusy(true); setError('')
    try {
      const next = await window.lobby.backlog.finish(gameId, entry)
      try { window.localStorage.setItem(HOURS_KEY, JSON.stringify(rememberChoice(readHours(), gameId, hours, forAll))) } catch { /* asks again next time */ }
      onSaved(next)
    } catch (caught) { setError(errorText(caught)); setBusy(false); return }
    setBusy(false)
    if (!adding || ready && list.count === 0) { onClose(); return }
    setSaved(true)
    if (ready) void list.send()
  }

  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <form className={'modal bk-finish' + (adding ? ' blf-modal' : '')} ref={dialogRef} tabIndex={-1} role="dialog" aria-modal="true" aria-label={t('game.finishedTitle', { title })} onSubmit={event => { event.preventDefault(); void save() }} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>{t('game.finishedTitle', { title })}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      {saved && !list.queued && <p className="blf-note" role="status">{t('accounts.blSaved')}</p>}
      {!saved && <><div className="bk-question">{t('game.howEnded')}</div>
      <OutcomePicker value={outcome} onChange={setOutcome} /></>}
      {info && !saved && <>
        <label>{completed ? t('game.whichFinish') : t('game.whichLast')}
          <select value={when} autoFocus onChange={event => setWhen(event.target.value)}>
            {info.sessions.slice(0, LISTED_SESSIONS).map(item => <option key={item.id} value={'s' + item.id}>{formatDate(item.startedAt)} · {formatSession(item.seconds)}</option>)}
            <option value="day">{info.sessions.length > 0 ? t('game.anotherDate') : t('game.chooseDate')}</option>
            <option value="unknown">{t('game.dontKnow')}</option>
          </select>
        </label>
        {when === 'day' && <label>{t('game.date')}<input type="date" value={day} min="1970-01-01" max="2200-12-31" required onChange={event => setDay(event.target.value)} /></label>}
        <label>{t('game.hours')}
          <select value={hours} onChange={event => { setHours(event.target.value as HoursChoice); setForAll(false) }}>
            {options.map(item => <option key={item.id} value={item.id}>{item.name}{item.seconds === null ? '' : ' · ' + formatTotal(item.seconds)}</option>)}
          </select>
        </label>
        {hours === 'own' && <label>{t('game.hoursTotal')}<input inputMode="decimal" value={own} placeholder={t('game.hoursExample')} aria-invalid={badHours} onChange={event => { setOwn(event.target.value); setError('') }} /></label>}
        {!!result && <p className="muted-text bk-result">{completed ? <T id="game.resultFinish" values={{ time: formatTotal(result), detail: resultDetail }} tags={{ b: text => <b>{text}</b> }} /> : <T id="game.resultPlayed" values={{ time: formatTotal(result), detail: resultDetail }} tags={{ b: text => <b>{text}</b> }} />}</p>}
        {hours !== 'own' && options.length > 2 && <label className="toggle-row"><span>{t('game.useForAll', { source: options.find(item => item.id === hours)?.name ?? '' })}<small>{t('game.useForAllHelp')}</small></span><input type="checkbox" checked={forAll} onChange={event => setForAll(event.target.checked)} /></label>}
        {completed && <label className="toggle-row"><span>{t('game.fullComplete')}</span><input type="checkbox" checked={full} onChange={event => setFull(event.target.checked)} /></label>}
        <label>{t('game.noteOptional')}<textarea value={note} rows={2} maxLength={MAX_COMPLETION_NOTE} onChange={event => setNote(event.target.value)} /></label>
        {offer && <label className="toggle-row"><span>{t('accounts.blAddTo')}<small>{t('accounts.blAddHelp')}</small></span><input type="checkbox" checked={add} disabled={busy} onChange={event => setAdd(event.target.checked)} /></label>}
        {!adding && <p className="muted-text">{t('game.savedOnlyHere')}</p>}
      </>}
      {adding && <BackloggdList list={list} title={title} />}
      {!info && !error && <div className="empty-inline">{t('game.preparing')}</div>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="modal-actions">{saved
        ? <>
          <button type="button" className={list.queued ? 'primary-button' : 'secondary-button'} onClick={onClose}>{list.queued ? t('common.done') : t('common.close')}</button>
          {!list.queued && <button type="button" className="primary-button" disabled={list.busy || list.count === 0} onClick={() => void list.send()}>{t('accounts.blAddItems', { count: list.count })}</button>}
        </>
        : <>
          <button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
          <button className="primary-button" disabled={!info || busy}>{adding && list.count > 0 ? t('accounts.blSaveAdd', { count: list.count }) : t('common.save')}</button>
        </>}</div>
    </form>
  </div>
}

/** `canAdd`: Backloggd is connected and the game isn't hidden or left out. `offer`: another status seen there. */
export function StatusBlock({ gameId, title, backlog, canAdd, offer }: { gameId: string; title: string; backlog: ReturnType<typeof useGameBacklog>; canAdd: boolean; offer?: StatusOffer | null }) {
  const { data, setData } = backlog
  const [finishing, setFinishing] = useState<'own' | { outcome: Outcome; day: string | null } | null>(null)
  const [error, setError] = useState('')
  useEffect(() => { setFinishing(null); setError('') }, [gameId])
  const status = data?.status ?? null
  const finished = isFinished(status)
  const change = (next: 'backlog' | 'playing' | null) => {
    setError('')
    window.lobby.backlog.setStatus(gameId, next).then(setData).catch(caught => setError(errorText(caught)))
  }
  return <>
    <div className="chip-group compact bk-status" role="group" aria-label={t('game.status')}>
      {(['backlog', 'playing'] as const).map(item => <button key={item} type="button" className={'chip' + (status === item ? ' active' : '')} aria-pressed={status === item} disabled={!data || finished} title={finished ? t('game.untickFirst') : status === item ? t('game.clickToClear') : undefined} onClick={() => change(status === item ? null : item)}>{STATUS_NAMES[item]}</button>)}
    </div>
    <label className="bk-finished"><input type="checkbox" checked={finished} disabled={!data} onChange={() => finished ? change('playing') : setFinishing('own')} /> {t('game.finished')}{finished && <span className="muted-text"> · {STATUS_NAMES[status]}</span>}</label>
    {finished && <button type="button" className="yn-link bk-replay" title={t('game.replayTitle')} onClick={() => change('playing')}><RotateCcw size={12} /> {t('game.startReplay')}</button>}
    {offer && <div className="bl-offer">
      <p>{t('accounts.blStatusThere', { status: STATUS_NAMES[offer.status] })}</p>
      <button type="button" className="secondary-button" onClick={() => offer.status === 'playing' || offer.status === 'backlog' ? change(offer.status) : setFinishing({ outcome: offer.status, day: offer.finishedOn })}>{t('accounts.blUseStatus')}</button>
    </div>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {finishing && <FinishDialog key={gameId} gameId={gameId} title={title} start={finishing === 'own' ? undefined : finishing} canAdd={canAdd && finishing === 'own'} onClose={() => setFinishing(null)} onSaved={setData} />}
  </>
}

export function StatusDialog({ game, libraryVersion, canAdd, onClose }: { game: { id: string; title: string }; libraryVersion: number; canAdd: boolean; onClose(): void }) {
  const backlog = useGameBacklog(game.id, libraryVersion)
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal" role="dialog" aria-modal="true" aria-label={t('game.statusOf', { title: game.title })} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>{t('game.statusOf', { title: game.title })}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      <StatusBlock gameId={game.id} title={game.title} backlog={backlog} canAdd={canAdd} />
      <div className="modal-actions"><button type="button" autoFocus className="secondary-button" onClick={onClose}>{t('common.done')}</button></div>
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
    if (hours.trim() !== '' && hours !== startHours && seconds === null) { setError(t('game.hoursBad')); return }
    setBusy(true); setError('')
    try { onSaved(await window.lobby.backlog.saveCompletion(gameId, entry.id, { ...draft, finishSeconds: seconds, full: draft.outcome === 'completed' && draft.full, sessionId: draft.date === entry.date ? entry.sessionId : null })) }
    catch (caught) { setError(errorText(caught)); setBusy(false) }
  }
  return <form className="yn-fields bk-edit" onSubmit={event => { event.preventDefault(); void save() }}>
    <OutcomePicker value={draft.outcome} onChange={outcome => setDraft({ ...draft, outcome })} />
    <label>{t('game.dateEmpty')}<input type="date" value={draft.date ?? ''} min="1970-01-01" max="2200-12-31" onChange={event => setDraft({ ...draft, date: event.target.value || null })} /></label>
    <label>{t('game.hours')}<input inputMode="decimal" value={hours} onChange={event => { setHours(event.target.value); setError('') }} /></label>
    {draft.outcome === 'completed' && <label className="bk-check"><input type="checkbox" checked={draft.full} onChange={event => setDraft({ ...draft, full: event.target.checked })} /> {t('game.fullComplete')}</label>}
    <label>{t('game.note')}<textarea value={draft.note} rows={2} maxLength={MAX_COMPLETION_NOTE} onChange={event => setDraft({ ...draft, note: event.target.value })} /></label>
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="yn-form-actions"><button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button><button className="primary-button" disabled={busy}>{t('common.save')}</button></div>
  </form>
}

const entryDate = (entry: Pick<Completion, 'date'>) => entry.date ? formatDay(entry.date) : t('game.unknownDate')

export function CompletionHistory({ gameId, backlog }: { gameId: string; backlog: ReturnType<typeof useGameBacklog> }) {
  const { data, setData } = backlog
  const [editing, setEditing] = useState<number | null>(null)
  const [error, setError] = useState('')
  useEffect(() => { setEditing(null); setError('') }, [gameId])
  const list = data?.completions ?? []
  if (list.length === 0) return null
  const remove = (entry: Completion) => {
    if (!window.confirm(t('game.deleteEntryConfirm'))) return
    setError('')
    window.lobby.backlog.deleteCompletion(gameId, entry.id).then(setData).catch(caught => setError(errorText(caught)))
  }
  return <Fold side name="completions" title={t('game.finishHistory')} summary={list.length > 1 ? list.length + ' · ' + entryDate(list[0]) : entryDate(list[0])} after={error && <div className="form-error" role="alert">{error}</div>}>
    <ul className="bk-history">{list.map(entry => <li key={entry.id}>
      {editing === entry.id
        ? <EntryForm gameId={gameId} entry={entry} onClose={() => setEditing(null)} onSaved={next => { setData(next); setEditing(null) }} />
        : <>
          <div className="bk-entry"><b>{STATUS_NAMES[entry.outcome]}{entry.full ? ' · 100%' : ''}</b><small>{entryDate(entry)}{entry.finishSeconds !== null ? ' · ' + formatTotal(entry.finishSeconds) : ''}</small>{entry.note && <p>{entry.note}</p>}</div>
          <button type="button" className="gp-icon" title={t('game.editEntry')} aria-label={t('game.editEntryOf', { date: entryDate(entry) })} onClick={() => setEditing(entry.id)}><Pencil size={16} /></button>
          <button type="button" className="gp-icon" title={t('game.deleteEntry')} aria-label={t('game.deleteEntryOf', { date: entryDate(entry) })} onClick={() => remove(entry)}><Trash2 size={16} /></button>
        </>}
    </li>)}</ul>
  </Fold>
}
