// The Statistics view.

import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowDown, ArrowLeft, ArrowUp, Gamepad2 } from 'lucide-react'
import type { StatsSummary, StatsTopGame } from '../shared/types'
import { formatBytes } from '../shared/storage'
import { barWidth, defaultDirection, formatPercent, playtimeBreakdown, sortTop, storeHint, type SortDirection, type TopSortKey } from '../shared/stats'
import { byYear } from '../shared/backlog'
import { formatDay } from './game-notes'
import './backlog.css'
import { coverSrc, cssUrl } from './cover'
import { formatTotal } from './format'
import { formatNumber, t } from '../shared/i18n'

type Tab = 'Overview' | 'Completion' | 'Top playtime' | 'Library'
const tabs: Tab[] = ['Overview', 'Completion', 'Top playtime', 'Library'] // i18n-same
const tabNames: Record<Tab, string> = {
  get Overview() { return t('stats.tabOverview') },
  get Completion() { return t('stats.tabCompletion') },
  get 'Top playtime'() { return t('stats.tabTopPlaytime') }, // i18n-same
  get Library() { return t('stats.tabLibrary') }
}
const HIDDEN_KEY = 'gameLobby.statsIncludeHidden'

function storedHidden(): boolean {
  try { return window.localStorage.getItem(HIDDEN_KEY) === '1' } catch { return false }
}

function Tile({ label, value, note, title, lead }: { label: string; value: string; note?: string; title?: string; lead?: boolean }) {
  return <div className={'stat-tile' + (lead ? ' lead' : '')} title={title}><div className="stat-label">{label}</div><div className="stat-value">{value}</div>{note && <div className="stat-note">{note}</div>}</div>
}

function Empty({ title, text }: { title: string; text: string }) {
  return <div className="stats-empty"><Gamepad2 size={28} /><h3>{title}</h3><p>{text}</p></div>
}

function BarRow({ name, count, percent, width }: { name: string; count: string; percent: number; width: number }) {
  return <div className="stat-bar-row" role="listitem">
    <span className="stat-bar-name" title={name}>{name}</span>
    <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: width + '%' }} /></span>
    <span className="stat-bar-count">{count}</span>
    <span className="stat-bar-percent">{formatPercent(percent)}</span>
  </div>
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
  if (!data.top.length) return <Empty title={t('stats.noPlayTimeTitle')} text={t('stats.noPlayTimeText')} />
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

export function StatsView({ onClose, onOpenGame, say }: { onClose(): void; onOpenGame(gameId: string): void; say(message: string): void }) {
  const [tab, setTab] = useState<Tab>('Overview') // i18n-same
  const [includeHidden, setIncludeHidden] = useState(storedHidden)
  const [data, setData] = useState<StatsSummary | null>(null)
  const sayRef = useRef(say)
  sayRef.current = say

  useEffect(() => {
    let current = true
    const load = () => window.lobby.stats.summary(includeHidden)
      .then(next => { if (current) setData(next) })
      .catch(error => { if (current) sayRef.current(error instanceof Error ? error.message : t('stats.readFailed')) })
    void load()
    const off = window.lobby.library.onChanged(() => void load())
    return () => { current = false; off() }
  }, [includeHidden])

  const toggleHidden = (value: boolean) => {
    setIncludeHidden(value)
    try { window.localStorage.setItem(HIDDEN_KEY, value ? '1' : '0') } catch {  }
  }
  const moveTab = (event: React.KeyboardEvent, index: number) => {
    const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
    if (!step) return
    event.preventDefault()
    const next = tabs[(index + step + tabs.length) % tabs.length]
    setTab(next)
    document.getElementById('stats-tab-' + next)?.focus()
  }

  const hint = data ? storeHint(data.storeSources) : ''
  const empty = !!data && data.counts.all === 0
  const body = () => {
    if (!data) return <div className="stats-loading" role="status">{t('stats.loadingStats')}</div>
    if (empty) return <Empty title={t('stats.noGamesTitle')} text={!includeHidden && data.counts.hidden ? t('stats.allHidden') : t('stats.scanFirst')} />
    const { counts, playtime, installSize, completion, library } = data
    if (tab === 'Overview') return <>
      <div className="stat-tiles">
        <Tile label={t('stats.allGames')} value={formatNumber(counts.all)} />
        <Tile label={t('game.installed')} value={formatNumber(counts.installed)} />
        <Tile label={t('stats.notInstalled')} value={formatNumber(counts.notInstalled)} />
        <Tile label={t('stats.hidden')} value={formatNumber(counts.hidden)} note={includeHidden ? t('stats.countedInFigures') : t('stats.notCountedInFigures')} />
        <Tile label={t('stats.favorites')} value={formatNumber(counts.favorite)} />
        <Tile label={t('stats.totalPlayTime')} value={formatTotal(playtime.totalSeconds)} note={hint || undefined} lead />
        <Tile label={t('stats.averagePlayTime')} value={playtime.playedGames ? formatTotal(playtime.averageSeconds) : '–'} note={t('stats.perGame', { count: formatNumber(playtime.playedGames) })} title={t('stats.averageTitle')} />
        <Tile label={t('stats.totalInstallSize')} value={installSize.known ? formatBytes(installSize.bytes) : '–'} note={installSize.unknown ? t(installSize.known ? 'stats.unknownSizeNotCounted' : 'stats.unknownSize', { count: installSize.unknown }) : installSize.partial ? t('stats.lowerBounds') : undefined} title={t('stats.installTitle')} />
      </div>
      {hint && playtime.storeSeconds > 0 && <p className="stats-foot">{t('stats.storeFoot', { hint, time: formatTotal(playtime.storeSeconds) })}</p>}
    </>
    if (tab === 'Completion') {
      const total = completion.played + completion.notPlayed
      const years = byYear(data.finished)
      const mostYear = Math.max(...years.map(item => item.games.length), 0)
      return <><div className="stats-card">
        <div className="stat-stack" role="img" aria-label={t('stats.playedNot', { played: String(completion.played), notPlayed: String(completion.notPlayed) })}>
          <span className="stat-bar-fill" style={{ width: barWidth(completion.played, total) + '%' }} />
        </div>
        <div className="stat-bars" role="list">
          <BarRow name={t('stats.played')} count={t('common.games', { count: completion.played })} percent={total ? completion.played / total * 100 : 0} width={barWidth(completion.played, total)} />
          <BarRow name={t('stats.notPlayed')} count={t('common.games', { count: completion.notPlayed })} percent={total ? completion.notPlayed / total * 100 : 0} width={barWidth(completion.notPlayed, total)} />
        </div>
        <p className="stats-foot">{t('stats.completionFoot')}</p>
      </div>
      <div className="stats-card bk-years">
        <h3>{t('stats.completedPerYear')}</h3>
        {years.length === 0 && <p className="stats-foot">{t('stats.nothingYet')}</p>}
        {years.map((item, index) => <details className="bk-year" key={item.year} open={index === 0}>
          <summary>{item.year || t('game.unknownDate')}<span>{t('stats.completions', { count: item.games.length })}</span></summary>
          <span className="stat-bar-track" aria-hidden><span className="stat-bar-fill" style={{ width: barWidth(item.games.length, mostYear) + '%' }} /></span>
          <ul>{item.games.map(game => <li key={game.id}><button onClick={() => onOpenGame(game.gameId)} title={t('stats.openTitle', { title: game.title })}>{game.title}</button><small>{[game.full ? '100%' : '', game.finishSeconds !== null ? formatTotal(game.finishSeconds) : '', game.date ? formatDay(game.date) : ''].filter(Boolean).join(' · ')}</small></li>)}</ul>
        </details>)}
      </div></>
    }
    if (tab === 'Top playtime') return <TopTable data={data} onOpen={onOpenGame} />
    const most = Math.max(...library.map(entry => entry.count), 0)
    return <div className="stats-card">
      <div className="stat-bars" role="list">
        {library.map(entry => <BarRow key={entry.name} name={entry.name} count={t('common.games', { count: entry.count })} percent={entry.percent} width={barWidth(entry.count, most)} />)}
      </div>
      <p className="stats-foot">{t('stats.libraryFoot', { games: t('common.games', { count: counts.all }) })}</p>
    </div>
  }

  return <div className="settings-view stats-view">
    <header className="settings-head" data-tauri-drag-region="deep">
      <button className="back-button" onClick={onClose} aria-label={t('stats.backToLibrary')} title={t('stats.backEsc')}><ArrowLeft size={16} /></button>
      <span className="meta-spacer" />
      <label className="stats-toggle" title={t('stats.includeHiddenTitle')}><input type="checkbox" checked={includeHidden} onChange={event => toggleHidden(event.target.checked)} />{t('stats.includeHidden')}</label>
    </header>
    <div className="stats-body">
      <h1>{t('stats.statistics')}</h1>
      <div className="stats-tabs" role="tablist" aria-label={t('stats.sections')}>
        {tabs.map((name, index) => <button key={name} id={'stats-tab-' + name} role="tab" aria-selected={tab === name} aria-controls="stats-panel" tabIndex={tab === name ? 0 : -1} className={tab === name ? 'active' : ''} onClick={() => setTab(name)} onKeyDown={event => moveTab(event, index)}>{tabNames[name]}</button>)}
      </div>
      <div className="stats-panel" id="stats-panel" role="tabpanel" aria-labelledby={'stats-tab-' + tab} key={tab}>{body()}</div>
    </div>
  </div>
}
