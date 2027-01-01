// The "recently added" shelf.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { X } from 'lucide-react'
import type { Game, RecentGame } from '../shared/types'
import { coverStyle } from './cover'
import { CoverLayer, useCover } from './poster'
import { t } from '../shared/i18n'

function ShelfCard({ game, index, onOpen, onDismiss }: { game: Game; index: number; onOpen: (from: Element) => void; onDismiss: () => void }) {
  const { src, status } = useCover(game)
  return <article className="recent-card" onClick={event => onOpen(event.currentTarget)}>
    <div className={'poster cover-' + status} style={{ ...coverStyle(game, index), aspectRatio: '2 / 3' }}>
      <CoverLayer src={src} status={status} />
      <div className="poster-vignette" />
      <div className="poster-title-mark">{status !== 'loaded' && game.title.toUpperCase()}</div>
      <button className="recent-dismiss" aria-label={t('app.dismissGame', { title: game.title })} title={t('app.seenIt')} onClick={event => { event.stopPropagation(); onDismiss() }}><X size={16} /></button>
    </div>
    <div className="card-title">{game.title}</div>
  </article>
}

export function RecentShelf({ games, libraryVersion, onOpen }: { games: Game[]; libraryVersion: number; onOpen: (game: Game, from?: Element) => void }) {
  const [recent, setRecent] = useState<RecentGame[]>([])
  useEffect(() => {
    let alive = true
    window.lobby.recent.list().then(list => { if (alive) setRecent(list) }).catch(() => {  })
    return () => { alive = false }
  }, [libraryVersion])
  const byId = useMemo(() => new Map(games.map(game => [game.id, game])), [games])
  const shown = recent.map(item => byId.get(item.gameId)).filter((game): game is Game => !!game && !game.hidden)
  const dismiss = useCallback((gameId?: string) => {
    window.lobby.recent.dismiss(gameId).then(setRecent).catch(() => {  })
  }, [])
  if (!shown.length) return null
  return <section className="recent-shelf" aria-label={t('app.recentlyAdded')}>
    <div className="recent-head"><h2>{t('app.recentlyAdded')}</h2><span className="recent-count">{shown.length}</span><span className="meta-spacer" /><button className="recent-clear" onClick={() => dismiss()}>{t('app.dismissAll')}</button></div>
    <div className="recent-row">{shown.map((game, index) => <ShelfCard key={game.id} game={game} index={index} onOpen={from => onOpen(game, from)} onDismiss={() => dismiss(game.id)} />)}</div>
  </section>
}
