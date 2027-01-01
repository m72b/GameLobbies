// Asks about games that are in the library more than once: a banner on the main page and a dialog that lists
// every copy with its store or launcher. Nothing is merged without a click, and a merge can be undone
// by unlinking on the game page. The same pairs are also listed under Settings → Review.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { Combine, X } from 'lucide-react'
import type { CustomLauncher, Game, ReviewItem } from '../shared/types'
import { bannerText, duplicateGroups, hasNew, parseSeen, sourceName, sourceState, type DuplicateGroup } from '../shared/duplicates'
import { defaultRoute } from '../shared/routes'
import { formatTotal } from './format'
import { RouteIcon } from './launcher-icon'
import { LinkReview } from './link-review'
import './duplicates.css'

const SEEN_KEY = 'gameLobby.duplicatesLater'
const messageOf = (error: unknown) => error instanceof Error ? error.message : typeof error === 'string' ? error : 'Something went wrong'

export function useDuplicates(games: Game[], seconds: (game: Game) => number) {
  const [items, setItems] = useState<ReviewItem[]>([])
  const [seen, setSeen] = useState<string[]>(() => { try { return parseSeen(window.localStorage.getItem(SEEN_KEY)) } catch { return [] } })
  const reload = useCallback(async () => {
    try { setItems(await window.lobby.review.list()) } catch { /* the banner simply doesn't show */ }
  }, [])
  useEffect(() => {
    void reload()
    return window.lobby.review.onChanged(() => void reload())
  }, [reload])
  const groups = useMemo(() => duplicateGroups(items, games, seconds), [items, games, seconds])
  const later = () => {
    const ids = groups.flatMap(group => group.itemIds)
    setSeen(ids)
    try { window.localStorage.setItem(SEEN_KEY, JSON.stringify(ids)) } catch { /* asks again next time */ }
  }
  return { groups, ask: groups.length > 0 && hasNew(groups, seen), later, setItems, reload }
}
export type Duplicates = ReturnType<typeof useDuplicates>

export function DuplicatesBanner({ duplicates, launchers, onReview }: { duplicates: Duplicates; launchers: readonly CustomLauncher[]; onReview(): void }) {
  if (!duplicates.ask) return null
  const text = bannerText(duplicates.groups, launchers)
  return <div className="setup-banner dup-banner" role="status">
    <Combine size={16} aria-hidden="true" />
    <span><b>{text.title}</b> · {text.detail}</span>
    <button type="button" className="primary-button" onClick={onReview}>Review</button>
    <button type="button" className="update-notice-close" title="Later" aria-label="Later: ask again when more are found" onClick={duplicates.later}><X size={16} /></button>
  </div>
}

function Group({ group, launchers, seconds, busy, onMerge, onDetails, onSeparate }: { group: DuplicateGroup; launchers: readonly CustomLauncher[]; seconds(game: Game): number; busy: boolean; onMerge(games: Game[]): void; onDetails(games: Game[]): void; onSeparate(): void }) {
  const [left, setLeft] = useState<string[]>([])
  const many = group.games.length > 2
  const picked = group.games.filter(game => !left.includes(game.id))
  return <li className="dup-group">
    <b className="dup-title">{group.games[0].title}</b>
    <ul className="dup-copies">{group.games.map(game => {
      const main = game.routes[defaultRoute(game.routes)]
      const others = game.routes.filter(route => route !== main)
      const played = seconds(game)
      const row = <>
        {many && <input type="checkbox" checked={!left.includes(game.id)} disabled={busy} onChange={() => setLeft(current => current.includes(game.id) ? current.filter(id => id !== game.id) : [...current, game.id])} />}
        {main && <span className="store-badge small"><RouteIcon route={main} launchers={launchers} /></span>}
        <span className="dup-copy">
          <span className="dup-source">{main ? sourceName(main, launchers, game.routes) : game.store}{others.length > 0 && ' + ' + others.map(route => sourceName(route, launchers, game.routes)).join(', ')}</span>
          <small>{[game.title !== group.games[0].title && game.title, main && sourceState(main), played >= 60 && formatTotal(played) + ' played'].filter(Boolean).join(' · ')}</small>
        </span>
      </>
      return <li key={game.id}>{many ? <label className="dup-row">{row}</label> : <div className="dup-row">{row}</div>}</li>
    })}</ul>
    <div className="dup-actions">
      <button type="button" className="primary-button" disabled={busy || picked.length < 2} onClick={() => onMerge(picked)}>Merge</button>
      <button type="button" className="secondary-button" disabled={busy || picked.length < 2} onClick={() => onDetails(picked)}>Choose details…</button>
      <button type="button" className="secondary-button" disabled={busy} onClick={onSeparate}>Keep separate</button>
    </div>
  </li>
}

export function DuplicatesDialog({ duplicates, launchers, seconds, onGames, onClose, say }: { duplicates: Duplicates; launchers: readonly CustomLauncher[]; seconds(game: Game): number; onGames(games: Game[]): void; onClose(): void; say(text: string): void }) {
  const [details, setDetails] = useState<string[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const { groups } = duplicates
  const close = () => { duplicates.later(); onClose() }
  const run = async (action: () => Promise<void>) => {
    setBusy(true); setError('')
    try { await action() } catch (caught) { setError(messageOf(caught)) }
    finally { await duplicates.reload(); setBusy(false) }
  }
  const merge = (games: Game[]) => run(async () => {
    const ids = games.map(game => game.id)
    const preview = await window.lobby.library.linkPreview(ids)
    onGames(await window.lobby.library.link(ids, preview.defaults))
    say(games[0].title + ' merged')
  })
  const separate = (group: DuplicateGroup) => run(async () => {
    for (const id of group.itemIds) await window.lobby.health.dismiss(id)
    say('Kept separate. You won’t be asked about ' + group.games[0].title + ' again.')
  })
  if (details) return <LinkReview gameIds={details} onClose={() => setDetails(null)} onLinked={games => { setDetails(null); onGames(games); say('Games merged'); void duplicates.reload() }} />
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget && !busy) close() }}>
    <div className="modal dup-modal" role="dialog" aria-modal="true" aria-label="Games found more than once" onKeyDown={event => { if (event.key === 'Escape' && !busy) { event.stopPropagation(); close() } }}>
      <div className="modal-head"><h2>Games found more than once</h2><button type="button" aria-label="Close" disabled={busy} autoFocus onClick={close}><X size={16} /></button></div>
      <p className="muted-text">A merged game is one entry that keeps every place you can play it from, and adds up the playtime. You can split it again on its page.</p>
      {error && <div className="form-error" role="alert">{error}</div>}
      {groups.length > 0
        ? <ul className="dup-list">{groups.map(group => <Group key={group.key} group={group} launchers={launchers} seconds={seconds} busy={busy} onMerge={games => void merge(games)} onDetails={games => setDetails(games.map(game => game.id))} onSeparate={() => void separate(group)} />)}</ul>
        : <div className="empty-inline">All done. No other game is in your library more than once.</div>}
      <div className="modal-actions"><button type="button" className="secondary-button" disabled={busy} onClick={close}>{groups.length > 0 ? 'Later' : 'Done'}</button></div>
    </div>
  </div>
}
