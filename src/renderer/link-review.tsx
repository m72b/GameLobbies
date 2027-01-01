// The review step for linking games; nothing merges without it.

import { useEffect, useState } from 'react'
import { X } from 'lucide-react'
import { coverUrl } from './lobby-api'
import { formatTotal } from './format'
import { STATUS_NAMES } from '../shared/backlog'
import { withRouteName } from '../shared/routes'
import { t } from '../shared/i18n'
import { FadeImg } from './loading-image'
import type { Game, LinkChoices, LinkPreview, LinkPreviewGame } from '../shared/types'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

type ChoiceKey = 'coverFrom' | 'heroFrom' | 'notesFrom' | 'statusFrom' | 'reviewFrom' | 'igdbFrom'

function ChoiceGroup({ legend, games, value, onChange, describe, name }: { legend: string; games: LinkPreviewGame[]; value: string; onChange(id: string): void; describe(game: LinkPreviewGame): string; name: string }) {
  return <fieldset className="review-choices"><legend>{legend}</legend>
    {games.map(game => <label key={game.id}><input type="radio" name={name} checked={value === game.id} onChange={() => onChange(game.id)} /> {describe(game)}</label>)}
  </fieldset>
}

export function LinkReview({ gameIds, reviewId, onClose, onLinked }: { gameIds: string[]; reviewId?: string; onClose(): void; onLinked(games: Game[], keptId: string): void }) {
  const [preview, setPreview] = useState<LinkPreview | null>(null)
  const [choices, setChoices] = useState<LinkChoices | null>(null)
  const [custom, setCustom] = useState('')
  const [useCustom, setUseCustom] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const idsKey = gameIds.join('\n')

  const sharedTitle = (next: LinkChoices | null, p: LinkPreview | null) => useCustom ? custom.trim() : p?.games.find(game => game.id === next?.titleFrom)?.title
  const load = (title?: string) => window.lobby.library.linkPreview(gameIds, title || undefined)
  useEffect(() => {
    let live = true
    setPreview(null); setChoices(null); setError('')
    load().then(next => { if (live) { setPreview(next); setChoices(next.defaults) } }).catch(caught => { if (live) setError(errorText(caught, t('folders.couldNotPrepareLink'))) })
    return () => { live = false }
  }, [idsKey]) // eslint-disable-line react-hooks/exhaustive-deps
  const refresh = (next: LinkChoices, title?: string) => {
    load(title ?? sharedTitle(next, preview)).then(p => setPreview(current => current ? { ...current, routes: p.routes } : p)).catch(() => {})
  }
  const set = (patch: Partial<LinkChoices>) => setChoices(current => current ? { ...current, ...patch } : current)

  const submit = async () => {
    if (!choices) return
    setBusy(true); setError('')
    try {
      const games = await window.lobby.library.link(gameIds, { ...choices, customTitle: useCustom && custom.trim() ? custom.trim() : undefined }, reviewId)
      onLinked(games, choices.keep)
    } catch (caught) { setError(errorText(caught, t('folders.couldNotLinkGames'))) }
    finally { setBusy(false) }
  }

  const games = preview?.games ?? []
  const byId = (id: string) => games.find(game => game.id === id)
  const withHero = games.filter(game => game.hasHero)
  const withNotes = games.filter(game => game.hasNotes)
  const withStatus = games.filter(game => game.status)
  const withReview = games.filter(game => game.hasReview)
  const withIgdb = games.filter(game => game.igdbName)
  const titles = games.filter((game, index) => games.findIndex(other => other.title === game.title) === index)
  const pick = (key: ChoiceKey) => (id: string) => set({ [key]: id } as Partial<LinkChoices>)

  return <div className="modal-scrim"><div className="modal link-modal link-review" role="dialog" aria-label={t('folders.reviewLink')}>
    <div className="modal-head"><h2>{t('folders.linkCountGames', { count: gameIds.length })}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
    {!preview && !error && <div className="empty-inline">{t('folders.preparing')}</div>}
    {error && <div className="form-error" role="alert">{error}</div>}
    {preview && choices && <div className="link-review-body">
      <p>{t('folders.linkIntro')}</p>
      <ul className="review-games">{games.map(game => <li key={game.id}><b>{game.title}</b> · {game.store} · {formatTotal(game.playtimeSeconds)} · {t('folders.sessionsCount', { count: game.sessions })}{game.linked > 0 ? ' · ' + t('folders.linkedAlready', { count: game.linked }) : ''}{game.favorite ? ' · ★' : ''}</li>)}</ul>

      <ChoiceGroup legend={t('folders.keepWhichEntry')} name="link-keep" games={games} value={choices.keep} onChange={id => set({ keep: id })} describe={game => game.title + ' · ' + game.store} />

      <fieldset className="review-choices"><legend>{t('folders.title')}</legend>
        {titles.map(game => <label key={game.id}><input type="radio" name="link-title" checked={!useCustom && choices.titleFrom === game.id} onChange={() => { setUseCustom(false); const next = { ...choices, titleFrom: game.id }; setChoices(next); refresh(next, game.title) }} /> {game.title}</label>)}
        <label><input type="radio" name="link-title" checked={useCustom} onChange={() => setUseCustom(true)} /> <input className="link-custom-title" value={custom} maxLength={300} placeholder={t('folders.anotherTitle')} onFocus={() => setUseCustom(true)} onChange={event => setCustom(event.target.value)} onBlur={() => { if (useCustom && custom.trim()) refresh(choices, custom.trim()) }} /></label>
      </fieldset>

      {preview.conflicts.cover
        ? <fieldset className="review-choices"><legend>{t('folders.cover')}</legend>
          <div className="link-covers">{games.map(game => <label key={game.id} className={'link-cover' + (choices.coverFrom === game.id ? ' chosen' : '')}><input type="radio" name="link-cover" checked={choices.coverFrom === game.id} onChange={() => set({ coverFrom: game.id })} />{game.cover ? <FadeImg src={coverUrl(game.cover)} alt="" /> : <span className="link-cover-none">{t('folders.noCover')}</span>}<small>{game.title}{game.customCover ? ' · ' + t('folders.yours') : ''}</small></label>)}</div>
        </fieldset>
        : <p className="muted-text">{t('folders.coverOf', { name: byId(choices.coverFrom)?.title ?? t('folders.theKeptEntry') })}</p>}
      {withHero.length > 1 && <ChoiceGroup legend={t('folders.gamePageArt')} name="link-hero" games={withHero} value={choices.heroFrom} onChange={pick('heroFrom')} describe={game => game.title} />}
      {withNotes.length > 1 && <ChoiceGroup legend={t('folders.scoreAndNotes')} name="link-notes" games={withNotes} value={choices.notesFrom} onChange={pick('notesFrom')} describe={game => game.title} />}
      {preview.conflicts.status && <ChoiceGroup legend={t('folders.statusBothKept')} name="link-status" games={withStatus} value={choices.statusFrom ?? choices.keep} onChange={pick('statusFrom')} describe={game => STATUS_NAMES[game.status!] + ' · ' + game.title} />}
      {withReview.length > 1 && <ChoiceGroup legend={t('folders.yourReview')} name="link-your-review" games={withReview} value={choices.reviewFrom ?? choices.keep} onChange={pick('reviewFrom')} describe={game => game.title} />}
      {withIgdb.length > 1 && preview.conflicts.igdb && <ChoiceGroup legend={t('folders.igdbDetails')} name="link-igdb" games={withIgdb} value={choices.igdbFrom} onChange={pick('igdbFrom')} describe={game => t('folders.igdbFor', { name: game.igdbName ?? '', title: game.title }) + (game.igdbChosen ? ' · ' + t('folders.chosenByYou') : '')} />}
      <label className="toggle-row"><span>{preview.conflicts.favorite ? t('folders.favoriteOneOfThem') : t('folders.favorite')}</span><input type="checkbox" checked={choices.favorite} onChange={event => set({ favorite: event.target.checked })} /></label>

      <div className="detail-label">{t('folders.playFromAfterLinking')}</div>
      <ul className="review-games link-routes">{preview.routes.map((route, index) => <li key={route.sourceId + index}>{withRouteName(route.store, route)}{route.suggested ? <span className="status-pill">{t('folders.suggestedName')}</span> : null}<small>{(route.installed ? ' · ' + t('folders.routeInstalled') : route.owned ? ' · ' + t('folders.routeOwned') : '') + ' · ' + t('folders.fromEntry', { name: byId(route.gameId)?.title ?? t('folders.anotherEntry') })}</small></li>)}</ul>
      <p className="muted-text">{t('folders.linkTotals', { time: formatTotal(preview.playtimeSeconds), count: preview.sessions })}</p>
    </div>}
    <div className="modal-actions"><button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button><button type="button" className="primary-button" disabled={!choices || busy || (useCustom && !custom.trim())} onClick={() => void submit()}>{busy ? t('folders.linking') : t('folders.linkGames')}</button></div>
  </div></div>
}
