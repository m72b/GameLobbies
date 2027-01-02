// The Statistics page: one page to scroll, with a row of links to its sections. The library figures
// come from `stats.summary` (fast); ratings, genres, studios, platforms, decades and the sessions for
// the month chart and the calendar come from `stats.details`; series and the world map need IGDB details. Opening a game and coming back keeps
// the scroll position and what was open.

import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { ArrowDown, ArrowLeft, ArrowUp, Gamepad2, Star, X } from 'lucide-react'
import type { IgdbBulkProgress, StatsCountry, StatsDetails, StatsGame, StatsGroup, StatsSummary, StatsTopGame } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { barWidth, busiest, calendarYears, countryGames, dayTotals, daysInMonth, decadeGames, defaultDirection, finishedMoreThanOnce, formatPercent, formatRating, gamesRated, genreLabel, highestRated, initials, lastMonths, mapShare, playedIn, playtimeBreakdown, ratingStep, seriesGames, shade, sortTop, storeHint, tasteByYear, type SessionRow, type SortDirection, type TopSortKey } from '../shared/stats'
import { countryName } from '../shared/countries'
import { useKeysUi } from './api-keys'
import { byYear } from '../shared/backlog'
import { formatDay } from './game-notes'
import './backlog.css'
import './stats.css'
import { coverSrc, cssUrl } from './cover'
import { formatTotal } from './format'
import { dateLocale, formatNumber, isRtl, t } from '../shared/i18n'

const HIDDEN_KEY = 'gameLobby.statsIncludeHidden'
const FEW = 8
const COVERS = 8
const SERIES = 4
const COUNTRIES = 10

type SectionId = 'play' | 'ratings' | 'most' | 'genres' | 'taste' | 'studios' | 'platforms' | 'series' | 'countries' | 'decades' | 'finished' | 'calendar' | 'library'
const navNames: Record<SectionId, () => string> = {
  play: () => t('stats.secPlayTime'),
  ratings: () => t('stats.secRatings'),
  most: () => t('stats.secMostPlayed'),
  genres: () => t('stats.navGenres'),
  taste: () => t('stats.navTaste'),
  studios: () => t('stats.secStudios'),
  platforms: () => t('stats.navPlatforms'),
  series: () => t('stats.secSeries'),
  countries: () => t('stats.navCountries'),
  decades: () => t('stats.navDecades'),
  finished: () => t('stats.secFinished'),
  calendar: () => t('stats.navCalendar'),
  library: () => t('stats.secLibrary')
}

interface Memory { scroll: number; open: Record<string, boolean>; rating: number | null; studios: 'developers' | 'publishers'; year: number | null; pick: string | null; country: number | null; returning: boolean }
const fresh = (): Memory => ({ scroll: 0, open: {}, rating: null, studios: 'developers', year: null, pick: null, country: null, returning: false })
let memory: Memory = fresh()

function storedHidden(): boolean {
  try { return window.localStorage.getItem(HIDDEN_KEY) === '1' } catch { return false }
}

const reducedMotion = () => ['reduced', 'off'].includes(document.documentElement.dataset.motion ?? '')
const monthName = (year: number, month: number, style: 'short' | 'long' = 'long') => new Date(year, month, 1).toLocaleDateString(dateLocale(), style === 'long' ? { month: 'long', year: 'numeric' } : { month: 'short' })
const stars = (value: number) => t('stats.starsLabel', { stars: formatRating(value) })

function Tile({ label, value, note, title, lead }: { label: string; value: string; note?: string; title?: string; lead?: boolean }) {
  return <div className={'stat-tile' + (lead ? ' lead' : '')} title={title}><div className="stat-label">{label}</div><div className="stat-value">{value}</div>{note && <div className="stat-note">{note}</div>}</div>
}

function Empty({ title, text }: { title: string; text: string }) {
  return <div className="stats-empty"><Gamepad2 size={28} /><h3>{title}</h3><p>{text}</p></div>
}

function Quiet({ children }: { children: ReactNode }) {
  return <p className="stats-quiet">{children}</p>
}

function BarRow({ name, count, percent, width }: { name: string; count: string; percent: number; width: number }) {
  return <div className="stat-bar-row" role="listitem">
    <span className="stat-bar-name" title={name}>{name}</span>
    <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: width + '%' }} /></span>
    <span className="stat-bar-count">{count}</span>
    <span className="stat-bar-percent">{formatPercent(percent)}</span>
  </div>
}

function Section({ id, title, action, half, children }: { id: SectionId; title: string; action?: ReactNode; half?: boolean; children: ReactNode }) {
  return <section className={'stats-section' + (half ? ' half' : '')} id={'stats-' + id} aria-labelledby={'stats-h-' + id}>
    <div className="stats-section-head"><h2 id={'stats-h-' + id} tabIndex={-1}>{title}</h2>{action}</div>
    {children}
  </section>
}

function ShowAll({ open, count, onToggle }: { open: boolean; count: number; onToggle(): void }) {
  return <button className="stats-more" aria-expanded={open} onClick={onToggle}>{open ? t('stats.showLess') : t('stats.showAll', { count: formatNumber(count) })}</button>
}

function Cover({ src, title }: { src?: string; title: string }) {
  const url = coverSrc(src)
  return <span className="sc-cover" style={url ? { backgroundImage: cssUrl(url) } : undefined} aria-hidden>{!url && <span>{title}</span>}</span>
}

function Covers({ games, note, onOpen, label }: { games: readonly StatsGame[]; note(game: StatsGame): string; onOpen(id: string): void; label: string }) {
  return <ul className="sc-covers" aria-label={label}>
    {games.map(game => <li key={game.id}>
      <button onClick={() => onOpen(game.id)} title={game.title} aria-label={game.title + ', ' + note(game)}>
        <Cover src={game.cover} title={game.title} />
        <small aria-hidden>{note(game)}</small>
      </button>
    </li>)}
  </ul>
}

function GameList({ rows, onOpen }: { rows: Array<{ game: StatsGame; seconds: number }>; onOpen(id: string): void }) {
  return <ul className="stats-game-list">
    {rows.map(({ game, seconds }) => <li key={game.id}>
      <button onClick={() => onOpen(game.id)} title={t('stats.openTitle', { title: game.title })}>{game.title}</button>
      <small>{formatTotal(seconds)}</small>
    </li>)}
  </ul>
}

function TopTable({ data, onOpen }: { data: StatsSummary; onOpen: (gameId: string) => void }) {
  const [key, setKey] = useState<TopSortKey>('seconds')
  const [direction, setDirection] = useState<SortDirection>('desc')
  const rows = useMemo(() => sortTop(data.top, key, direction), [data.top, key, direction])
  const sortBy = (next: TopSortKey) => {
    if (next === key) setDirection(direction === 'asc' ? 'desc' : 'asc')
    else { setKey(next); setDirection(defaultDirection(next)) }
  }
  const header = (next: TopSortKey, label: string, className: string) => {
    const active = key === next
    return <div className={'top-head ' + className} role="columnheader" aria-sort={active ? (direction === 'asc' ? 'ascending' : 'descending') : 'none'}>
      <button onClick={() => sortBy(next)} title={t('stats.sortBy', { label: label.toLowerCase() })}>{label}{active && (direction === 'asc' ? <ArrowUp size={12} /> : <ArrowDown size={12} />)}</button>
    </div>
  }
  const biggest = Math.max(...rows.map(row => row.percent), 0)
  return <div className="top-table" role="table" aria-label={t('stats.topPlayTime')}>
    <div className="top-row top-header" role="row">
      {header('title', t('stats.colGame'), 'top-game')}
      {header('seconds', t('stats.colTimePlayed'), 'top-time')}
      {header('seconds', t('stats.colPercent'), 'top-percent')}
    </div>
    {rows.map(row => <TopRow key={row.gameId} row={row} biggest={biggest} onOpen={onOpen} />)}
    <p className="stats-foot">{t('stats.topFoot', { total: formatTotal(data.playtime.totalSeconds), top: String(data.top.length), games: t('common.games', { count: data.playtime.playedGames }) })}</p>
  </div>
}

function TopRow({ row, biggest, onOpen }: { row: StatsTopGame; biggest: number; onOpen: (gameId: string) => void }) {
  const src = coverSrc(row.cover)
  const fromStore = row.storeSeconds !== undefined && row.storeSeconds > row.trackedSeconds
  return <div className="top-row" role="row">
    <div className="top-game" role="cell">
      <span className="top-cover" style={src ? { backgroundImage: cssUrl(src) } : undefined} aria-hidden />
      <button className="top-title" onClick={() => onOpen(row.gameId)} title={t('stats.openTitle', { title: row.title })}><strong>{row.title}</strong><small>{row.store}</small></button>
    </div>
    <div className="top-time" role="cell" title={playtimeBreakdown(row, formatTotal)}>
      {formatTotal(row.seconds)}{fromStore && <small>{row.storeSource ?? t('stats.store')}</small>}
    </div>
    <div className="top-percent" role="cell">
      <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(row.percent, biggest) + '%' }} /></span>
      <span>{formatPercent(row.percent)}</span>
    </div>
  </div>
}

function MonthChart({ sessions }: { sessions: readonly SessionRow[] }) {
  const bars = useMemo(() => lastMonths(sessions, Date.now()), [sessions])
  const top = busiest(bars.map(bar => bar.seconds))
  if (top < 0) return <Quiet>{t('stats.noSessionsMonths')}</Quiet>
  const most = bars[top].seconds
  return <ul className="month-chart" aria-label={t('stats.last12Months')}>
    {bars.map((bar, i) => {
      const label = t('stats.monthBar', { month: monthName(bar.year, bar.month), time: formatTotal(bar.seconds) })
      return <li key={bar.year + '-' + bar.month} tabIndex={0} aria-label={label} title={label} className={i === top ? 'busiest' : ''}>
        <span className="mc-tip" aria-hidden>{formatTotal(bar.seconds)}</span>
        <span className="mc-track" aria-hidden><span className="mc-fill" style={{ height: barWidth(bar.seconds, most) + '%' }} /></span>
        <span className="mc-label" aria-hidden>{monthName(bar.year, bar.month, 'short')}</span>
      </li>
    })}
  </ul>
}

function GroupRows({ rows, label, withAverage, icon }: { rows: readonly StatsGroup[]; label(name: string): string; withAverage: boolean; icon?: boolean }) {
  const most = Math.max(...rows.map(row => row.games), 0)
  return <div className={'sg-table' + (withAverage ? '' : ' no-average')} role="table">
    <div className="sg-row sg-head" role="row">
      <span role="columnheader">{icon ? t('stats.colStudio') : t('stats.colGenre')}</span>
      <span role="columnheader" className="sg-games">{t('stats.colGames')}</span>
      {withAverage && <span role="columnheader" className="sg-average">{t('stats.colAverage')}</span>}
    </div>
    {rows.map(row => <div className="sg-row" role="row" key={row.name}>
      <span role="cell" className="sg-name">
        {icon && <span className="sg-initials" aria-hidden>{initials(row.name)}</span>}
        <span className="sg-text" title={label(row.name)}>{label(row.name)}</span>
        <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(row.games, most) + '%' }} /></span>
      </span>
      <span role="cell" className="sg-games">{formatNumber(row.games)}</span>
      {withAverage && <span role="cell" className="sg-average">{row.average !== undefined ? <><Star size={12} aria-hidden />{formatRating(row.average)}</> : '–'}</span>}
    </div>)}
  </div>
}

function Calendar({ sessions, games, year, pick, onYear, onPick, onOpen }: { sessions: readonly SessionRow[]; games: readonly StatsGame[]; year: number; pick: string | null; onYear(year: number): void; onPick(prefix: string | null): void; onOpen(id: string): void }) {
  const years = useMemo(() => calendarYears(sessions), [sessions])
  const totals = useMemo(() => dayTotals(sessions, year), [sessions, year])
  const most = Math.max(0, ...totals.values())
  const grid = useRef<HTMLDivElement>(null)
  const pad = (n: number) => String(n).padStart(2, '0')
  const played = useMemo(() => pick ? playedIn(sessions, pick) : [], [sessions, pick])
  const first = [...totals.keys()].sort()[0]
  const focusKey = pick && pick.length === 10 && totals.has(pick) ? pick : first
  const move = (event: React.KeyboardEvent) => {
    const keys = [...(grid.current?.querySelectorAll<HTMLButtonElement>('button.cal-day') ?? [])]
    const at = keys.indexOf(document.activeElement as HTMLButtonElement)
    if (at < 0) return
    const forward = isRtl() ? 'ArrowLeft' : 'ArrowRight', back = isRtl() ? 'ArrowRight' : 'ArrowLeft'
    const next = event.key === forward ? at + 1 : event.key === back ? at - 1 : event.key === 'Home' ? 0 : event.key === 'End' ? keys.length - 1 : -2
    if (next === -2) return
    event.preventDefault()
    keys[Math.max(0, Math.min(keys.length - 1, next))]?.focus()
  }
  const dayText = (key: string) => formatDay(key)
  return <>
    <div className="cal-controls">
      <label className="cal-year">{t('stats.calendarYear')}
        <select value={year} onChange={event => { onYear(Number(event.target.value)); onPick(null) }}>
          {years.map(item => <option key={item} value={item}>{item}</option>)}
        </select>
      </label>
      <span className="cal-legend" aria-hidden>{t('stats.less')}{[0, 1, 2, 3, 4].map(level => <i key={level} className={'cal-shade s' + level} />)}{t('stats.more')}</span>
    </div>
    <div className="cal-grid" ref={grid} role="group" aria-label={t('stats.calendarGrid', { year: String(year) })} onKeyDown={move}>
      {Array.from({ length: 12 }, (_, month) => {
        const prefix = year + '-' + pad(month + 1)
        const monthSeconds = [...totals].filter(([key]) => key.startsWith(prefix)).reduce((sum, [, s]) => sum + s, 0)
        const length = daysInMonth(year, month)
        return <div className="cal-row" key={month}>
          <button className={'cal-month' + (pick === prefix ? ' picked' : '')} disabled={!monthSeconds} aria-pressed={pick === prefix} aria-label={t('stats.monthBar', { month: monthName(year, month), time: formatTotal(monthSeconds) })} onClick={() => onPick(pick === prefix ? null : prefix)}>{monthName(year, month, 'short')}</button>
          {Array.from({ length: 31 }, (_, d) => {
            if (d >= length) return <span key={d} className="cal-cell none" aria-hidden />
            const key = prefix + '-' + pad(d + 1)
            const seconds = totals.get(key) ?? 0
            if (!seconds) return <span key={d} className="cal-cell cal-shade s0" aria-hidden />
            return <button key={d} className={'cal-cell cal-day cal-shade s' + shade(seconds, most) + (pick === key ? ' picked' : '')} tabIndex={key === focusKey ? 0 : -1} aria-pressed={pick === key} aria-label={t('stats.dayBar', { date: dayText(key), time: formatTotal(seconds) })} title={dayText(key) + ': ' + formatTotal(seconds)} onClick={() => onPick(pick === key ? null : key)} />
          })}
        </div>
      })}
    </div>
    <p className="stats-foot">{t('stats.calendarNote')}</p>
    {pick && played.length > 0 && <div className="stats-picked">
      <div className="stats-picked-head"><h3>{pick.length === 10 ? t('stats.playedOn', { date: dayText(pick) }) : t('stats.playedInMonth', { month: monthName(Number(pick.slice(0, 4)), Number(pick.slice(5, 7)) - 1) })}</h3>
        <button className="icon-button" onClick={() => onPick(null)} aria-label={t('stats.closeList')} title={t('stats.closeList')}><X size={16} /></button></div>
      <GameList rows={played.filter(item => games[item.index]).map(item => ({ game: games[item.index], seconds: item.seconds }))} onOpen={onOpen} />
    </div>}
  </>
}

interface MapData { width: number; height: number; countries: Record<string, string>; land: string }
let mapData: MapData | null = null

/** The world, countries shaded by how many of your games their developers made. Only for the mouse and the eye:
 * the list beside it holds the same figures for the keyboard and screen readers. */
function WorldMap({ rows, pick, hot, onPick, onHot }: { rows: readonly StatsCountry[]; pick: number | null; hot: number | null; onPick(code: number | null): void; onHot(code: number | null): void }) {
  const [map, setMap] = useState(mapData)
  useEffect(() => {
    if (map) return
    let current = true
    import('../shared/world-map.json').then(loaded => { mapData = loaded.default as MapData; if (current) setMap(mapData) }).catch(() => undefined)
    return () => { current = false }
  }, [map])
  const counts = new Map(rows.map(row => [row.code, row.games]))
  const most = rows[0]?.games ?? 0
  const label = (code: number) => t('stats.countryBar', { country: countryName(code) ?? '', count: counts.get(code) ?? 0 })
  return <div className="wm-map">
    {map ? <svg viewBox={`0 0 ${map.width} ${map.height}`} role="img" aria-label={t('stats.worldMap')}>
      <path className="wm-land" d={map.land} />
      {Object.entries(map.countries).map(([key, d]) => {
        const code = Number(key), games = counts.get(code) ?? 0
        if (!games) return <path key={key} className="wm-land" d={d} />
        return <path key={key} d={d} className={'wm-country' + (pick === code ? ' picked' : '') + (hot === code ? ' hot' : '')} style={{ '--share': mapShare(games, most) } as CSSProperties}
          onClick={() => onPick(pick === code ? null : code)} onMouseEnter={() => onHot(code)} onMouseLeave={() => onHot(null)}><title>{label(code)}</title></path>
      })}
    </svg> : <div className="wm-wait" />}
    <div className="wm-under" aria-hidden>
      <span className="wm-legend"><span>{formatNumber(1)}</span><i /><span>{formatNumber(most)}</span></span>
      <span className="wm-caption">{hot !== null && counts.has(hot) ? label(hot) : ''}</span>
    </div>
  </div>
}

export function StatsView({ onClose, onOpenGame, say }: { onClose(): void; onOpenGame(gameId: string): void; say(message: string): void }) {
  const [remembered] = useState(() => memory.returning ? memory : (memory = fresh()))
  const [includeHidden, setIncludeHidden] = useState(storedHidden)
  const [data, setData] = useState<StatsSummary | null>(null)
  const [details, setDetails] = useState<StatsDetails | null>(null)
  const [open, setOpen] = useState<Record<string, boolean>>(remembered.open)
  const [rating, setRating] = useState<number | null>(remembered.rating)
  const [studios, setStudios] = useState(remembered.studios)
  const [year, setYear] = useState<number | null>(remembered.year)
  const [pick, setPick] = useState<string | null>(remembered.pick)
  const [country, setCountry] = useState<number | null>(remembered.country)
  const [hot, setHot] = useState<number | null>(null)
  const [fetching, setFetching] = useState<IgdbBulkProgress | null>(null)
  const [reloads, setReloads] = useState(0)
  const { keys, openTab } = useKeysUi()
  const body = useRef<HTMLDivElement>(null)
  const restored = useRef(false)
  const wasFetching = useRef(false)
  const sayRef = useRef(say)
  sayRef.current = say

  useEffect(() => {
    let current = true
    const fail = (error: unknown) => { if (current) sayRef.current(error instanceof Error ? error.message : t('stats.readFailed')) }
    const load = () => {
      window.lobby.stats.summary(includeHidden).then(next => { if (current) setData(next) }).catch(fail)
      window.lobby.stats.details(includeHidden).then(next => { if (current) setDetails(next) }).catch(fail)
    }
    load()
    const off = window.lobby.library.onChanged(load)
    return () => { current = false; off() }
  }, [includeHidden, reloads])

  useEffect(() => {
    const seen = (next: IgdbBulkProgress) => {
      setFetching(next)
      if (wasFetching.current && !next.running) {
        setReloads(n => n + 1)
        if (next.message) sayRef.current(next.message)
      }
      wasFetching.current = next.running
    }
    const off = window.lobby.igdb.onProgress(seen)
    window.lobby.igdb.progress().then(next => { if (next.running) seen(next) }).catch(() => undefined)
    return off
  }, [])

  useEffect(() => { Object.assign(memory, { open, rating, studios, year, pick, country }) }, [open, rating, studios, year, pick, country])
  useLayoutEffect(() => {
    if (restored.current || !data || !details || !body.current) return
    restored.current = true
    memory.returning = false
    body.current.scrollTop = memory.scroll
  }, [data, details])

  const toggleHidden = (value: boolean) => {
    setIncludeHidden(value)
    try { window.localStorage.setItem(HIDDEN_KEY, value ? '1' : '0') } catch { /* kept for this session only */ }
  }
  const openGame = (id: string) => {
    memory.returning = true
    memory.scroll = body.current?.scrollTop ?? memory.scroll
    onOpenGame(id)
  }
  const flip = (key: string) => setOpen(value => ({ ...value, [key]: !value[key] }))
  const jump = (id: SectionId) => {
    const target = document.getElementById('stats-' + id)
    target?.scrollIntoView({ block: 'start', behavior: reducedMotion() ? 'auto' : 'smooth' })
    document.getElementById('stats-h-' + id)?.focus({ preventScroll: true })
  }

  const games = details?.games ?? []
  const sessions = details?.sessions ?? []
  const calYears = useMemo(() => calendarYears(sessions), [sessions])
  const calYear = year !== null && calYears.includes(year) ? year : calYears[0]
  const taste = useMemo(() => details && data ? tasteByYear(details.games, details.sessions, data.finished) : [], [details, data])

  const seriesRows = useMemo(() => !details ? [] : (open.series ? details.series : details.series.slice(0, SERIES)).map(row => ({ row, games: seriesGames(details.games, row.name).slice(0, 6) })), [details, open.series])

  if (!data) return <Shell onClose={onClose} includeHidden={includeHidden} onHidden={toggleHidden} body={body}><div className="stats-loading" role="status">{t('stats.loadingStats')}</div></Shell>
  if (data.counts.all === 0) return <Shell onClose={onClose} includeHidden={includeHidden} onHidden={toggleHidden} body={body}><Empty title={t('stats.noGamesTitle')} text={!includeHidden && data.counts.hidden ? t('stats.allHidden') : t('stats.scanFirst')} /></Shell>

  const { counts, playtime, installSize, completion, library } = data
  const hint = storeHint(data.storeSources)
  const waiting = !details && <div className="stats-loading" role="status">{t('stats.loadingDetails')}</div>
  const sections: SectionId[] = ['play', 'ratings', ...(data.top.length ? ['most' as const] : []), 'genres', 'taste', 'studios', 'platforms', 'series', 'countries', 'decades', 'finished', ...(calYears.length ? ['calendar' as const] : []), 'library']

  const ratingsBody = () => {
    if (!details) return waiting
    const { counts: bars, rated, average } = details.ratings
    if (!rated) return <Quiet>{t('stats.rateToSee')}</Quiet>
    const most = Math.max(...bars)
    const best = highestRated(games)
    const showBest = open.best ? best : best.slice(0, COVERS)
    const picked = rating !== null ? gamesRated(games, ratingStep(rating)) : []
    return <div className="sr-layout">
      <div>
        <div className="sr-figures">
          <div><span className="stat-label">{t('stats.averageRating')}</span><strong className="sr-average"><Star size={20} aria-hidden />{formatRating(average)}</strong></div>
          <div><span className="stat-label">{t('stats.ratedGames')}</span><strong>{formatNumber(rated)}</strong></div>
        </div>
        <div className="histogram" role="group" aria-label={t('stats.histogram')}>
          {bars.map((count, i) => <button key={i} className={rating === i ? 'picked' : ''} disabled={!count} aria-pressed={rating === i} aria-label={t('stats.ratingBar', { stars: formatRating(ratingStep(i)), count })} onClick={() => setRating(rating === i ? null : i)}>
            <span className="hg-count" aria-hidden>{count ? formatNumber(count) : ''}</span>
            <span className="hg-track" aria-hidden><span className="hg-fill" style={{ height: barWidth(count, most) + '%' }} /></span>
            <span className="hg-label" aria-hidden>{formatRating(ratingStep(i))}</span>
          </button>)}
        </div>
        {rating !== null && picked.length > 0 && <div className="stats-picked">
          <div className="stats-picked-head"><h3>{t('stats.gamesRatedAs', { stars: formatRating(ratingStep(rating)) })}</h3>
            <button className="icon-button" onClick={() => setRating(null)} aria-label={t('stats.closeList')} title={t('stats.closeList')}><X size={16} /></button></div>
          <GameList rows={picked.map(game => ({ game, seconds: game.seconds }))} onOpen={openGame} />
        </div>}
      </div>
      <div>
        <div className="stats-sub-head"><h3>{t('stats.highestRated')}</h3>{best.length > COVERS && <ShowAll open={!!open.best} count={best.length} onToggle={() => flip('best')} />}</div>
        <Covers games={showBest} label={t('stats.highestRated')} note={game => stars(game.rating ?? 0)} onOpen={openGame} />
      </div>
    </div>
  }

  const mostBody = () => {
    if (open.most) return <TopTable data={data} onOpen={openGame} />
    const five = data.top.slice(0, 5)
    const most = five[0]?.seconds ?? 0
    return <ol className="mp-list">
      {five.map(row => <li key={row.gameId}>
        <button onClick={() => openGame(row.gameId)} title={t('stats.openTitle', { title: row.title })}>
          <Cover src={row.cover} title={row.title} />
          <span className="mp-text"><strong>{row.title}</strong>
            <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(row.seconds, most) + '%' }} /></span></span>
          <span className="mp-time">{formatTotal(row.seconds)}</span>
        </button>
      </li>)}
    </ol>
  }

  const genresBody = () => {
    if (!details) return waiting
    if (!details.genres.length) return <Quiet>{t('stats.noGenres')}</Quiet>
    const rows = open.genres ? details.genres : details.genres.slice(0, FEW)
    return <>
      <GroupRows rows={rows} label={genreLabel} withAverage={details.genres.some(row => row.rated > 0)} />
      <p className="stats-foot">{t('stats.genresNote', { known: formatNumber(details.withGenres), total: formatNumber(games.length) })}</p>
    </>
  }

  const tasteBody = () => {
    if (!details) return waiting
    if (!taste.length) return <Quiet>{t('stats.noTaste')}</Quiet>
    const rows = open.taste ? taste : taste.slice(0, 4)
    return <>
      <ul className="taste-list">
        {rows.map(item => <li key={item.year}>
          <div className="taste-head"><strong>{item.year}</strong><small>{t('stats.datedGames', { count: item.games })}</small></div>
          {item.top.map(genre => <div className="taste-row" key={genre.name}>
            <span className="taste-name" title={genreLabel(genre.name)}>{genreLabel(genre.name)}</span>
            <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(genre.count, item.games) + '%' }} /></span>
            <span className="taste-count">{formatNumber(genre.count)}/{formatNumber(item.games)}</span>
          </div>)}
        </li>)}
      </ul>
      <p className="stats-foot">{t('stats.tasteNote')}</p>
    </>
  }

  const studiosBody = () => {
    if (!details) return waiting
    const list = studios === 'developers' ? details.developers : details.publishers
    const known = studios === 'developers' ? details.withDevelopers : details.withPublishers
    return <>
      <div className="stats-switch" role="group" aria-label={t('stats.secStudios')}>
        <button aria-pressed={studios === 'developers'} onClick={() => setStudios('developers')}>{t('stats.developers')}</button>
        <button aria-pressed={studios === 'publishers'} onClick={() => setStudios('publishers')}>{t('stats.publishers')}</button>
      </div>
      {list.length ? <>
        <GroupRows rows={open.studios ? list : list.slice(0, FEW)} label={name => name} withAverage={list.some(row => row.rated > 0)} icon />
        <p className="stats-foot">{t(studios === 'developers' ? 'stats.studiosNoteDev' : 'stats.studiosNotePub', { known: formatNumber(known), total: formatNumber(games.length) })}</p>
      </> : <Quiet>{t('stats.noStudios')}</Quiet>}
    </>
  }

  const platformsBody = () => {
    if (!details) return waiting
    return <>
      {details.platforms.length > 0 && <ul className="pf-cards">
        {details.platforms.map(item => <li key={item.name}><span className="pf-name">{item.name}</span><strong>{formatNumber(item.games)}</strong><small>{t('stats.gamesWord', { count: item.games })}</small></li>)}
      </ul>}
      {details.platformUnknown > 0 && <p className="stats-foot">{t('stats.platformUnknown', { count: details.platformUnknown })}</p>}
      <p className="stats-foot">{t('stats.platformsNote')}</p>
    </>
  }

  const fetchDetails = async () => {
    try { wasFetching.current = true; await window.lobby.igdb.fetchAll() }
    catch (error) { wasFetching.current = false; say(error instanceof Error ? error.message : t('settings.igdbStartFailed')) }
  }
  const igdbLine = () => {
    if (!details) return null
    if (keys && !keys.igdb.configured) return <div className="stats-igdb"><Quiet>{t('stats.needsIgdb')}</Quiet><button className="secondary-button" onClick={openTab}>{t('settings.manageApiKeys')}</button></div>
    const running = !!fetching?.running
    if (!details.olderDetails && !running) return null
    return <div className="stats-igdb">
      <Quiet>{running && fetching ? <span role="status">{t('settings.igdbFetching', { done: fetching.done, total: fetching.total })}</span> : t('stats.olderDetails', { count: details.olderDetails })}</Quiet>
      {running ? <button className="secondary-button" onClick={() => void window.lobby.igdb.cancelFetchAll()}>{t('common.cancel')}</button>
        : <button className="secondary-button" onClick={() => void fetchDetails()}>{t('stats.fetchDetails')}</button>}
    </div>
  }

  const seriesBody = () => {
    if (!details) return waiting
    const list = details.series
    return <>
      {igdbLine()}
      {list.length ? <>
        <div className="se-list">
          {seriesRows.map(({ row, games: shown }) => <div className="se-item" key={row.name}>
            <div className="stats-sub-head"><h3>{row.name}</h3>
              <small>{[t('common.games', { count: row.games }), row.average !== undefined ? stars(row.average) : ''].filter(Boolean).join(' · ')}</small></div>
            <Covers games={shown} label={row.name} note={game => game.rating !== undefined ? stars(game.rating) : String(game.year ?? '')} onOpen={openGame} />
          </div>)}
        </div>
        <p className="stats-foot">{t('stats.seriesNote', { known: formatNumber(details.withSeries), total: formatNumber(games.length) })}</p>
      </> : (keys?.igdb.configured ?? true) && <Quiet>{t('stats.noSeries')}</Quiet>}
    </>
  }

  const countryRows = details ? details.countries.filter(row => countryName(row.code) !== undefined) : []
  const countriesBody = () => {
    if (!details) return waiting
    if (!countryRows.length) return <>{igdbLine()}{(keys?.igdb.configured ?? true) && <Quiet>{t('stats.noCountries')}</Quiet>}</>
    const most = countryRows[0].games
    const picked = country !== null ? countryGames(games, country) : []
    const name = (code: number) => countryName(code) ?? ''
    return <>
      <div className="wm-layout">
        <WorldMap rows={countryRows} pick={country} hot={hot} onPick={setCountry} onHot={setHot} />
        <div>
          <ul className="wm-list" aria-label={t('stats.secCountries')}>
            {(open.countries ? countryRows : countryRows.slice(0, COUNTRIES)).map(row => <li key={row.code}>
              <button className={'wm-row' + (country === row.code ? ' picked' : '')} aria-pressed={country === row.code} onClick={() => setCountry(country === row.code ? null : row.code)}
                onMouseEnter={() => setHot(row.code)} onMouseLeave={() => setHot(null)} onFocus={() => setHot(row.code)} onBlur={() => setHot(null)}>
                <span className="stat-bar-name" title={name(row.code)}>{name(row.code)}</span>
                <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(row.games, most) + '%' }} /></span>
                <span className="stat-bar-count">{t('common.games', { count: row.games })}</span>
              </button>
            </li>)}
          </ul>
          {countryRows.length > COUNTRIES && <ShowAll open={!!open.countries} count={countryRows.length} onToggle={() => flip('countries')} />}
        </div>
      </div>
      {country !== null && picked.length > 0 && <div className="stats-picked">
        <div className="stats-picked-head"><h3>{t('stats.gamesFrom', { country: name(country) })}</h3>
          <button className="icon-button" onClick={() => setCountry(null)} aria-label={t('stats.closeList')} title={t('stats.closeList')}><X size={16} /></button></div>
        <GameList rows={picked.map(game => ({ game, seconds: game.seconds }))} onOpen={openGame} />
      </div>}
      <p className="stats-foot">{t('stats.countriesNote', { known: formatNumber(details.withCountries), total: formatNumber(games.length) })}</p>
    </>
  }

  const decadesBody = () => {
    if (!details) return waiting
    if (!details.decades.length) return <Quiet>{t('stats.noDecades')}</Quiet>
    return <div className="dc-list">
      {details.decades.map(item => {
        const key = 'decade' + item.decade
        const list = decadeGames(games, item.decade)
        return <div className="dc-item" key={item.decade}>
          <div className="stats-sub-head"><h3>{t('stats.decade', { decade: String(item.decade) })}</h3>
            <small>{[item.average !== undefined ? stars(item.average) : '', t('stats.ratedCount', { count: item.rated }), t('common.games', { count: item.games })].filter(Boolean).join(' · ')}</small>
            {list.length > COVERS && <ShowAll open={!!open[key]} count={list.length} onToggle={() => flip(key)} />}</div>
          <Covers games={open[key] ? list : list.slice(0, COVERS)} label={t('stats.decade', { decade: String(item.decade) })} note={game => game.rating !== undefined ? stars(game.rating) : String(game.year ?? '')} onOpen={openGame} />
        </div>
      })}
    </div>
  }

  const finishedBody = () => {
    const years = byYear(data.finished)
    const mostYear = Math.max(...years.map(item => item.games.length), 0)
    const twice = finishedMoreThanOnce(games)
    return <>
      <div className="bk-years">
        <h3>{t('stats.completedPerYear')}</h3>
        {years.length === 0 && <Quiet>{t('stats.nothingYet')}</Quiet>}
        {years.map((item, index) => { const key = 'year' + item.year, shown = open[key] ?? index === 0; return <details className="bk-year" key={item.year} open={shown} onToggle={event => { const now = event.currentTarget.open; if (now !== shown) setOpen(value => ({ ...value, [key]: now })) }}>
          <summary>{item.year || t('game.unknownDate')}<span>{t('stats.completions', { count: item.games.length })}</span></summary>
          <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(item.games.length, mostYear) + '%' }} /></span>
          <ul>{item.games.map(game => <li key={game.id}><button onClick={() => openGame(game.gameId)} title={t('stats.openTitle', { title: game.title })}>{game.title}</button><small>{[game.full ? '100%' : '', game.finishSeconds !== null ? formatTotal(game.finishSeconds) : '', game.date ? formatDay(game.date) : ''].filter(Boolean).join(' · ')}</small></li>)}</ul>
        </details> })}
      </div>
      {twice.length > 0 && <div className="stats-block">
        <div className="stats-sub-head"><h3>{t('stats.finishedTwice')}</h3></div>
        <Covers games={twice} label={t('stats.finishedTwice')} note={game => t('stats.timesFinished', { count: game.finished })} onOpen={openGame} />
      </div>}
    </>
  }

  const libraryBody = () => {
    const total = completion.played + completion.notPlayed
    const most = Math.max(...library.map(entry => entry.count), 0)
    return <>
      <div className="stat-tiles">
        <Tile label={t('stats.allGames')} value={formatNumber(counts.all)} />
        <Tile label={t('game.installed')} value={formatNumber(counts.installed)} />
        <Tile label={t('stats.notInstalled')} value={formatNumber(counts.notInstalled)} />
        <Tile label={t('stats.hidden')} value={formatNumber(counts.hidden)} note={includeHidden ? t('stats.countedInFigures') : t('stats.notCountedInFigures')} />
        <Tile label={t('stats.favorites')} value={formatNumber(counts.favorite)} />
        <Tile label={t('stats.totalInstallSize')} value={installSize.known ? formatBytes(installSize.bytes) : '–'} note={installSize.unknown ? t(installSize.known ? 'stats.unknownSizeNotCounted' : 'stats.unknownSize', { count: installSize.unknown }) : installSize.partial ? t('stats.lowerBounds') : undefined} title={t('stats.installTitle')} />
      </div>
      <div className="stats-block">
        <div className="stat-bars" role="list">
          <BarRow name={t('stats.played')} count={t('common.games', { count: completion.played })} percent={total ? completion.played / total * 100 : 0} width={barWidth(completion.played, total)} />
          <BarRow name={t('stats.notPlayed')} count={t('common.games', { count: completion.notPlayed })} percent={total ? completion.notPlayed / total * 100 : 0} width={barWidth(completion.notPlayed, total)} />
        </div>
        <p className="stats-foot">{t('stats.completionFoot')}</p>
      </div>
      <div className="stats-block">
        <h3>{t('stats.storesTitle')}</h3>
        <div className="stat-bars" role="list">
          {library.map(entry => <BarRow key={entry.name} name={entry.name} count={t('common.games', { count: entry.count })} percent={entry.percent} width={barWidth(entry.count, most)} />)}
        </div>
        <p className="stats-foot">{t('stats.libraryFoot', { games: t('common.games', { count: counts.all }) })}</p>
      </div>
    </>
  }

  return <Shell onClose={onClose} includeHidden={includeHidden} onHidden={toggleHidden} body={body}>
    <p className="stats-lead">{t('stats.yourGames', { games: details ? t('common.games', { count: games.length }) : '…' })}</p>
    <nav className="stats-nav" aria-label={t('stats.sections')}>
      {sections.map(id => <button key={id} onClick={() => jump(id)}>{navNames[id]()}</button>)}
    </nav>
    <div className="stats-grid">
      <Section id="play" title={t('stats.secPlayTime')}>
        <div className="sp-figures">
          <div className="sp-total"><span className="stat-label">{t('stats.totalPlayTime')}</span><strong>{formatTotal(playtime.totalSeconds)}</strong>{hint && <small>{hint}</small>}</div>
          <div><span className="stat-label">{t('stats.gamesPlayed')}</span><strong>{formatNumber(playtime.playedGames)}</strong></div>
          <div title={t('stats.averageTitle')}><span className="stat-label">{t('stats.averagePlayTime')}</span><strong>{playtime.playedGames ? formatTotal(playtime.averageSeconds) : '–'}</strong><small>{t('stats.perGame', { count: formatNumber(playtime.playedGames) })}</small></div>
        </div>
        <div className="stats-sub-head"><h3>{t('stats.last12Months')}</h3></div>
        {details ? <MonthChart sessions={sessions} /> : waiting}
        <p className="stats-foot">{t('stats.monthsNote')}</p>
        {hint && playtime.storeSeconds > 0 && <p className="stats-foot">{t('stats.storeFoot', { hint, time: formatTotal(playtime.storeSeconds) })}</p>}
      </Section>
      <Section id="ratings" title={t('stats.secRatings')}>{ratingsBody()}</Section>
      {data.top.length > 0 && <Section id="most" title={t('stats.secMostPlayed')} action={data.top.length > 5 && <ShowAll open={!!open.most} count={data.top.length} onToggle={() => flip('most')} />}>{mostBody()}</Section>}
      <Section id="genres" half title={t('stats.secGenres')} action={details && details.genres.length > FEW && <ShowAll open={!!open.genres} count={details.genres.length} onToggle={() => flip('genres')} />}>{genresBody()}</Section>
      <Section id="taste" half title={t('stats.secTaste')} action={taste.length > 4 && <ShowAll open={!!open.taste} count={taste.length} onToggle={() => flip('taste')} />}>{tasteBody()}</Section>
      <Section id="studios" half title={t('stats.secStudios')} action={details && (studios === 'developers' ? details.developers : details.publishers).length > FEW && <ShowAll open={!!open.studios} count={(studios === 'developers' ? details.developers : details.publishers).length} onToggle={() => flip('studios')} />}>{studiosBody()}</Section>
      <Section id="platforms" half title={t('stats.secPlatforms')}>{platformsBody()}</Section>
      <Section id="series" title={t('stats.secSeries')} action={details && details.series.length > SERIES && <ShowAll open={!!open.series} count={details.series.length} onToggle={() => flip('series')} />}>{seriesBody()}</Section>
      <Section id="countries" title={t('stats.secCountries')}>{countriesBody()}</Section>
      <Section id="decades" title={t('stats.secDecades')}>{decadesBody()}</Section>
      <Section id="finished" title={t('stats.secFinished')}>{finishedBody()}</Section>
      {calYear !== undefined && details && <Section id="calendar" title={t('stats.secCalendar')}>
        <Calendar sessions={sessions} games={games} year={calYear} pick={pick} onYear={setYear} onPick={setPick} onOpen={openGame} />
      </Section>}
      <Section id="library" title={t('stats.secLibrary')}>{libraryBody()}</Section>
    </div>
  </Shell>
}

function Shell({ onClose, includeHidden, onHidden, body, children }: { onClose(): void; includeHidden: boolean; onHidden(value: boolean): void; body: React.RefObject<HTMLDivElement | null>; children: ReactNode }) {
  return <div className="settings-view stats-view">
    <header className="settings-head" data-tauri-drag-region="deep">
      <button className="back-button" onClick={onClose} aria-label={t('stats.backToLibrary')} title={t('stats.backEsc')}><ArrowLeft size={16} /></button>
      <span className="meta-spacer" />
      <label className="stats-toggle" title={t('stats.includeHiddenTitle')}><input type="checkbox" checked={includeHidden} onChange={event => onHidden(event.target.checked)} />{t('stats.includeHidden')}</label>
    </header>
    <div className="stats-body stats-page" ref={body} onScroll={event => { memory.scroll = event.currentTarget.scrollTop }}>
      <h1>{t('stats.statistics')}</h1>
      {children}
    </div>
  </div>
}
