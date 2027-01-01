// Settings card that looks for saves of every game in the library and backs up the ones the user leaves ticked.
// It searches when the page opens. A folder is only used after the user presses the button, and a game with
// several possible folders, a very large one or an emulated one starts unticked. Games are done one after another.

import { useCallback, useEffect, useRef, useState } from 'react'
import { LoaderCircle, Search } from 'lucide-react'
import type { SaveSearch } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { t } from '../shared/i18n'
import { firstPicks, isLargeFolder, pickKey, pickedGames, searchDoneText, searchIntro } from '../shared/save-backups'
import { PathList } from './save-backups'

const errorText = (error: unknown) => error instanceof Error && error.message ? error.message : t('saves.wentWrong')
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
        if (outcome.warning) problems.push(t('saves.gameProblem', { title: item.title, problem: outcome.warning }))
        else if (outcome.created === 0) problems.push(t('saves.folderNoFiles', { title: item.title }))
        if (outcome.created > 0) finished++
      } catch (caught) { problems.push(t('saves.gameProblem', { title: item.title, problem: errorText(caught) })) }
    }
    lock.current = false
    setStep(null); setStopping(false); setFailed(problems); setDone(searchDoneText(finished, automatic))
    await search()
  }

  return <div className="settings-card sb-settings">
    <h3>{t('saves.findTitle')}</h3>
    {!found && !error && <p className="muted-text" role="status">{t('saves.findLooking')}</p>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {done && <p role="status"><b>{done}</b></p>}
    {failed.length > 0 && <ul className="sb-problems" aria-label={t('saves.needLook')}>{failed.map(text => <li key={text}>{text}</li>)}</ul>}
    {found && <p>{searchIntro(found)}</p>}
    {games.length > 0 && <>
      <div className="sb-selectbar">
        <span className="muted-text" role="status">{t('saves.gamesSelected', { count: String(chosen.length) })}</span>
        <div className="sb-actions">
          <button type="button" className="secondary-button sb-small" disabled={busy} onClick={() => setPicks(firstPicks(games))}>{t('saves.selectSuggested')}</button>
          <button type="button" className="secondary-button sb-small" disabled={busy || picks.size === 0} onClick={() => setPicks(new Set())}>{t('saves.clearSelection')}</button>
        </div>
      </div>
      <ul className="sb-found" tabIndex={0} aria-label={t('saves.gamesOnPc')}>
        {games.map(game => <li key={game.gameId}>
          <b>{game.title}</b>
          {game.emulated && <small className="muted-text">{t('saves.emulatorCheck')}</small>}
          {game.candidates.length > 1 && <small className="muted-text">{t('saves.moreThanOne')}</small>}
          {game.candidates.map(item => {
            const key = pickKey(game.gameId, item.id)
            return <label key={key} className="sb-found-pick" title={item.note}>
              <input type="checkbox" checked={picks.has(key)} disabled={busy || item.tooLarge} onChange={() => toggle(key)} aria-label={t('saves.backUpGamePaths', { title: game.title, paths: item.roots.map(root => root.path).join(', ') })} />
              <span><PathList roots={item.roots} />
                <small className="muted-text">{item.tooLarge ? t('saves.tooLargeGame') : t('saves.files', { count: String(item.files) }) + ' · ' + formatBytes(item.bytes) + (isLargeFolder(item) ? ' · ' + t('saves.largeNotTicked') : '')}</small></span>
            </label>
          })}
        </li>)}
      </ul>
    </>}
    {step && <p className="muted-text" role="status"><LoaderCircle size={16} className="spin" /> {t('saves.backingUpStep', { at: String(step.at), of: String(step.of), title: step.title })}</p>}
    {blocked && games.length > 0 && !busy && <p className="muted-text">{blocked}</p>}
    <div className="settings-actions">
      {games.length > 0 && <button type="button" className="primary-button" disabled={busy || searching || !!blocked || chosen.length === 0} onClick={() => void backUp()}>{busy ? t('saves.backingUp') : t('saves.backUpGames', { count: String(chosen.length) })}</button>}
      {busy && <button type="button" className="secondary-button" disabled={stopping} onClick={() => { stop.current = true; setStopping(true) }}>{stopping ? t('saves.stopping') : t('saves.stop')}</button>}
      <button type="button" className="secondary-button" disabled={busy || searching} onClick={() => { setDone(''); setFailed([]); void search() }}><Search size={16} /> {searching ? t('saves.searching') : t('saves.searchAgain')}</button>
    </div>
  </div>
}
