// Settings card that looks for saves of every game in the library and backs up the ones the user leaves ticked.
// It searches when the page opens. A folder is only used after the user presses the button, and a game with
// several possible folders, a very large one or an emulated one starts unticked. Games are done one after another.

import { useCallback, useEffect, useRef, useState } from 'react'
import { LoaderCircle, Search } from 'lucide-react'
import type { SaveSearch } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { countText, firstPicks, isLargeFolder, pickKey, pickedGames, searchDoneText, searchIntro } from '../shared/save-backups'
import { PathList } from './save-backups'

const errorText = (error: unknown) => error instanceof Error && error.message ? error.message : 'Something went wrong'
const api = () => window.lobby.saveBackups

export function SaveSearchCard({ blocked, automatic }: { blocked: string; automatic: boolean }) {
  const [found, setFound] = useState<SaveSearch | null>(null)
  const [picks, setPicks] = useState<ReadonlySet<string>>(() => new Set())
  const [error, setError] = useState('')
  const [searching, setSearching] = useState(false)
  const [step, setStep] = useState<{ at: number; of: number; title: string } | null>(null)
  const [stopping, setStopping] = useState(false)
  const [done, setDone] = useState('')
  const [failed, setFailed] = useState<string[]>([])
  const ticket = useRef(0)
  const stop = useRef(false)
  const lock = useRef(false)

  const search = useCallback(async () => {
    const mine = ++ticket.current
    setSearching(true); setError('')
    try {
      const next = await api().search()
      if (ticket.current !== mine) return
      setFound(next); setPicks(firstPicks(next.games))
    } catch (caught) { if (ticket.current === mine) setError(errorText(caught)) }
    finally { if (ticket.current === mine) setSearching(false) }
  }, [])
  useEffect(() => {
    void search()
    return () => { ticket.current++; stop.current = true }
  }, [search])

  const games = found?.games ?? []
  const chosen = pickedGames(games, picks)
  const busy = !!step
  const toggle = (key: string) => setPicks(current => { const next = new Set(current); if (next.has(key)) next.delete(key); else next.add(key); return next })
  const backUp = async () => {
    if (lock.current || !chosen.length) return
    lock.current = true; stop.current = false
    setStopping(false); setDone(''); setFailed([])
    const problems: string[] = []
    let finished = 0
    for (const [index, item] of chosen.entries()) {
      if (stop.current) break
      setStep({ at: index + 1, of: chosen.length, title: item.title })
      try {
        for (const id of item.candidateIds) await api().useCandidate(item.gameId, id)
        const outcome = await api().create(item.gameId)
        if (outcome.warning) problems.push(item.title + ': ' + outcome.warning)
        else if (outcome.created === 0) problems.push(item.title + ': the folder has no files to back up yet.')
        if (outcome.created > 0) finished++
      } catch (caught) { problems.push(item.title + ': ' + errorText(caught)) }
    }
    lock.current = false
    setStep(null); setStopping(false); setFailed(problems); setDone(searchDoneText(finished, automatic))
    await search()
  }

  return <div className="settings-card sb-settings">
    <h3>Find saves in your library</h3>
    {!found && !error && <p className="muted-text" role="status">Looking for saves of every game in your library…</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {done && <p role="status"><b>{done}</b></p>}
    {failed.length > 0 && <ul className="sb-problems" aria-label="Games that need a look">{failed.map(text => <li key={text}>{text}</li>)}</ul>}
    {found && <p>{searchIntro(found)}</p>}
    {games.length > 0 && <>
      <div className="sb-selectbar">
        <span className="muted-text" role="status">{countText(chosen.length, 'game')} selected</span>
        <div className="sb-actions">
          <button type="button" className="secondary-button sb-small" disabled={busy} onClick={() => setPicks(firstPicks(games))}>Select suggested</button>
          <button type="button" className="secondary-button sb-small" disabled={busy || picks.size === 0} onClick={() => setPicks(new Set())}>Clear selection</button>
        </div>
      </div>
      <ul className="sb-found" tabIndex={0} aria-label="Games with saves on this PC">
        {games.map(game => <li key={game.gameId}>
          <b>{game.title}</b>
          {game.emulated && <small className="muted-text">Runs in an emulator, so check that this is the right folder.</small>}
          {game.candidates.length > 1 && <small className="muted-text">More than one folder could be right. Tick the ones that are yours.</small>}
          {game.candidates.map(item => {
            const key = pickKey(game.gameId, item.id)
            return <label key={key} className="sb-found-pick" title={item.note}>
              <input type="checkbox" checked={picks.has(key)} disabled={busy || item.tooLarge} onChange={() => toggle(key)} aria-label={'Back up ' + game.title + ': ' + item.roots.map(root => root.path).join(', ')} />
              <span><PathList roots={item.roots} />
                <small className="muted-text">{item.tooLarge ? 'Too large to back up. Choose a smaller folder on the game\'s page.' : countText(item.files, 'file') + ' · ' + formatBytes(item.bytes) + (isLargeFolder(item) ? ' · Large, so it isn\'t ticked for you.' : '')}</small></span>
            </label>
          })}
        </li>)}
      </ul>
    </>}
    {step && <p className="muted-text" role="status"><LoaderCircle size={16} className="spin" /> Backing up {step.at} of {step.of}: {step.title}</p>}
    {blocked && games.length > 0 && !busy && <p className="muted-text">{blocked}</p>}
    <div className="settings-actions">
      {games.length > 0 && <button type="button" className="primary-button" disabled={busy || searching || !!blocked || chosen.length === 0} onClick={() => void backUp()}>{busy ? 'Backing up…' : 'Back up ' + countText(chosen.length, 'game')}</button>}
      {busy && <button type="button" className="secondary-button" disabled={stopping} onClick={() => { stop.current = true; setStopping(true) }}>{stopping ? 'Stopping after this game…' : 'Stop'}</button>}
      <button type="button" className="secondary-button" disabled={busy || searching} onClick={() => { setDone(''); setFailed([]); void search() }}><Search size={16} /> {searching ? 'Searching…' : 'Search again'}</button>
    </div>
  </div>
}
