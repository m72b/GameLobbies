// The built-in Wikidata / Wikipedia / Wikimedia Commons provider on the game page: the cached
// view (updated live), image credits, and "Find on Wikidata" for choosing the right item.
// Everything Wikimedia sends is rendered as plain React text; links open in the browser through
// the app's external-link allow list (Wikipedia, Wikidata, Commons, Creative Commons only).
import { useCallback, useEffect, useState } from 'react'
import { X } from 'lucide-react'
import type { Game, WikiCandidate, WikiImage, WikiView } from '../shared/types'
import { creditText } from '../shared/about'
import { t } from '../shared/i18n'
import { T } from './language'

export const emptyWikiView: WikiView = { enabled: false, pending: false, checked: false, candidates: [], logos: [], covers: [] }

export function useWikimedia(gameId: string) {
  const [view, setView] = useState<WikiView>(emptyWikiView)
  useEffect(() => {
    let live = true
    setView(emptyWikiView)
    const load = () => window.lobby.wikimedia.get(gameId).then(next => { if (live) setView(next) }).catch(() => {})
    void load()
    const off = window.lobby.wikimedia.onMetadata(event => {
      if (!live || event.gameId !== gameId) return
      if (event.changed) void load()
      else setView(current => ({ ...current, pending: false }))
    })
    return () => { live = false; off() }
  }, [gameId])
  return { view, setView }
}

export function ImageCredit({ image, className }: { image: WikiImage; className?: string }) {
  return <span className={'wiki-credit' + (className ? ' ' + className : '')} title={image.restrictions ? t('game.restrictions', { text: image.restrictions }) : undefined}>
    <a className="external-link" href={image.sourcePage}>{creditText(image)}</a>
    {image.licenceUrl && <> · <a className="external-link" href={image.licenceUrl}>{t('game.licence')}</a></>}
  </span>
}

export function WikipediaCredit({ url, title, licence }: { url?: string; title?: string; licence?: { name: string; url: string } }) {
  return <span className="wiki-credit">{t('game.fromWikipedia')}{url && <> · <a className="external-link" href={url}>{title ? t('game.quoted', { title }) : t('game.article')}</a></>}{licence && <> · <a className="external-link" href={licence.url}>{licence.name}</a></>}</span>
}

const candidateLine = (c: WikiCandidate) => [c.description, c.year ? String(c.year) : ''].filter(Boolean).join(' · ') || c.qid

export function WikiPicker({ game, view, onClose, onChosen }: { game: Game; view: WikiView; onClose(): void; onChosen(view: WikiView): void }) {
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<WikiCandidate[] | null>(view.status === 'ambiguous' && view.candidates.length ? view.candidates : null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const run = useCallback(async (text?: string) => {
    setBusy(true); setError('')
    try { setResults(await window.lobby.wikimedia.search(game.id, text?.trim() || undefined)) }
    catch (reason) { setResults([]); setError(reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : t('game.wikiSearchFailed')) }
    finally { setBusy(false) }
  }, [game.id])
  useEffect(() => { if (view.enabled && results === null) void run() }, [run, view.enabled]) // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.stopImmediatePropagation(); event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose])
  const act = async (job: () => Promise<WikiView>, fallback: string) => {
    setBusy(true); setError('')
    try { onChosen(await job()) }
    catch (reason) { setError(reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : fallback) }
    finally { setBusy(false) }
  }
  const current = view.metadata?.qid
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal link-modal" role="dialog" aria-label={t('game.findOnWikidataTitle', { title: game.title })}>
      <div className="modal-head"><h2>{t('game.findOnWikidata')}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      {!view.enabled
        ? <div className="empty-inline">{t('game.wikiOff')}<br /><button className="secondary-button" onClick={() => void window.lobby.settings.open('metadata')}>{t('game.openSettings')}</button></div>
        : <>
          <p><T id="game.chooseWiki" values={{ title: game.title }} tags={{ b: text => <b>{text}</b> }} /></p>
          {view.status === 'ambiguous' && <p className="muted-text">{t('game.wikiAmbiguous')}</p>}
          <form onSubmit={event => { event.preventDefault(); void run(query) }}>
            <label>{t('game.searchWikidata')}<input value={query} onChange={event => setQuery(event.target.value)} placeholder={game.title} maxLength={200} autoFocus spellCheck={false} /></label>
          </form>
          {error && <div className="form-error" role="alert">{error}</div>}
          <div className="link-game-list">
            {busy && results === null && <div className="empty-inline">{t('game.searchingWikidata')}</div>}
            {results?.map(result => <button className="link-game-row" key={result.qid} disabled={busy} onClick={() => void act(() => window.lobby.wikimedia.choose(game.id, result.qid), t('game.wikiChooseFailed'))}>
              <span><b>{result.label}</b><small>{candidateLine(result)}</small></span>
              <span>{result.qid === current ? t('game.current') : t('game.useThis')}</span>
            </button>)}
            {results !== null && results.length === 0 && !error && <div className="empty-inline">{t('game.noWikiResults')}</div>}
          </div>
        </>}
      <div className="modal-actions">
        {view.source === 'user' && <button className="secondary-button" disabled={busy} onClick={() => void act(() => window.lobby.wikimedia.resetMatch(game.id), t('game.resetMatchFailed'))}>{t('game.useAutoMatch')}</button>}
        <button className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
      </div>
    </div>
  </div>
}
