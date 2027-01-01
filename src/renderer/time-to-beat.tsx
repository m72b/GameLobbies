// Time to beat on the game page: the HowLongToBeat times the user typed in, or else IGDB's. GameLobbies
// never contacts HowLongToBeat; the search link only opens the site in the browser.
import { useEffect, useId, useRef, useState } from 'react'
import { BEAT_FIELDS, beatTimeInput, parseBeatTime, shownTimes, type BeatField, type BeatTimes } from '../shared/beat-times'
import type { IgdbTimeToBeat } from '../shared/types'
import { t, type TextKey } from '../shared/i18n'
import './game-notes.css'

const hltbSearch = (title: string) => 'https://howlongtobeat.com/?q=' + encodeURIComponent(title.slice(0, 200))
const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback
const LABELS: Record<BeatField, TextKey> = { mainSeconds: 'game.mainStory', extrasSeconds: 'game.mainExtras', completeSeconds: 'game.completionist' }
const EMPTY: BeatTimes = { mainSeconds: null, extrasSeconds: null, completeSeconds: null }

type Texts = Record<BeatField, string>
const textsOf = (times: BeatTimes | null): Texts => ({ mainSeconds: beatTimeInput(times?.mainSeconds ?? null), extrasSeconds: beatTimeInput(times?.extrasSeconds ?? null), completeSeconds: beatTimeInput(times?.completeSeconds ?? null) })

export function TimeToBeat({ gameId, title, igdb }: { gameId: string; title: string; igdb?: IgdbTimeToBeat }) {
  const [own, setOwn] = useState<{ gameId: string; times: BeatTimes | null } | null>(null)
  const [loadFailed, setLoadFailed] = useState(false)
  const [texts, setTexts] = useState<Texts | null>(null)
  const [start, setStart] = useState<Texts | null>(null)
  const [problems, setProblems] = useState<Partial<Record<BeatField, string>>>({})
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const current = useRef(gameId)
  const firstField = useRef<HTMLInputElement>(null)
  const actionButton = useRef<HTMLButtonElement>(null)
  const returnFocus = useRef(false)
  const id = useId()
  current.current = gameId

  useEffect(() => {
    let live = true
    setOwn(null); setLoadFailed(false); setTexts(null); setError(''); setProblems({})
    window.lobby.beatTimes.get(gameId)
      .then(times => { if (live) setOwn({ gameId, times }) })
      .catch(caught => { if (live) { setLoadFailed(true); setError(errorText(caught, t('game.beatTimesLoadFailed'))) } })
    return () => { live = false }
  }, [gameId])

  const editing = texts !== null
  useEffect(() => {
    if (editing) firstField.current?.focus()
    else if (returnFocus.current) { returnFocus.current = false; actionButton.current?.focus() }
  }, [editing, own])

  const ownTimes = own?.gameId === gameId ? own.times : null
  const loaded = own?.gameId === gameId || loadFailed
  if (!loaded) return null
  const shown = shownTimes(ownTimes, igdb)

  const write = async (times: BeatTimes) => {
    const forGame = gameId
    setBusy(true); setError('')
    try {
      const saved = await window.lobby.beatTimes.save(forGame, times)
      if (current.current !== forGame) return
      returnFocus.current = true
      setOwn({ gameId: forGame, times: saved }); setTexts(null); setStart(null); setProblems({})
    } catch (caught) {
      if (current.current === forGame) setError(errorText(caught, t('game.beatTimesSaveFailed')))
    } finally {
      if (current.current === forGame) setBusy(false)
    }
  }
  const open = () => { const first = textsOf(ownTimes); setTexts(first); setStart(first); setProblems({}); setError('') }
  const cancel = () => { returnFocus.current = true; setTexts(null); setStart(null); setProblems({}); setError('') }
  const submit = () => {
    if (!texts || busy) return
    const next: BeatTimes = { ...EMPTY }
    const found: Partial<Record<BeatField, string>> = {}
    for (const field of BEAT_FIELDS) {
      if (start && texts[field] === start[field]) { next[field] = ownTimes?.[field] ?? null; continue }
      const result = parseBeatTime(texts[field])
      if (result.ok) next[field] = result.seconds
      else found[field] = t(result.reason === 'range' ? 'game.beatTimeRange' : 'game.beatTimeBad')
    }
    setProblems(found)
    const firstBad = BEAT_FIELDS.find(field => found[field])
    if (firstBad) { document.getElementById(id + firstBad)?.focus(); return }
    void write(next)
  }

  const headId = id + 'head'
  return <section className="gp-ttb" aria-labelledby={headId}>
    <div className="gp-ttb-head"><h3 id={headId}>{t('game.timeToBeat')}</h3>
      {shown.source === 'own' ? <small>{t('game.beatTimesYours')}</small> : shown.source === 'igdb' && shown.count ? <small>{t('game.submissions', { count: shown.count })}</small> : null}
    </div>
    {texts
      ? <form className="yn-form gp-ttb-form" aria-labelledby={headId} onSubmit={event => { event.preventDefault(); submit() }} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); cancel() } }}>
        <div className="gp-ttb-tiles">
          {BEAT_FIELDS.map((field, index) => <label key={field}>{t(LABELS[field])}
            <input id={id + field} ref={index === 0 ? firstField : undefined} value={texts[field]} inputMode="decimal" dir="ltr" autoComplete="off" maxLength={40} disabled={busy}
              aria-invalid={problems[field] ? true : undefined} aria-describedby={problems[field] ? id + field + 'problem' : id + 'hint'}
              onChange={event => { const value = event.target.value; setTexts(before => before && { ...before, [field]: value }); setProblems(before => ({ ...before, [field]: undefined })) }} />
            {problems[field] && <span className="form-error" id={id + field + 'problem'}>{problems[field]}</span>}
          </label>)}
        </div>
        <div className="muted-text gp-ttb-note" id={id + 'hint'}>{t('game.beatTimesHint')}</div>
        {error && <div className="form-error" role="alert">{error}</div>}
        <div className="yn-form-actions">
          <button type="button" className="secondary-button" onClick={cancel}>{t('common.cancel')}</button>
          <button type="submit" className="primary-button" disabled={busy}>{t('common.save')}</button>
        </div>
      </form>
      : <>
        {shown.source === 'none'
          ? <div className="muted-text gp-ttb-note">{t('game.noBeatTimes')}</div>
          : <div className="gp-ttb-tiles">
            {shown.values.map((value, index) => { const label = t(LABELS[BEAT_FIELDS[index]]); return <div key={label} className={'gp-ttb-tile' + (value ? '' : ' is-missing')}><span>{label}</span><b><bdi dir="ltr">{value ?? '–'}</bdi></b></div> })}
          </div>}
        {error && <div className="form-error" role="alert">{error}</div>}
        <div className="account-actions gp-ttb-actions">
          {shown.source === 'own'
            ? <>
              <button ref={actionButton} type="button" className="secondary-button" disabled={busy} onClick={open}>{t('common.edit')}</button>
              <button type="button" className="secondary-button" disabled={busy} onClick={() => void write(EMPTY)}>{t('common.remove')}</button>
            </>
            : !loadFailed && <button ref={actionButton} type="button" className="secondary-button" onClick={open}>{t('game.enterBeatTimes')}</button>}
          <a className="external-link gp-ttb-link" href={hltbSearch(title)}>{t('game.searchHltb')}</a>
        </div>
      </>}
  </section>
}
