// Asks about games that are in the library more than once: a banner on the main page and a dialog that lists
// every copy with its store or launcher. Nothing is merged without a click, and a merge can be undone
// by unlinking on the game page. The same pairs are also listed under Settings → Review.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { Combine, X } from 'lucide-react'
import type { CustomLauncher, Game, ReviewItem } from '../shared/types'
import { bannerText, duplicateGroups, hasNew, parseSeen, sourceName, sourceState, type DuplicateGroup } from '../shared/duplicates'
import { defaultRoute } from '../shared/routes'
import { t } from '../shared/i18n'
import { formatTotal } from './format'
import { RouteIcon } from './launcher-icon'
import { LinkReview } from './link-review'
import './duplicates.css'

const SEEN_KEY = 'gameLobby.duplicatesLater'
const messageOf = (error: unknown) => error instanceof Error ? error.message : typeof error === 'string' ? error : t('folders.somethingWrong')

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
    <button type="button" className="primary-button" onClick={onReview}>{t('folders.review')}</button>
    <button type="button" className="update-notice-close" title={t('folders.later')} aria-label={t('folders.laterAskAgain')} onClick={duplicates.later}><X size={16} /></button>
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
          <small>{[game.title !== group.games[0].title && game.title, main && sourceState(main), played >= 60 && t('folders.playedTotal', { time: formatTotal(played) })].filter(Boolean).join(' · ')}</small>
        </span>
      </>
      return <li key={game.id}>{many ? <label className="dup-row">{row}</label> : <div className="dup-row">{row}</div>}</li>
    })}</ul>
    <div className="dup-actions">
      <button type="button" className="primary-button" disabled={busy || picked.length < 2} onClick={() => onMerge(picked)}>{t('folders.merge')}</button>
      <button type="button" className="secondary-button" disabled={busy || picked.length < 2} onClick={() => onDetails(picked)}>{t('folders.chooseDetails')}</button>
      <button type="button" className="secondary-button" disabled={busy} onClick={onSeparate}>{t('folders.keepSeparate')}</button>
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
    say(t('folders.gameMerged', { title: games[0].title }))
  })
  const separate = (group: DuplicateGroup) => run(async () => {
    for (const id of group.itemIds) await window.lobby.health.dismiss(id)
    say(t('folders.keptSeparate', { title: group.games[0].title }))
  })
  if (details) return <LinkReview gameIds={details} onClose={() => setDetails(null)} onLinked={games => { setDetails(null); onGames(games); say(t('folders.gamesMerged')); void duplicates.reload() }} />
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget && !busy) close() }}>
    <div className="modal dup-modal" role="dialog" aria-modal="true" aria-label={t('folders.gamesFoundMoreThanOnce')} onKeyDown={event => { if (event.key === 'Escape' && !busy) { event.stopPropagation(); close() } }}>
      <div className="modal-head"><h2>{t('folders.gamesFoundMoreThanOnce')}</h2><button type="button" aria-label={t('common.close')} disabled={busy} autoFocus onClick={close}><X size={16} /></button></div>
      <p className="muted-text">{t('folders.mergedGameHelp')}</p>
      {error && <div className="form-error" role="alert">{error}</div>}
      {groups.length > 0
        ? <ul className="dup-list">{groups.map(group => <Group key={group.key} group={group} launchers={launchers} seconds={seconds} busy={busy} onMerge={games => void merge(games)} onDetails={games => setDetails(games.map(game => game.id))} onSeparate={() => void separate(group)} />)}</ul>
        : <div className="empty-inline">{t('folders.allDone')}</div>}
      <div className="modal-actions"><button type="button" className="secondary-button" disabled={busy} onClick={close}>{groups.length > 0 ? t('folders.later') : t('common.done')}</button></div>
    </div>
  </div>
}
