// Dialog for choosing the RetroAchievements game of a ROM.

import { useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'
import type { AchievementsView, RetroGame } from '../shared/types'
import { parseRetroGameId } from '../shared/achievements'
import { GameThumb, errorText } from './achievement-parts'
import { t } from '../shared/i18n'
import { T } from './language'

const SEARCH_DELAY = 350
const MIN_QUERY = 2

export function RetroMatchDialog({ gameId, title, view, onSaved, onClose }: { gameId: string; title: string; view: AchievementsView; onSaved(view: AchievementsView): void; onClose(): void }) {
  const [query, setQuery] = useState(title)
  const [results, setResults] = useState<RetroGame[] | null>(null)
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState('')
  const [idText, setIdText] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const run = useRef(0)
  const matched = view.match?.status === 'matched'

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.stopImmediatePropagation(); event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose])

  const search = (text: string) => {
    const mine = ++run.current
    if (text.trim().length < MIN_QUERY) { setResults(null); setSearching(false); setSearchError(''); return }
    setSearching(true); setSearchError('')
    window.lobby.retro.search(gameId, text.trim())
      .then(list => { if (mine === run.current) { setResults(list); setSearching(false) } })
      .catch(reason => { if (mine === run.current) { setResults(null); setSearching(false); setSearchError(errorText(reason, t('stats.retroSearchFailed'))) } })
  }

  useEffect(() => {
    const timer = window.setTimeout(() => search(query), query === title && results === null ? 0 : SEARCH_DELAY)
    return () => window.clearTimeout(timer)
  }, [query])
  useEffect(() => () => { run.current++ }, [])

  const apply = async (job: () => Promise<AchievementsView>, fallback: string) => {
    setBusy(true); setError('')
    try { onSaved(await job()) }
    catch (reason) { setError(errorText(reason, fallback)); setBusy(false) }
  }
  const choose = (id: string) => void apply(() => window.lobby.achievements.setSource(gameId, id, 'retroachievements'), t('stats.useGameFailed'))
  const useId = () => {
    const id = parseRetroGameId(idText)
    if (!id) { setError(t('stats.enterGameNumber')); return }
    choose(id)
  }

  return createPortal(<div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal link-modal ach-dialog retro-dialog" role="dialog" aria-modal="true" aria-labelledby="retro-dialog-title">
      <div className="modal-head"><h2 id="retro-dialog-title">{t('stats.chooseRetroGame')}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      <p><T id="stats.pickGame" values={{ title }} tags={{ b: text => <b>{text}</b> }} /></p>
      <form onSubmit={event => { event.preventDefault(); search(query) }} role="search">
        <label>{t('stats.searchByName')}
          <input type="search" value={query} onChange={event => setQuery(event.target.value)} maxLength={120} autoFocus spellCheck={false} autoComplete="off" />
        </label>
      </form>
      <div className="retro-results-wrap" aria-live="polite">
        {searching && <div className="ach-quiet" role="status">{t('stats.searching')}</div>}
        {searchError && <div className="form-error" role="alert">{searchError}</div>}
        {!searching && !searchError && results && results.length === 0 && <div className="ach-quiet">{t('stats.noGamesFound')}</div>}
        {results && results.length > 0 && <ul className="retro-results" aria-label={t('stats.searchResults')}>{results.map(game => <li key={game.id}>
          <button type="button" className="retro-result" disabled={busy} onClick={() => choose(String(game.id))}>
            <GameThumb src={game.icon} />
            <span className="retro-result-main"><b>{game.title}</b><small>{t('stats.candidateLine', { console: game.consoleName, achievements: String(game.achievements), points: String(game.points) })}</small></span>
          </button>
        </li>)}</ul>}
      </div>
      <form onSubmit={event => { event.preventDefault(); useId() }}>
        <label>{t('stats.gameNumberOrAddress')}
          <input value={idText} onChange={event => { setIdText(event.target.value); setError('') }} placeholder={t('stats.gameNumberPlaceholder')} maxLength={300} spellCheck={false} autoComplete="off" aria-invalid={!!error} aria-describedby="retro-id-help" />
        </label>
        <p id="retro-id-help" className="muted-text">{t('stats.gameNumberHelp')}</p>
        {error && <div className="form-error" role="alert">{error}</div>}
        <div className="modal-actions">
          <button type="button" className="secondary-button" disabled={busy} onClick={() => void apply(() => window.lobby.retro.rematch(gameId), t('stats.rematchFailed'))}>{t('stats.identifyAgain')}</button>
          {matched && <button type="button" className="secondary-button" disabled={busy} onClick={() => void apply(() => window.lobby.achievements.clearSource(gameId, 'retroachievements'), t('stats.removeMatchFailed'))}>{t('stats.removeMatch')}</button>}
          <button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
          <button type="submit" className="primary-button" disabled={busy || !idText.trim()}>{t('stats.useThisId')}</button>
        </div>
      </form>
    </div>
  </div>, document.body)
}
