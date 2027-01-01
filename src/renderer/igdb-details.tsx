// IGDB details on the game page: description, companies, release date, time to beat, pictures,
// ratings, genres and the "Wrong game? Search IGDB" picker. Everything IGDB sends is rendered as
// plain React text; pictures come only from URLs the backend built from validated image ids.
import { useCallback, useEffect, useState } from 'react'
import { ChevronLeft, ChevronRight, X } from 'lucide-react'
import type { Game, IgdbMetadataView, IgdbRating, IgdbSearchResult, IgdbTimeToBeat, WikiView } from '../shared/types'
import { mergeAbout } from '../shared/about'
import { WikipediaCredit } from './wiki-details'
import { Spinner } from './loading-image'
import { useKeysUi } from './api-keys'
import { coverSrc, useCoverStatus } from './cover'
import { t } from '../shared/i18n'
import { T } from './language'

const emptyView: IgdbMetadataView = { configured: false, pending: false, checked: false }

const releaseYear = (ms?: number) => ms === undefined ? '' : String(new Date(ms).getUTCFullYear())

export function IgdbAttribution({ className, images }: { className?: string; images?: boolean }) {
  return <span className={'igdb-attribution' + (className ? ' ' + className : '')}><T id="game.igdbGameData" tags={{ a: text => <a href="https://www.igdb.com/">{text}</a> }} />{images && <> · <T id="game.igdbImages" tags={{ a: text => <a href="https://www.igdb.com/">{text}</a> }} /></>}</span>
}

const hltbSearch = (title: string) => 'https://howlongtobeat.com/?q=' + encodeURIComponent(title.slice(0, 200))

function TimeToBeat({ time, title }: { time: IgdbTimeToBeat; title: string }) {
  const tiles: Array<[string, string | undefined]> = [
    [t('game.mainStory'), time.mainStory],
    [t('game.mainExtras'), time.mainExtras],
    [t('game.completionist'), time.completionist]
  ]
  return <div className="gp-ttb">
    <div className="gp-ttb-head"><h3>{t('game.timeToBeat')}</h3>{time.count ? <small>{t('game.submissions', { count: time.count })}</small> : null}</div>
    <div className="gp-ttb-tiles">
      {tiles.map(([label, value]) => <div key={label} className={'gp-ttb-tile' + (value ? '' : ' is-missing')}><span>{label}</span><b><bdi dir="ltr">{value ?? '–'}</bdi></b></div>)}
    </div>
    <a className="external-link gp-ttb-link" href={hltbSearch(title)}>{t('game.searchHltb')}</a>
  </div>
}

export interface LightboxImage { full: string; alt: string; igdb: boolean;  caption?: string }

export function Lightbox({ images, index, onIndex, onClose }: { images: LightboxImage[]; index: number; onIndex(index: number): void; onClose(): void }) {
  const image = images[index]
  const src = coverSrc(image?.full)
  const status = useCoverStatus(src)
  const step = useCallback((delta: number) => onIndex((index + delta + images.length) % images.length), [index, images.length, onIndex])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose()
      else if (event.key === 'ArrowRight') step(1)
      else if (event.key === 'ArrowLeft') step(-1)
      else return
      event.stopImmediatePropagation(); event.preventDefault()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose, step])
  if (!image) return null
  return <div className="modal-scrim gp-lightbox" role="dialog" aria-label={t('game.pictureViewer')} onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="gp-lightbox-frame">
      {status === 'loading' && <div className="cover-shimmer" aria-hidden="true"><Spinner /></div>}
      {src && <img key={src} src={src} alt={image.alt} className={status === 'loaded' ? 'loaded' : ''} />}
      {status === 'error' && <div className="gp-lightbox-error">{t('game.pictureFailed')}</div>}
    </div>
    {images.length > 1 && <>
      <button type="button" className="gp-lightbox-nav prev" aria-label={t('game.previousPicture')} onClick={() => step(-1)}><ChevronLeft size={22} /></button>
      <button type="button" className="gp-lightbox-nav next" aria-label={t('game.nextPicture')} onClick={() => step(1)}><ChevronRight size={22} /></button>
    </>}
    <button type="button" className="gp-lightbox-close" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button>
    <div className="gp-lightbox-meta">{index + 1} / {images.length}{image.caption && <> · {image.caption}</>}{image.igdb && <> · <IgdbAttribution images /></>}</div>
  </div>
}

export function useIgdb(gameId: string) {
  const [view, setView] = useState<IgdbMetadataView>(emptyView)
  useEffect(() => {
    let live = true
    setView(emptyView)
    window.lobby.igdb.get(gameId).then(next => { if (live) setView(next) }).catch(() => {})
    const off = window.lobby.igdb.onMetadata(event => {
      if (!live || event.gameId !== gameId) return
      if (event.changed) window.lobby.igdb.get(gameId).then(next => { if (live) setView(next) }).catch(() => {})
      else setView(current => ({ ...current, pending: false }))
    })
    return () => { live = false; off() }
  }, [gameId])
  return { view, setView }
}

function WikidataAttribution({ url }: { url?: string }) {
  return <span className="igdb-attribution">{url ? <T id="game.factsFromLink" tags={{ a: text => <a href={url}>{text}</a> }} /> : t('game.factsFrom')}</span>
}

export function IgdbAbout({ view, wiki, title, onSearch, onWikiSearch }: { view: IgdbMetadataView; wiki: WikiView; title: string; onSearch(): void; onWikiSearch(): void }) {
  const [more, setMore] = useState(false)
  const metadata = view.metadata
  const wikiData = wiki.enabled ? wiki.metadata : undefined
  useEffect(() => { setMore(false) }, [metadata?.igdbId])
  const ambiguous = wiki.enabled && wiki.status === 'ambiguous' && !wiki.pending
  if (!metadata && !wikiData) {
    const igdbHint = view.configured && view.checked && !view.pending
    if (!igdbHint && !ambiguous) return null
    return <div className="gp-igdb-hint muted-text">
      {igdbHint && <>{t('game.noIgdbMatch')}<button className="link-button" onClick={onSearch}>{t('game.searchIgdb')}</button></>}
      {ambiguous && <>{t('game.wikiSeveral')}<button className="link-button" onClick={onWikiSearch}>{t('game.chooseWikidata')}</button></>}
    </div>
  }
  const about = mergeAbout(metadata, wikiData)
  const facts: Array<[string, string | undefined]> = [
    [t('game.developer'), about.developers?.value],
    [t('game.publisher'), about.publishers?.value],
    [t('game.released'), about.released?.value],
    [t('game.platforms'), about.platforms?.value]
  ]
  const description = about.description
  return <section className="gp-about">
    <h2>{t('game.about')}</h2>
    {description
      ? <><p className="gp-about-text">{description.text}</p>{description.source === 'wikipedia' && <WikipediaCredit url={description.url} title={description.title} licence={wiki.textLicence} />}</>
      : metadata && <div className="muted-text">{t('game.noDescription')}</div>}
    {metadata?.storyline && (more
      ? <><div className="detail-label gp-about-label">{t('game.storyline')}</div><p className="gp-about-text">{metadata.storyline}</p><button className="link-button gp-about-more" onClick={() => setMore(false)}>{t('game.less')}</button></>
      : <button className="link-button gp-about-more" onClick={() => setMore(true)}>{t('game.moreStoryline')}</button>)}
    {facts.some(([, value]) => value) && <div className="gp-facts">
      {facts.map(([label, value]) => value ? <div key={label}><span>{label}</span><b>{value}</b></div> : null)}
    </div>}
    {view.timeToBeat && <TimeToBeat time={view.timeToBeat} title={metadata?.name || title} />}
  </section>
}

export function IgdbLinks({ view, wiki, onSearch, onWikiSearch }: { view: IgdbMetadataView; wiki: WikiView; onSearch(): void; onWikiSearch(): void }) {
  const metadata = view.metadata
  const wikiData = wiki.enabled ? wiki.metadata : undefined
  if (!metadata && !wikiData) return null
  const about = mergeAbout(metadata, wikiData)
  return <footer className="gp-igdb-links">
      {metadata?.url && <a className="external-link" href={metadata.url}>{t('game.viewIgdb')}</a>}
      {(metadata || view.configured) && <button className="link-button" onClick={onSearch} title={view.source === 'user' ? t('game.youChoseIgdb') : t('game.matchedAuto')}>{metadata ? t('game.wrongGame') : t('game.searchIgdb')}</button>}
      {wiki.enabled && <button className="link-button" onClick={onWikiSearch} title={wiki.source === 'user' ? t('game.youChoseWiki') : t('game.matchedAuto')}>{wikiData ? t('game.wrongItem') : t('game.findOnWikidata')}</button>}
      {about.usesIgdb && <IgdbAttribution images={(view.images ?? []).length > 0} />}
      {about.usesWikidata && <WikidataAttribution url={wiki.itemUrl} />}
  </footer>
}

function ratingText(rating: IgdbRating, noun: 'reviews' | 'ratings') {
  return rating.count ? t(noun === 'reviews' ? 'game.reviews' : 'game.ratings', { count: rating.count }) : undefined
}

const band = (score: number) => score >= 75 ? 'high' : score >= 50 ? 'mid' : 'low'

function ScoreTile({ label, title, rating, noun }: { label: string; title: string; rating: IgdbRating; noun: 'reviews' | 'ratings' }) {
  const count = ratingText(rating, noun)
  return <div className={'gp-score band-' + band(rating.score)} title={title}>
    <span>{label}</span>
    <b>{rating.score}<small>/100</small></b>
    {count && <small className="gp-score-count">{count}</small>}
  </div>
}

export function IgdbRatings({ view }: { view: IgdbMetadataView }) {
  const critic = view.metadata?.criticRating
  const user = view.metadata?.userRating
  if (!critic && !user) return null
  return <div className="gp-side-block"><div className="detail-label">{t('game.rating')}</div>
    <div className="gp-scores">
      {critic && <ScoreTile label={t('game.critics')} title={t('game.criticTitle')} rating={critic} noun="reviews" />}
      {user && <ScoreTile label={t('game.users')} title={t('game.userTitle')} rating={user} noun="ratings" />}
    </div>
    <IgdbAttribution className="gp-side-attribution" />
  </div>
}

export function GenreBlock({ game, view, wiki }: { game: Game; view: IgdbMetadataView; wiki?: WikiView }) {
  const userGenre = game.genre?.trim()
  const merged = mergeAbout(view.metadata, wiki?.enabled ? wiki.metadata : undefined, userGenre)
  const fromWikidata = merged.genres.source === 'wikidata'
  const igdbGenres = merged.genres.values
  const hasRatings = !!(view.metadata?.criticRating || view.metadata?.userRating)
  return <div className="gp-side-block"><div className="detail-label">{t('game.genre')}</div>
    {userGenre ? <div className="muted-text">{userGenre}</div> : igdbGenres.length === 0 && <div className="muted-text">{t('common.notSet')}</div>}
    {igdbGenres.length > 0 && <div className="chip-group compact" title={fromWikidata ? t('game.genresFromWikidata') : t('game.genresFromIgdb')}>{igdbGenres.map(genre => <span key={genre} className="chip static">{genre}</span>)}</div>}
    {igdbGenres.length > 0 && !hasRatings && !fromWikidata && <IgdbAttribution className="gp-side-attribution" />}
    {fromWikidata && <span className="igdb-attribution gp-side-attribution">{t('game.genresFromWikidataCc0')}</span>}
  </div>
}

export function IgdbPicker({ game, view, onClose, onChosen }: { game: Game; view: IgdbMetadataView; onClose(): void; onChosen(view: IgdbMetadataView): void }) {
  const { openSheet } = useKeysUi()
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<IgdbSearchResult[] | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const run = useCallback(async (text?: string) => {
    setBusy(true); setError('')
    try { setResults(await window.lobby.igdb.search(game.id, text?.trim() || undefined)) }
    catch (reason) { setResults([]); setError(reason instanceof Error ? reason.message : t('game.igdbSearchFailed')) }
    finally { setBusy(false) }
  }, [game.id])
  useEffect(() => { if (view.configured) void run() }, [run, view.configured])
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.stopImmediatePropagation(); event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose])
  const choose = async (result: IgdbSearchResult) => {
    setBusy(true); setError('')
    try { onChosen(await window.lobby.igdb.choose(game.id, result.igdbId)) }
    catch (reason) { setError(reason instanceof Error ? reason.message : t('game.igdbChooseFailed')) }
    finally { setBusy(false) }
  }
  const reset = async () => {
    setBusy(true); setError('')
    try { onChosen(await window.lobby.igdb.resetMatch(game.id)) }
    catch (reason) { setError(reason instanceof Error ? reason.message : t('game.resetMatchFailed')) }
    finally { setBusy(false) }
  }
  const current = view.metadata?.igdbId
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal link-modal" role="dialog" aria-label={t('game.findOnIgdbTitle', { title: game.title })}>
      <div className="modal-head"><h2>{t('game.findOnIgdb')}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      {!view.configured
        ? <div className="empty-inline">{t('game.igdbNeedsKey')}<br /><button className="secondary-button" onClick={() => openSheet('igdb')}>{t('game.addApiKey')}</button></div>
        : <>
          <p><T id="game.chooseIgdb" values={{ title: game.title }} tags={{ b: text => <b>{text}</b> }} /> <IgdbAttribution /></p>
          <form onSubmit={event => { event.preventDefault(); void run(query) }}>
            <label>{t('game.searchIgdb')}<input value={query} onChange={event => setQuery(event.target.value)} placeholder={game.title} maxLength={200} autoFocus spellCheck={false} /></label>
          </form>
          {error && <div className="form-error" role="alert">{error}</div>}
          <div className="link-game-list">
            {busy && results === null && <div className="empty-inline">{t('game.searchingIgdb')}</div>}
            {results?.map(result => <button className="link-game-row" key={result.igdbId} disabled={busy} onClick={() => void choose(result)}>
              <span><b>{result.name}</b><small>{[releaseYear(result.releaseDate), result.platforms.slice(0, 6).join(', '), result.mainGame ? '' : t('game.dlcEdition')].filter(Boolean).join(' · ') || t('game.igdbNumber', { id: String(result.igdbId) })}</small></span>
              <span>{result.igdbId === current ? t('game.current') : t('game.useThis')}</span>
            </button>)}
            {results !== null && results.length === 0 && !error && <div className="empty-inline">{t('game.noIgdbResults')}</div>}
          </div>
        </>}
      <div className="modal-actions">
        {view.source === 'user' && <button className="secondary-button" disabled={busy} onClick={() => void reset()}>{t('game.useAutoMatch')}</button>}
        <button className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
      </div>
    </div>
  </div>
}
