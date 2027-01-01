// Score, notes, memories and controller details on the game page.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Flag, Pencil, Star, Trash2 } from 'lucide-react'
import { coverUrl } from './lobby-api'
import { dateLocale, t } from '../shared/i18n'
import { T } from './language'
import { MAX_MEMORY_CHARS, MAX_NOTES_CHARS } from '../shared/notes-types'
import type { GameMemory, GameNotes } from '../shared/notes-types'
import type { Screenshot } from '../shared/types'
import { ACHIEVEMENT_LIMIT, SHOT_LIMIT, buildTimeline, filterTimeline, kindsPresent, limitDays, limitItems, mergeAchievementSets, shotCaption, shotMoment, takenDay, timelineCounts, timelinePictures, unlockDetail, unlockLine, type AchievementSet, type TimelineFilter } from '../shared/memories'
import { Icon as AchievementIcon } from './achievements'
import { Lightbox, type LightboxImage } from './igdb-details'
import { formatTime } from './format'
import { STATUS_NAMES, type Completion } from '../shared/backlog'
import { Fold } from './fold'
import { firstLine } from '../shared/folds'
import './game-notes.css'

const empty: GameNotes = { rating: null, notes: '', updatedAt: 0, memories: [] }
const errorText = (error: unknown) => error instanceof Error ? error.message : t('game.couldNotSave')

export function todayIso() {
  const d = new Date()
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

export function formatDay(iso: string) {
  const [y, m, d] = iso.split('-').map(Number)
  return new Date(y, m - 1, d).toLocaleDateString(dateLocale(), { year: 'numeric', month: 'short', day: 'numeric' })
}

// Linking and unlinking move these between games, so they are read again when the library changes.
// `load` goes up with each read; 0 means not loaded.
export function useGameNotes(gameId: string, libraryVersion: number) {
  const [data, setData] = useState<GameNotes>(empty)
  const [load, setLoad] = useState(0)
  useEffect(() => { setData(empty); setLoad(0) }, [gameId])
  useEffect(() => {
    let live = true
    inOrder(() => window.lobby.notes.get(gameId)).then(next => { if (live) { setData(next); setLoad(count => count + 1) } }).catch(() => { if (live) setLoad(0) })
    return () => { live = false }
  }, [gameId, libraryVersion])
  return { data, setData, load }
}

function StarPicker({ value, onChange, disabled }: { value: number | null; onChange(next: number | null): void; disabled?: boolean }) {
  const [hover, setHover] = useState<number | null>(null)
  const shown = hover ?? value ?? 0
  return <div className="yn-stars" role="group" aria-label={t('game.yourScore')} onMouseLeave={() => setHover(null)}>
    {[1, 2, 3, 4, 5].map(star => {
      const fill = Math.max(0, Math.min(1, shown - (star - 1)))
      return <span className="yn-star" key={star}>
        <Star size={22} className="yn-star-bg" />
        <span className="yn-star-fill" style={{ width: fill * 100 + '%' }}><Star size={22} fill="currentColor" /></span>
        {[star - 0.5, star].map((half, i) => <button key={half} type="button" disabled={disabled}
          className={'yn-star-hit ' + (i === 0 ? 'left' : 'right')}
          aria-label={t('game.stars', { value: String(half) })} aria-pressed={value === half}
          onMouseEnter={() => setHover(half)} onFocus={() => setHover(half)} onBlur={() => setHover(null)}
          onClick={() => onChange(value === half ? null : half)} />)}
      </span>
    })}
  </div>
}

export function YourScore({ gameId, libraryVersion }: { gameId: string; libraryVersion: number }) {
  const { data, setData, load } = useGameNotes(gameId, libraryVersion)
  const [error, setError] = useState('')
  useEffect(() => setError(''), [gameId])
  const change = (rating: number | null) => {
    setError('')
    inOrder(() => window.lobby.notes.setRating(gameId, rating)).then(next => setData(prev => ({ ...prev, rating: next.rating }))).catch(e => setError(errorText(e)))
  }
  return <div className="gp-side-block"><div className="detail-label">{t('game.yourScore')}</div>
    <StarPicker value={data.rating} onChange={change} disabled={!load} />
    <div className="yn-score-line">
      <span className="muted-text">{data.rating === null ? t('game.notRated') : <T id="game.scoreOutOf" values={{ rating: String(data.rating) }} tags={{ b: text => <b className="yn-score">{text}</b> }} />}</span>
      {data.rating !== null && <button className="yn-link" onClick={() => change(null)}>{t('game.clear')}</button>}
    </div>
    {error && <div className="form-error" role="alert">{error}</div>}
  </div>
}

type SaveState = 'idle' | 'saving' | 'saved' | 'error'

// One read or save at a time, so an older text can never overwrite a newer one.
let saving: Promise<unknown> = Promise.resolve()
export function inOrder<T>(work: () => Promise<T>): Promise<T> {
  const next = saving.then(work, work)
  saving = next.catch(() => {})
  return next
}

/** Text that saves itself: shortly after typing, when the field is left, and when the page closes. */
export function useAutoText(gameId: string, load: number, initial: string, send: (gameId: string, text: string) => Promise<unknown>) {
  const [text, setText] = useState('')
  const [state, setState] = useState<SaveState>('idle')
  const [error, setError] = useState('')
  // What was typed but not saved yet, with the game it belongs to: the page can already show another one.
  const unsaved = useRef<{ gameId: string; text: string } | null>(null)
  const sending = useRef(0)
  const timer = useRef<number | undefined>(undefined)
  const shown = useRef(gameId)
  shown.current = gameId
  const current = useRef(text)
  current.current = text

  const save = useCallback((id: string, value: string) => {
    window.clearTimeout(timer.current)
    unsaved.current = null
    setState('saving')
    sending.current++
    inOrder(() => send(id, value))
      .finally(() => { sending.current-- })
      .then(() => { if (shown.current === id && !unsaved.current) { setState('saved'); setError('') } })
      .catch(e => { if (shown.current === id) { unsaved.current ??= { gameId: id, text: value }; setState('error'); setError(errorText(e)) } })
  }, [send])

  // A new read never replaces text that is still being typed or saved.
  useEffect(() => { if (load && !unsaved.current && !sending.current) { setText(initial); setState('idle'); setError('') } }, [gameId, load]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => {
    window.clearTimeout(timer.current)
    const last = unsaved.current
    if (last) void inOrder(() => send(last.gameId, last.text)).catch(() => {})
    unsaved.current = null
  }, [gameId])

  const edit = (value: string) => {
    setText(value)
    current.current = value
    unsaved.current = { gameId, text: value }
    setState('idle')
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => save(gameId, value), 800)
  }
  const blur = () => { if (unsaved.current) save(unsaved.current.gameId, unsaved.current.text) }
  /** Changes the text after something that took time, unless another game is shown by then. */
  const change = (next: (text: string) => string | null) => {
    const value = shown.current === gameId ? next(current.current) : null
    if (value !== null) edit(value)
  }
  return { text, edit, change, blur, state, error }
}

const saveNotes = (gameId: string, text: string) => window.lobby.notes.setText(gameId, text)

export function GameNotesSection({ gameId, libraryVersion, shots, sets, completions }: { gameId: string; libraryVersion: number; shots: Screenshot[]; sets: AchievementSet[]; completions: Completion[] }) {
  const { data, setData, load } = useGameNotes(gameId, libraryVersion)
  const { text, edit, blur, state, error } = useAutoText(gameId, load, data.notes, saveNotes)

  return <><Fold name="notes" title={t('game.notes')} summary={firstLine(text) || (load ? t('common.none') : '')} after={error && <div className="form-error" role="alert">{error}</div>}>
    <textarea className="yn-notes" value={text} maxLength={MAX_NOTES_CHARS} rows={5} disabled={!load}
      placeholder={t('game.notesPlaceholder')} aria-label={t('game.notes')}
      onChange={event => edit(event.target.value)} onBlur={blur} />
    <div className="yn-hint">
      <span role="status">{state === 'saving' ? t('common.saving') : state === 'saved' ? t('common.saved') : ''}</span>
      <span>{text.length} / {MAX_NOTES_CHARS}</span>
    </div>
    </Fold>
    <Memories gameId={gameId} memories={data.memories} shots={shots} sets={sets} completions={completions} onData={setData} />
  </>
}

const FILTERS: TimelineFilter[] = ['all', 'written', 'finished', 'achievements', 'screenshots']
const FILTER_NAMES: Record<TimelineFilter, string> = {
  get all() { return t('game.filterAll') },
  get written() { return t('game.filterWritten') },
  get finished() { return t('game.filterFinished') },
  get achievements() { return t('game.filterAchievements') },
  get screenshots() { return t('game.filterScreenshots') }
}

function Memories({ gameId, memories, shots, sets, completions, onData }: { gameId: string; memories: GameMemory[]; shots: Screenshot[]; sets: AchievementSet[]; completions: Completion[]; onData(next: GameNotes): void }) {
  const [editing, setEditing] = useState<number | 'new' | null>(null)
  const [date, setDate] = useState(todayIso())
  const [dateTouched, setDateTouched] = useState(false)
  const [text, setText] = useState('')
  const [shotId, setShotId] = useState('')
  const [error, setError] = useState('')
  const [filter, setFilter] = useState<TimelineFilter>('all')
  const [allDays, setAllDays] = useState(false)
  const [openParts, setOpenParts] = useState<ReadonlySet<string>>(() => new Set())
  const [viewer, setViewer] = useState<string | null>(null)
  useEffect(() => { setEditing(null); setError(''); setFilter('all'); setAllDays(false); setOpenParts(new Set()); setViewer(null) }, [gameId])

  const merged = useMemo(() => mergeAchievementSets(sets), [sets])
  const named = useMemo(() => sets.some(set => set.provider !== 'steam' && set.achievements.some(item => item.unlocked)) || sets.filter(set => set.achievements.some(item => item.unlocked)).length > 1, [sets])
  const timeline = useMemo(() => buildTimeline(memories, shots, merged, completions), [memories, shots, merged, completions])
  const counts = useMemo(() => timelineCounts(timeline), [timeline])
  const total = counts.written + counts.finished + counts.achievements + counts.screenshots
  const showFilter = kindsPresent(counts) > 1
  const active: TimelineFilter = showFilter ? filter : 'all'
  const filtered = useMemo(() => filterTimeline(timeline, active), [timeline, active])
  const days = limitDays(filtered, allDays)
  const pictures = useMemo(() => timelinePictures(filtered), [filtered])
  const lightboxImages: LightboxImage[] = useMemo(() => pictures.map(shot => ({ full: shot.src, alt: t('game.screenshot'), igdb: false, caption: shotCaption(shot) })), [pictures])
  const viewerIndex = viewer ? pictures.findIndex(shot => shot.id === viewer) : -1
  const closeViewer = useCallback(() => setViewer(null), [])
  const togglePart = (key: string) => setOpenParts(current => { const next = new Set(current); if (next.has(key)) next.delete(key); else next.add(key); return next })

  const open = (memory?: GameMemory) => {
    setEditing(memory ? memory.id : 'new')
    setDate(memory?.date ?? todayIso()); setDateTouched(false); setText(memory?.text ?? ''); setShotId(memory?.screenshotId ?? ''); setError('')
  }
  const pickShot = (id: string) => {
    setShotId(id)
    const shot = shots.find(item => item.id === id)
    const day = shot ? takenDay(shot) : null
    if (editing === 'new' && !dateTouched && day) setDate(day)
  }
  const submit = () => {
    if (!text.trim()) { setError(t('game.writeFirst')); return }
    window.lobby.notes.saveMemory(gameId, { id: editing === 'new' || editing === null ? undefined : editing, date, text, screenshotId: shotId || null })
      .then(next => { onData(next); setEditing(null); setError('') })
      .catch(e => setError(errorText(e)))
  }
  const remove = (memory: GameMemory) => {
    window.lobby.notes.deleteMemory(gameId, memory.id).then(onData).catch(e => setError(errorText(e)))
  }
  const shotLabel = (shot: Screenshot, index: number) => t(shotMoment(shot).taken ? 'game.screenshotTaken' : 'game.screenshotAdded', { n: String(index + 1), date: new Date(shotMoment(shot).at).toLocaleDateString(dateLocale()) })

  return <Fold name="memories" title={t('game.memories')} summary={total > 0 ? String(total) : t('common.none')}
    action={editing === null && <button type="button" className="secondary-button" onClick={() => open()}>{t('game.addMemory')}</button>}
    after={viewerIndex >= 0 && <Lightbox images={lightboxImages} index={viewerIndex} onIndex={index => setViewer(pictures[index]?.id ?? null)} onClose={closeViewer} />}>
    {editing !== null && <form className="yn-form" onSubmit={event => { event.preventDefault(); submit() }}>
      <label>{t('game.date')}<input type="date" value={date} min="1970-01-01" max="2200-12-31" required onChange={event => { setDate(event.target.value); setDateTouched(true) }} /></label>
      <label>{t('game.whatHappened')}<textarea value={text} maxLength={MAX_MEMORY_CHARS} rows={3} autoFocus onChange={event => setText(event.target.value)} /></label>
      {shots.length > 0 && <label>{t('game.screenshot')}
        <select value={shotId} onChange={event => pickShot(event.target.value)}>
          <option value="">{t('common.none')}</option>
          {shots.map((shot, i) => <option key={shot.id} value={shot.id}>{shotLabel(shot, i)}</option>)}
        </select>
      </label>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="yn-form-actions">
        <button type="button" className="secondary-button" onClick={() => setEditing(null)}>{t('common.cancel')}</button>
        <button type="submit" className="primary-button">{editing === 'new' ? t('common.add') : t('common.save')}</button>
      </div>
    </form>}
    {editing === null && error && <div className="form-error" role="alert">{error}</div>}
    {timeline.length === 0 && editing === null && <div className="gp-empty">{t('game.memoriesEmpty')}</div>}
    {showFilter && <div className="segmented yn-filter" role="group" aria-label={t('game.showInMemories')}>
      {FILTERS.filter(id => id === 'all' || counts[id] > 0).map(id =>
        <button key={id} type="button" className={active === id ? 'active' : ''} aria-pressed={active === id} onClick={() => { setFilter(id); setAllDays(false) }}>{FILTER_NAMES[id]}</button>)}
    </div>}
    {days.length > 0 && <ol className="yn-days">
      {days.map(entry => {
        const ach = limitItems(entry.achievements, openParts.has(entry.day + ':a'), ACHIEVEMENT_LIMIT)
        const shotsShown = limitItems(entry.screenshots, openParts.has(entry.day + ':s'), SHOT_LIMIT)
        return <li key={entry.day} className="yn-day">
          <h4 className="yn-day-head">{formatDay(entry.day)}</h4>
          <ul className="yn-list">
            {entry.finished.map(item => <li key={'f' + item.id}><Flag size={16} className="bk-flag" aria-hidden="true" /><div className="yn-body"><b>{STATUS_NAMES[item.outcome]}{item.full ? ' · 100%' : ''}</b>{item.note && <p>{item.note}</p>}</div></li>)}
            {entry.written.map(({ memory, shot }) => <li key={'w' + memory.id}>
              {shot && <button type="button" className="yn-thumb-open" aria-label={t('game.openLinkedShot', { caption: shotCaption(shot) })} onClick={() => setViewer(shot.id)}><img className="yn-thumb" src={coverUrl(shot.src)} alt="" loading="lazy" decoding="async" /></button>}
              <div className="yn-body"><p>{memory.text}</p>{shot && <small className="yn-caption">{shotCaption(shot)}</small>}</div>
              <div className="yn-row-actions">
                <button className="gp-icon" title={t('game.editMemory')} aria-label={t('game.editMemory')} onClick={() => open(memory)}><Pencil size={16} /></button>
                <button className="gp-icon" title={t('game.deleteMemory')} aria-label={t('game.deleteMemory')} onClick={() => remove(memory)}><Trash2 size={16} /></button>
              </div>
            </li>)}
            {ach.shown.map(({ achievement, at }) => <li key={'a' + (achievement.provider ?? '') + '|' + achievement.id} className="yn-ach">
              <AchievementIcon key={achievement.icon ?? ''} src={achievement.icon} locked={false} masked={false} />
              <div className="yn-body">
                <b>{unlockLine(achievement, formatTime(at), named)}</b>
                <p className="yn-ach-name">{achievement.name}</p>
                {achievement.description && <small className="yn-caption">{achievement.description}</small>}
                {unlockDetail(achievement) && <small className="yn-caption">{unlockDetail(achievement)}</small>}
              </div>
            </li>)}
            {ach.more > 0 && <li className="yn-more"><button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':a')}>{t('game.showMoreAchievements', { count: ach.more })}</button></li>}
            {openParts.has(entry.day + ':a') && entry.achievements.length > ACHIEVEMENT_LIMIT && <li className="yn-more"><button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':a')}>{t('game.showFewerAchievements')}</button></li>}
            {shotsShown.shown.length > 0 && <li className="yn-shots">
              <ul className="yn-thumbs">
                {shotsShown.shown.map(({ shot, at, taken }) => <li key={shot.id}>
                  <button type="button" className="yn-thumb-open" aria-label={t('game.openShot', { caption: shotCaption(shot) })} onClick={() => setViewer(shot.id)}>
                    <img className="yn-shot" src={coverUrl(shot.src)} alt="" loading="lazy" decoding="async" onError={event => event.currentTarget.closest('li')?.setAttribute('hidden', '')} />
                  </button>
                  <small>{t(taken ? 'game.takenAt' : 'game.addedAt', { time: formatTime(at) })}</small>
                </li>)}
              </ul>
              {shotsShown.more > 0 && <button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':s')}>{t('game.showMoreScreenshots', { count: shotsShown.more })}</button>}
              {openParts.has(entry.day + ':s') && entry.screenshots.length > SHOT_LIMIT && <button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':s')}>{t('game.showFewerScreenshots')}</button>}
            </li>}
          </ul>
        </li>
      })}
    </ol>}
    {filtered.length > days.length || (allDays && filtered.length > 5) ? <button type="button" className="secondary-button yn-more-days" aria-expanded={allDays} onClick={() => setAllDays(value => !value)}>{allDays ? t('game.showFewerDays') : t('game.showAllDays', { days: String(filtered.length) })}</button> : null}
  </Fold>
}
