import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Pencil, Star, Trash2 } from 'lucide-react'
import { coverUrl } from './lobby-api'
import { MAX_MEMORY_CHARS, MAX_NOTES_CHARS } from '../shared/notes-types'
import type { GameMemory, GameNotes } from '../shared/notes-types'
import type { Screenshot } from '../shared/types'
import { ACHIEVEMENT_LIMIT, SHOT_LIMIT, buildTimeline, filterTimeline, kindsPresent, limitDays, limitItems, mergeAchievementSets, shotCaption, shotMoment, takenDay, timelineCounts, timelinePictures, unlockDetail, unlockLine, type AchievementSet, type TimelineFilter } from '../shared/memories'
import { Icon as AchievementIcon } from './achievements'
import { Lightbox, type LightboxImage } from './igdb-details'
import { formatTime } from './format'
import './game-notes.css'

const empty: GameNotes = { rating: null, notes: '', updatedAt: 0, memories: [] }
const errorText = (error: unknown) => error instanceof Error ? error.message : 'Could not save'

export function todayIso() {
  const d = new Date()
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

function formatMemoryDate(iso: string) {
  const [y, m, d] = iso.split('-').map(Number)
  return new Date(y, m - 1, d).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
}

export function useGameNotes(gameId: string) {
  const [data, setData] = useState<GameNotes>(empty)
  const [loaded, setLoaded] = useState(false)
  useEffect(() => {
    let live = true
    setData(empty); setLoaded(false)
    window.lobby.notes.get(gameId).then(next => { if (live) { setData(next); setLoaded(true) } }).catch(() => {})
    return () => { live = false }
  }, [gameId])
  return { data, setData, loaded }
}

/** Five stars in half steps. Each half of a star is its own button; clicking the current value clears it. */
function StarPicker({ value, onChange, disabled }: { value: number | null; onChange(next: number | null): void; disabled?: boolean }) {
  const [hover, setHover] = useState<number | null>(null)
  const shown = hover ?? value ?? 0
  return <div className="yn-stars" role="group" aria-label="Your score" onMouseLeave={() => setHover(null)}>
    {[1, 2, 3, 4, 5].map(star => {
      const fill = Math.max(0, Math.min(1, shown - (star - 1)))
      return <span className="yn-star" key={star}>
        <Star size={22} className="yn-star-bg" />
        <span className="yn-star-fill" style={{ width: fill * 100 + '%' }}><Star size={22} fill="currentColor" /></span>
        {[star - 0.5, star].map((half, i) => <button key={half} type="button" disabled={disabled}
          className={'yn-star-hit ' + (i === 0 ? 'left' : 'right')}
          aria-label={half + ' stars'} aria-pressed={value === half}
          onMouseEnter={() => setHover(half)} onFocus={() => setHover(half)} onBlur={() => setHover(null)}
          onClick={() => onChange(value === half ? null : half)} />)}
      </span>
    })}
  </div>
}

/** Side column block: the user's own score, kept apart from the IGDB ratings. */
export function YourScore({ gameId }: { gameId: string }) {
  const { data, setData, loaded } = useGameNotes(gameId)
  const [error, setError] = useState('')
  useEffect(() => setError(''), [gameId])
  const change = (rating: number | null) => {
    setError('')
    window.lobby.notes.setRating(gameId, rating).then(next => setData(prev => ({ ...prev, rating: next.rating }))).catch(e => setError(errorText(e)))
  }
  return <div className="gp-side-block"><div className="detail-label">Your score</div>
    <StarPicker value={data.rating} onChange={change} disabled={!loaded} />
    <div className="yn-score-line">
      <span className="muted-text">{data.rating === null ? 'Not rated' : <b className="yn-score">{data.rating}</b>}{data.rating !== null && ' out of 5'}</span>
      {data.rating !== null && <button className="yn-link" onClick={() => change(null)}>Clear</button>}
    </div>
    {error && <div className="form-error" role="alert">{error}</div>}
  </div>
}

type SaveState = 'idle' | 'saving' | 'saved' | 'error'

/** `sets`: the achievements of each provider; one of another Steam account on this PC says so. */
export function GameNotesSection({ gameId, shots, sets }: { gameId: string; shots: Screenshot[]; sets: AchievementSet[] }) {
  const { data, setData, loaded } = useGameNotes(gameId)
  const [text, setText] = useState('')
  const [state, setState] = useState<SaveState>('idle')
  const [error, setError] = useState('')
  const dirty = useRef(false)
  const timer = useRef<number | undefined>(undefined)
  const latest = useRef({ gameId, text })
  latest.current = { gameId, text }

  const save = useCallback((id: string, value: string) => {
    window.clearTimeout(timer.current)
    dirty.current = false
    setState('saving')
    window.lobby.notes.setText(id, value)
      .then(() => { if (latest.current.gameId === id && !dirty.current) { setState('saved'); setError('') } })
      .catch(e => { if (latest.current.gameId === id) { setState('error'); setError(errorText(e)) } })
  }, [])

  useEffect(() => { if (loaded) { setText(data.notes); dirty.current = false; setState('idle'); setError('') } }, [gameId, loaded]) // eslint-disable-line react-hooks/exhaustive-deps
  // Leaving the game (or the page) saves what is pending.
  useEffect(() => () => {
    window.clearTimeout(timer.current)
    if (dirty.current) void window.lobby.notes.setText(latest.current.gameId, latest.current.text).catch(() => {})
  }, [gameId])

  const edit = (value: string) => {
    setText(value)
    dirty.current = true
    setState('idle')
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => save(gameId, value), 800)
  }

  return <section className="yn-section">
    <h2>Notes</h2>
    <textarea className="yn-notes" value={text} maxLength={MAX_NOTES_CHARS} rows={5} disabled={!loaded}
      placeholder="Quick notes about this game, only for you" aria-label="Notes"
      onChange={event => edit(event.target.value)} onBlur={() => { if (dirty.current) save(gameId, text) }} />
    <div className="yn-hint">
      <span role="status">{state === 'saving' ? 'Saving…' : state === 'saved' ? 'Saved' : ''}</span>
      <span>{text.length} / {MAX_NOTES_CHARS}</span>
    </div>
    {error && <div className="form-error" role="alert">{error}</div>}
    <Memories gameId={gameId} memories={data.memories} shots={shots} sets={sets} onData={setData} />
  </section>
}

const FILTERS: Array<[TimelineFilter, string]> = [['all', 'All'], ['written', 'Written'], ['achievements', 'Achievements'], ['screenshots', 'Screenshots']]

function Memories({ gameId, memories, shots, sets, onData }: { gameId: string; memories: GameMemory[]; shots: Screenshot[]; sets: AchievementSet[]; onData(next: GameNotes): void }) {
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

  // Written memories plus achievements and screenshots, worked out again whenever any of them changes.
  const merged = useMemo(() => mergeAchievementSets(sets), [sets])
  const named = useMemo(() => sets.some(set => set.provider !== 'steam' && set.achievements.some(item => item.unlocked)) || sets.filter(set => set.achievements.some(item => item.unlocked)).length > 1, [sets])
  const timeline = useMemo(() => buildTimeline(memories, shots, merged), [memories, shots, merged])
  const counts = useMemo(() => timelineCounts(timeline), [timeline])
  const showFilter = kindsPresent(counts) > 1
  const active: TimelineFilter = showFilter ? filter : 'all'
  const filtered = useMemo(() => filterTimeline(timeline, active), [timeline, active])
  const days = limitDays(filtered, allDays)
  const pictures = useMemo(() => timelinePictures(filtered), [filtered])
  const lightboxImages: LightboxImage[] = useMemo(() => pictures.map(shot => ({ full: shot.src, alt: 'Screenshot', igdb: false, caption: shotCaption(shot) })), [pictures])
  const viewerIndex = viewer ? pictures.findIndex(shot => shot.id === viewer) : -1
  const closeViewer = useCallback(() => setViewer(null), [])
  const togglePart = (key: string) => setOpenParts(current => { const next = new Set(current); if (next.has(key)) next.delete(key); else next.add(key); return next })

  const open = (memory?: GameMemory) => {
    setEditing(memory ? memory.id : 'new')
    setDate(memory?.date ?? todayIso()); setDateTouched(false); setText(memory?.text ?? ''); setShotId(memory?.screenshotId ?? ''); setError('')
  }
  // A screenshot picked for a new memory sets its date to the day the picture was taken, unless the date was already chosen.
  const pickShot = (id: string) => {
    setShotId(id)
    const shot = shots.find(item => item.id === id)
    const day = shot ? takenDay(shot) : null
    if (editing === 'new' && !dateTouched && day) setDate(day)
  }
  const submit = () => {
    if (!text.trim()) { setError('Write something first.'); return }
    window.lobby.notes.saveMemory(gameId, { id: editing === 'new' || editing === null ? undefined : editing, date, text, screenshotId: shotId || null })
      .then(next => { onData(next); setEditing(null); setError('') })
      .catch(e => setError(errorText(e)))
  }
  const remove = (memory: GameMemory) => {
    window.lobby.notes.deleteMemory(gameId, memory.id).then(onData).catch(e => setError(errorText(e)))
  }
  const shotLabel = (shot: Screenshot, index: number) => `Screenshot ${index + 1} · ${shotMoment(shot).taken ? 'taken' : 'added'} ${new Date(shotMoment(shot).at).toLocaleDateString()}`

  return <div className="yn-memories">
    <div className="yn-memories-head">
      <h3>Memories</h3>
      {editing === null && <button className="secondary-button yn-add" onClick={() => open()}>Add memory</button>}
    </div>
    {editing !== null && <form className="yn-form" onSubmit={event => { event.preventDefault(); submit() }}>
      <label>Date<input type="date" value={date} min="1970-01-01" max="2200-12-31" required onChange={event => { setDate(event.target.value); setDateTouched(true) }} /></label>
      <label>What happened<textarea value={text} maxLength={MAX_MEMORY_CHARS} rows={3} autoFocus onChange={event => setText(event.target.value)} /></label>
      {shots.length > 0 && <label>Screenshot
        <select value={shotId} onChange={event => pickShot(event.target.value)}>
          <option value="">None</option>
          {shots.map((shot, i) => <option key={shot.id} value={shot.id}>{shotLabel(shot, i)}</option>)}
        </select>
      </label>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="yn-form-actions">
        <button type="button" className="secondary-button" onClick={() => setEditing(null)}>Cancel</button>
        <button type="submit" className="primary-button">{editing === 'new' ? 'Add' : 'Save'}</button>
      </div>
    </form>}
    {editing === null && error && <div className="form-error" role="alert">{error}</div>}
    {timeline.length === 0 && editing === null && <div className="gp-empty">Nothing here yet. Write down a moment worth remembering. Achievements you unlock and screenshots you add show up here by the day.</div>}
    {showFilter && <div className="segmented yn-filter" role="group" aria-label="Show in memories">
      {FILTERS.filter(([id]) => id === 'all' || counts[id] > 0).map(([id, label]) =>
        <button key={id} type="button" className={active === id ? 'active' : ''} aria-pressed={active === id} onClick={() => { setFilter(id); setAllDays(false) }}>{label}</button>)}
    </div>}
    {days.length > 0 && <ol className="yn-days">
      {days.map(entry => {
        const ach = limitItems(entry.achievements, openParts.has(entry.day + ':a'), ACHIEVEMENT_LIMIT)
        const shotsShown = limitItems(entry.screenshots, openParts.has(entry.day + ':s'), SHOT_LIMIT)
        return <li key={entry.day} className="yn-day">
          <h4 className="yn-day-head">{formatMemoryDate(entry.day)}</h4>
          <ul className="yn-list">
            {entry.written.map(({ memory, shot }) => <li key={'w' + memory.id}>
              {shot && <button type="button" className="yn-thumb-open" aria-label={'Open linked screenshot. ' + shotCaption(shot)} onClick={() => setViewer(shot.id)}><img className="yn-thumb" src={coverUrl(shot.src)} alt="" loading="lazy" decoding="async" /></button>}
              <div className="yn-body"><p>{memory.text}</p>{shot && <small className="yn-caption">{shotCaption(shot)}</small>}</div>
              <div className="yn-row-actions">
                <button className="gp-icon" title="Edit memory" aria-label="Edit memory" onClick={() => open(memory)}><Pencil size={16} /></button>
                <button className="gp-icon" title="Delete memory" aria-label="Delete memory" onClick={() => remove(memory)}><Trash2 size={16} /></button>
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
            {ach.more > 0 && <li className="yn-more"><button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':a')}>Show {ach.more} more achievements</button></li>}
            {openParts.has(entry.day + ':a') && entry.achievements.length > ACHIEVEMENT_LIMIT && <li className="yn-more"><button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':a')}>Show fewer achievements</button></li>}
            {shotsShown.shown.length > 0 && <li className="yn-shots">
              <ul className="yn-thumbs">
                {shotsShown.shown.map(({ shot, at, taken }) => <li key={shot.id}>
                  <button type="button" className="yn-thumb-open" aria-label={'Open screenshot. ' + shotCaption(shot)} onClick={() => setViewer(shot.id)}>
                    <img className="yn-shot" src={coverUrl(shot.src)} alt="" loading="lazy" decoding="async" onError={event => event.currentTarget.closest('li')?.setAttribute('hidden', '')} />
                  </button>
                  <small>{taken ? 'Taken ' : 'Added '}{formatTime(at)}</small>
                </li>)}
              </ul>
              {shotsShown.more > 0 && <button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':s')}>Show {shotsShown.more} more screenshots</button>}
              {openParts.has(entry.day + ':s') && entry.screenshots.length > SHOT_LIMIT && <button type="button" className="yn-link" onClick={() => togglePart(entry.day + ':s')}>Show fewer screenshots</button>}
            </li>}
          </ul>
        </li>
      })}
    </ol>}
    {filtered.length > days.length || (allDays && filtered.length > 5) ? <button type="button" className="secondary-button yn-more-days" aria-expanded={allDays} onClick={() => setAllDays(value => !value)}>{allDays ? 'Show fewer days' : 'Show all ' + filtered.length + ' days'}</button> : null}
    {viewerIndex >= 0 && <Lightbox images={lightboxImages} index={viewerIndex} onIndex={index => setViewer(pictures[index]?.id ?? null)} onClose={closeViewer} />}
  </div>
}
