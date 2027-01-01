// Library health review items: kinds, labels and titles.

import { useState } from 'react'
import { LinkReview } from './link-review'
import { t } from '../shared/i18n'
import type { HealthSummary, ReviewItem } from '../shared/types'

export type HealthKind = 'missing-file' | 'health-duplicate' | 'duplicate-route'
export type HealthReviewItem = Extract<ReviewItem, { kind: HealthKind }>
export const isHealthItem = (item: ReviewItem): item is HealthReviewItem => item.kind === 'missing-file' || item.kind === 'health-duplicate' || item.kind === 'duplicate-route'

export const healthLabels: Record<HealthKind, string> = {
  get 'missing-file'() { return t('folders.healthMissingFile') },
  get 'health-duplicate'() { return t('folders.healthDuplicateGames') },
  get 'duplicate-route'() { return t('folders.healthDuplicateRoutes') }
}
export const healthTitle = (item: HealthReviewItem) => item.kind === 'health-duplicate' ? item.details.games.map(game => game.title).join(' / ') : item.details.title

const reasonText = {
  get title() { return t('folders.reasonTitle') },
  get 'store-id'() { return t('folders.reasonStoreId') },
  get 'same-file'() { return t('folders.reasonSameFile') }
}
type Run = (action: () => Promise<ReviewItem[]>, done: string) => void
type Props<K extends HealthKind> = { item: Extract<ReviewItem, { kind: K }>; run: Run; busy: boolean }

function MissingItem({ item, run, busy }: Props<'missing-file'>) {
  const [confirming, setConfirming] = useState(false)
  const d = item.details
  const offline = d.status === 'offline'
  const id = item.id
  return <>
    <p className="muted-text">{offline
      ? (d.drive ? t('folders.driveNotConnectedNamed', { drive: d.drive }) : t('folders.driveNotConnected'))
      : d.folder ? t('folders.gameFolderMissing') : t('folders.fileMissing')}</p>
    <div className="root-path" title={d.path}>{d.path}</div>
    {!offline && d.candidates.length > 0 && <fieldset className="review-choices"><legend>{t('folders.foundInFolders')}</legend>
      {d.candidates.map((candidate, index) => <div className="root-row" key={candidate}><div className="root-main"><div className="root-path" title={candidate}>{candidate}</div></div>
        <button type="button" className="primary-button" disabled={busy} onClick={() => run(() => window.lobby.health.useFound(id, index), t('folders.locationUpdated'))}>{t('folders.useThisLocation')}</button></div>)}</fieldset>}
    {confirming
      ? <div className="settings-actions"><span className="muted-text">{t('folders.removeRouteQuestion')}</span>
        <button type="button" className="primary-button" disabled={busy} onClick={() => run(() => window.lobby.health.removeRoute(id, true), t('folders.routeRemoved'))}>{t('folders.removeRoute')}</button>
        <button type="button" className="secondary-button" onClick={() => setConfirming(false)}>{t('common.cancel')}</button></div>
      : <div className="settings-actions">
        {!offline && <button type="button" className="secondary-button" disabled={busy} onClick={() => run(() => window.lobby.health.locate(id), t('folders.locationUpdated'))}>{t('folders.locate')}</button>}
        <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>{t('folders.removeThisRoute')}</button>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => run(() => window.lobby.health.dismiss(id), t('folders.ignored'))}>{t('folders.ignore')}</button></div>}
  </>
}

function DuplicateGamesItem({ item, run, busy }: Props<'health-duplicate'>) {
  const [reviewing, setReviewing] = useState(false)
  const games = item.details.games
  const id = item.id
  return <>
    <p className="muted-text">{t('folders.looksSameGame', { reasons: item.details.reasons.map(reason => reasonText[reason]).join(', ') })}</p>
    <ul className="review-games">{games.map(game => <li key={game.gameId}><b>{game.title}</b> · {game.store} · {t('folders.minutes', { count: String(game.playtimeMinutes) })}{game.paths.map(path => <div className="root-path" key={path} title={path}>{path}</div>)}</li>)}</ul>
    <div className="settings-actions"><button type="button" className="secondary-button" disabled={busy} onClick={() => setReviewing(true)}>{t('folders.linkEllipsis')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => run(() => window.lobby.health.dismiss(id), t('folders.savedNotSuggestedAgain'))}>{t('folders.notDuplicates')}</button></div>
    {reviewing && <LinkReview gameIds={games.map(game => game.gameId)} reviewId={id} onClose={() => setReviewing(false)} onLinked={() => { setReviewing(false); run(() => window.lobby.review.list(), t('folders.gamesLinked')) }} />}
  </>
}
function DuplicateRouteItem({ item, run, busy }: Props<'duplicate-route'>) {
  const id = item.id
  return <>
    <p className="muted-text">{t('folders.duplicateRoutesHelp', { count: item.details.routes.length })}</p>
    <ul className="review-games">{item.details.routes.map((route, index) => <li key={index}>{route.store}<div className="root-path" title={route.target}>{route.target}</div></li>)}</ul>
    <div className="settings-actions"><button type="button" className="primary-button" disabled={busy} onClick={() => run(() => window.lobby.health.mergeRoutes(id), t('folders.routesMerged'))}>{t('folders.mergeRoutes')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => run(() => window.lobby.health.dismiss(id), t('folders.savedNotSuggestedAgain'))}>{t('folders.keepBoth')}</button></div>
  </>
}

export function HealthItem({ item, run, busy }: { item: HealthReviewItem; run: Run; busy: boolean }) {
  if (item.kind === 'missing-file') return <MissingItem item={item} run={run} busy={busy} />
  if (item.kind === 'health-duplicate') return <DuplicateGamesItem item={item} run={run} busy={busy} />
  return <DuplicateRouteItem item={item} run={run} busy={busy} />
}

function healthSummary(summary: HealthSummary): string {
  const games = t('folders.duplicateGamesCount', { count: summary.duplicateGames })
  const routes = t('folders.duplicateRoutesCount', { count: summary.duplicateRoutes })
  return t('folders.healthSummary', { missing: String(summary.missing), offline: String(summary.offline), games, routes })
}

export function HealthCheckCard({ say, onError }: { say(text: string): void; onError(text: string): void }) {
  const [checking, setChecking] = useState(false)
  const [summary, setSummary] = useState<HealthSummary | null>(null)
  const check = async () => {
    setChecking(true)
    try {
      setSummary(await window.lobby.health.check())
      say(t('folders.libraryChecked'))
    } catch (caught) { onError(caught instanceof Error ? caught.message : typeof caught === 'string' ? caught : t('folders.couldNotCheckLibrary')) }
    finally { setChecking(false) }
  }
  return <div className="settings-card">
    <h3>{t('folders.libraryHealth')}</h3>
    <p className="muted-text">{t('folders.libraryHealthHelp')}</p>
    <div className="settings-actions"><button type="button" className="secondary-button" disabled={checking} onClick={() => void check()}>{checking ? t('folders.checking') : t('folders.checkLibrary')}</button></div>
    {summary && <p className="muted-text">{healthSummary(summary)}</p>}
  </div>
}
