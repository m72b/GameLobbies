// Pure logic behind the game page's Achievements section, the Achievements overview and the unlock
// notices: order, filter, hide spoilers, wording. Rust sends the data already combined
// (definitions, progress, global percentages); this only decides what the page shows. Tested by
// achievements.test.mjs, achievement-dashboard.test.mjs and unlock-notices.test.mjs.
import type { Achievement, AchievementProblem, AchievementProblemKind, AchievementProvider, AchievementSource, AchievementsDashboard, AchievementsView, DashboardGame, DashboardProvider, DashboardUnlock, RetroMatch, RetroStatus, UnlockNotice } from './types'
import { t } from './i18n.ts'

export type ProviderIconKind = 'steam' | 'gog' | 'retroachievements'

export const PROVIDERS: Record<AchievementProvider, { name: string;  idLabel: string;  idHelp: string; icon: ProviderIconKind }> = {
  steam: { name: 'Steam', get idLabel() { return t('stats.steamIdLabel') }, get idHelp() { return t('stats.steamIdHelp') }, icon: 'steam' },
  gog: { name: 'GOG', get idLabel() { return t('stats.gogIdLabel') }, get idHelp() { return t('stats.gogIdHelp') }, icon: 'gog' },
  retroachievements: { name: 'RetroAchievements', get idLabel() { return t('stats.retroIdLabel') }, get idHelp() { return t('stats.retroIdHelp') }, icon: 'retroachievements' }
}
export const providerName = (provider: AchievementProvider) => PROVIDERS[provider]?.name ?? t('stats.theStore')

export const RETRO_SITE_URL = 'https://retroachievements.org'
export const RETRO_KEY_URL = 'https://retroachievements.org/controlpanel.php'
export const RETRO_DOCS_URL = 'https://api-docs.retroachievements.org/getting-started.html'
export const retroGameUrl = (id: number | string) => RETRO_SITE_URL + '/game/' + id

export const providerOrder: AchievementProvider[] = ['steam', 'gog', 'retroachievements']

export const pickProvider = (wanted: AchievementProvider | null, providers: AchievementProvider[]): AchievementProvider | null =>
  wanted && providers.includes(wanted) ? wanted : providers[0] ?? null

export const showProviderSwitch = (providers: AchievementProvider[]) => providers.length > 1

export const HIDDEN_NAME = 'Hidden achievement' // i18n-same
export const HIDDEN_DESCRIPTION = 'Details stay hidden until you unlock it' // i18n-same
export const COLLAPSED_COUNT = 8

export type AchievementFilter = 'all' | 'unlocked' | 'locked'

export function parseSteamAppId(input: string): string | null {
  const text = input.trim()
  if (!text) return null
  let digits: string | null = null
  if (/^\d+$/.test(text)) digits = text
  else {
    const match = /^(?:https?:\/\/)?(?:[\w-]+\.)?(?:steampowered|steamcommunity)\.com\/app\/(\d+)(?:[/?#]|$)/i.exec(text)
    if (match) digits = match[1]
  }
  if (!digits) return null
  const trimmed = digits.replace(/^0+/, '')
  if (!trimmed || trimmed.length > 10) return null
  return trimmed
}

export function parseRetroGameId(input: string): string | null {
  const text = input.trim()
  if (!text) return null
  let digits: string | null = null
  if (/^\d+$/.test(text)) digits = text
  else {
    const match = /^(?:https?:\/\/)?(?:www\.)?retroachievements\.org\/game\/(\d+)(?:[/?#]|$)/i.exec(text)
    if (match) digits = match[1]
  }
  if (!digits) return null
  const trimmed = digits.replace(/^0+/, '')
  if (!trimmed || trimmed.length > 9) return null
  return trimmed
}

export const parseSourceId = (provider: AchievementProvider, input: string) => provider === 'retroachievements' ? parseRetroGameId(input) : parseSteamAppId(input)

export function uniqueById(list: Achievement[]): Achievement[] {
  const index = new Map<string, number>()
  const out: Achievement[] = []
  for (const item of list) {
    const at = index.get(item.id)
    if (at === undefined) { index.set(item.id, out.length); out.push(item) }
    else if (item.unlocked && !out[at].unlocked) out[at] = item
  }
  return out
}

export function orderAchievements(list: Achievement[]): Achievement[] {
  const rows = uniqueById(list).map((item, position) => ({ item, position }))
  rows.sort((a, b) => {
    if (a.item.unlocked !== b.item.unlocked) return a.item.unlocked ? -1 : 1
    if (a.item.unlocked) {
      const diff = (b.item.unlockedAt ?? 0) - (a.item.unlockedAt ?? 0)
      if (diff !== 0) return diff
    }
    return a.position - b.position
  })
  return rows.map(row => row.item)
}

export function filterAchievements(list: Achievement[], filter: AchievementFilter): Achievement[] {
  if (filter === 'unlocked') return list.filter(item => item.unlocked)
  if (filter === 'locked') return list.filter(item => !item.unlocked)
  return list
}

export function visibleAchievements(list: Achievement[], filter: AchievementFilter, expanded: boolean, limit = COLLAPSED_COUNT) {
  const filtered = filterAchievements(orderAchievements(list), filter)
  return { rows: expanded ? filtered : filtered.slice(0, limit), matching: filtered.length }
}

export interface AchievementRow {
  id: string
  masked: boolean
  name: string
  description: string | null
  icon: string | null
  unlocked: boolean
  unlockedAt: number | null
  globalPercent: number | null
  hidden: boolean
  points: number | null
  hardcore: boolean
}

export function toRow(item: Achievement, revealed: boolean): AchievementRow {
  const masked = item.hidden && !item.unlocked && !revealed
  const points = typeof item.points === 'number' && Number.isFinite(item.points) ? item.points : null
  const base = { id: item.id, masked, unlocked: item.unlocked, unlockedAt: item.unlockedAt ?? item.hardcoreAt ?? null, globalPercent: item.globalPercent, hidden: item.hidden, points, hardcore: item.unlocked && !!item.hardcore }
  if (masked) return { ...base, name: t('stats.hiddenName'), description: t('stats.hiddenDescription'), icon: null }
  return { ...base, name: item.name || item.id, description: item.description?.trim() || null, icon: (item.unlocked ? item.icon : item.iconLocked ?? item.icon) || null }
}

export function formatPercent(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return ''
  if (value <= 0) return '0%'
  if (value < 0.1) return '<0.1%'
  const rounded = Math.round(Math.min(100, value) * 10) / 10
  return (Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1)) + '%'
}

export const plural = (count: number, one: string, many: string) => count + ' ' + (count === 1 ? one : many)

export function summaryText(view: Pick<AchievementsView, 'total' | 'unlocked' | 'progress'>): string {
  if (view.progress === 'unknown') return t('stats.achievementsCount', { count: view.total })
  return t('stats.unlockedOf', { unlocked: String(view.unlocked), total: String(view.total) })
}

export function originNote(view: Pick<AchievementsView, 'progress' | 'progressOrigin'>): string {
  if (view.progress !== 'recorded') return ''
  if (view.progressOrigin === 'thisPc') return t('stats.originThisPc')
  if (view.progressOrigin === 'otherAccount') return t('stats.originOtherAccount')
  return ''
}

export const clampPercent = (value: number) => Number.isFinite(value) ? Math.max(0, Math.min(100, Math.round(value))) : 0

export const fixedInSettings = (kind: AchievementProblemKind) => kind === 'missingKey' || kind === 'missingSteamId' || kind === 'missingSignIn' || kind === 'rejected' || kind === 'missingUser' || kind === 'unknownUser' || kind === 'disabled'

export const settingsPage = (provider: AchievementProvider): { section: 'api-keys' | 'accounts'; label: string } => provider === 'gog' ? { section: 'accounts', label: t('stats.openAccounts') } : { section: 'api-keys', label: t('stats.openApiKeys') }

export function noProgressNote(source: Pick<AchievementSource, 'provider' | 'manual'>): string {
  if (source.provider === 'gog') return t('stats.noProgressGog')
  return t(source.manual ? 'stats.noProgressSteamManual' : 'stats.noProgressSteam')
}

export const mayHaveNewCredentials = (view: Pick<AchievementsView, 'problem'>) => !!view.problem && fixedInSettings(view.problem.kind)

export const pointsLabel = (value: number) => t('game.points', { count: String(value) })

export function viewSummary(view: Pick<AchievementsView, 'provider' | 'total' | 'unlocked' | 'progress' | 'hardcore'>): string {
  const base = summaryText(view)
  if (view.provider !== 'retroachievements' || view.progress === 'unknown' || !view.hardcore || view.unlocked <= 0) return base
  return base + ', ' + t('stats.hardcoreCount', { count: String(view.hardcore.unlocked) })
}

export function pointsSummary(points: AchievementsView['points']): string {
  if (!points) return ''
  const text = t('stats.pointsOf', { earned: String(points.earned), total: String(points.total) })
  return points.earnedHardcore > 0 ? text + ', ' + t('stats.pointsHardcore', { count: String(points.earnedHardcore) }) : text
}

export function barPercents(view: Pick<AchievementsView, 'percent' | 'hardcore'>): { all: number; hardcore: number | null } {
  return { all: clampPercent(view.percent), hardcore: view.hardcore ? Math.min(clampPercent(view.hardcore.percent), clampPercent(view.percent)) : null }
}

export function matchingText(matching: RetroStatus['matching']): string {
  if (!matching || matching.total <= 0) return ''
  return t('stats.checkingRoms', { done: String(Math.min(matching.done, matching.total)), total: String(matching.total) })
}

export type RetroStage = 'credentials' | 'disabled' | 'pending' | 'ambiguous' | 'unmatched' | 'unsupported' | 'removed' | 'matched'

export function needsFirstLoad(view: Pick<AchievementsView, 'provider' | 'source' | 'checked' | 'problem' | 'match'>): boolean {
  return view.provider === 'retroachievements' && view.match?.status === 'matched' && !!view.source && !view.checked && !view.problem
}

export const retroSignature = (status: RetroStatus) => [status.keySet, status.username ?? '', status.enabled, status.matching !== null].join('|')

export function retroStage(view: Pick<AchievementsView, 'keySet' | 'steamIdSet' | 'checked' | 'achievements' | 'problem' | 'match'>): RetroStage {
  if (view.checked && view.achievements.length > 0 && view.match?.status === 'matched') return 'matched'
  if (view.problem?.kind === 'disabled') return 'disabled'
  if (!view.keySet || !view.steamIdSet || view.problem?.kind === 'missingKey' || view.problem?.kind === 'missingUser') return 'credentials'
  const status = view.match?.status
  if (!status || status === 'pending') return 'pending'
  return status
}

export function matchText(match: RetroMatch | null): string {
  if (!match) return ''
  const reason = match.reason?.trim()
  if (match.status === 'unmatched') return reason || t('stats.matchUnmatched')
  if (match.status === 'unsupported') return reason || t('stats.matchUnsupported')
  if (match.status === 'ambiguous') return reason || t('stats.matchAmbiguous')
  if (match.status === 'removed') return t('stats.matchRemoved')
  if (match.status === 'pending') return t('stats.matchPending')
  return match.by === 'user' ? t('stats.matchUser') : t('stats.matchFile')
}

export const retroNoSetText = () => t('stats.retroNoSet')

export function gameLine(view: Pick<AchievementsView, 'title' | 'consoleName'>): string {
  return [view.title, view.consoleName].filter(Boolean).join(' \u00b7 ')
}

export type ProviderFilter = 'all' | AchievementProvider
export type StateFilter = 'all' | 'recent' | 'inProgress' | 'completed'

export const providerFilters = (): Array<[ProviderFilter, string]> => [['all', t('stats.allProviders')], ['steam', PROVIDERS.steam.name], ['gog', PROVIDERS.gog.name], ['retroachievements', PROVIDERS.retroachievements.name]]
export const stateFilters = (): Array<[StateFilter, string]> => [['all', t('game.filterAll')], ['recent', t('stats.recentlyUnlocked')], ['inProgress', t('stats.inProgress')], ['completed', t('stats.completed')]]
export const RECENT_PAGE = 50

const inProvider = (provider: AchievementProvider, filter: ProviderFilter) => filter === 'all' || provider === filter

export function sortGames(games: DashboardGame[]): DashboardGame[] {
  return [...games].sort((a, b) => {
    const diff = (b.lastUnlockAt ?? 0) - (a.lastUnlockAt ?? 0)
    if (diff !== 0) return diff
    return a.title.localeCompare(b.title) || a.provider.localeCompare(b.provider) || a.externalId.localeCompare(b.externalId)
  })
}

export function filterGames(games: DashboardGame[], provider: ProviderFilter, state: StateFilter): DashboardGame[] {
  const seen = new Set<string>()
  const kept = games.filter(game => {
    if (!inProvider(game.provider, provider)) return false
    if (state === 'inProgress' && game.state !== 'inProgress') return false
    if (state === 'completed' && game.state !== 'completed') return false
    const key = game.provider + '|' + game.externalId
    if (seen.has(key)) return false
    seen.add(key)
    return true
  })
  return sortGames(kept)
}

export function recentUnlocks(list: DashboardUnlock[], provider: ProviderFilter): DashboardUnlock[] {
  const best = new Map<string, DashboardUnlock>()
  for (const item of list) {
    if (!inProvider(item.provider, provider)) continue
    const key = item.provider + '|' + item.externalId + '|' + item.id
    const have = best.get(key)
    if (!have || (item.hardcore && !have.hardcore) || (item.hardcore === have.hardcore && item.unlockedAt > have.unlockedAt)) best.set(key, item)
  }
  return [...best.values()].sort((a, b) => b.unlockedAt - a.unlockedAt || a.gameTitle.localeCompare(b.gameTitle) || a.name.localeCompare(b.name))
}

export interface DashboardTotals { games: number; completed: number; inProgress: number; unknown: number; unlocked: number; total: number; percent: number | null; points: number | null }

export const otherAccountText = () => t('stats.otherAccount')

export function dashboardTotals(games: DashboardGame[]): DashboardTotals {
  const totals: DashboardTotals = { games: 0, completed: 0, inProgress: 0, unknown: 0, unlocked: 0, total: 0, percent: null, points: null }
  for (const game of games) {
    if (game.otherAccount) continue
    if (game.state === 'unknown') { totals.unknown++; continue }
    totals.games++
    totals.unlocked += game.unlocked
    totals.total += game.total
    if (game.state === 'completed') totals.completed++
    if (game.state === 'inProgress') totals.inProgress++
    if (game.points) totals.points = (totals.points ?? 0) + game.points.earned
  }
  if (totals.total > 0) totals.percent = clampPercent(totals.unlocked / totals.total * 100)
  return totals
}

export const gameProgressKnown = (game: Pick<DashboardGame, 'state'>) => game.state !== 'unknown'

export function gameProgressText(game: Pick<DashboardGame, 'state' | 'unlocked' | 'total' | 'hardcore'>): string {
  if (game.state === 'unknown') return t('stats.progressNotLoaded')
  const base = t('stats.unlockedOf', { unlocked: String(game.unlocked), total: String(game.total) })
  return game.hardcore !== null && game.unlocked > 0 ? base + ', ' + t('stats.hardcoreCount', { count: String(game.hardcore) }) : base
}

export const gameBarPercent = (game: Pick<DashboardGame, 'state' | 'percent'>): number | null => game.state === 'unknown' ? null : clampPercent(game.percent)

export type OpenTarget = { kind: 'library'; gameId: string } | { kind: 'external'; url: string }

export function openTarget(game: Pick<DashboardGame, 'gameId' | 'url'>): OpenTarget | null {
  if (game.gameId) return { kind: 'library', gameId: game.gameId }
  if (game.url) return { kind: 'external', url: game.url }
  return null
}

export function unlockTarget(unlock: Pick<DashboardUnlock, 'gameId' | 'provider' | 'externalId'>): OpenTarget | null {
  if (unlock.gameId) return { kind: 'library', gameId: unlock.gameId }
  if (unlock.provider === 'retroachievements' && /^\d+$/.test(unlock.externalId)) return { kind: 'external', url: retroGameUrl(unlock.externalId) }
  return null
}

export function providerNote(entry: DashboardProvider): { kind: 'problem' | 'notReady'; message: string; problem: AchievementProblem | null } | null {
  if (entry.problem) return { kind: 'problem', message: entry.problem.message, problem: entry.problem }
  if (entry.ready) return null
  return {
    kind: 'notReady',
    message: entry.provider === 'retroachievements' ? t('stats.noteRetro') : entry.provider === 'gog' ? t('stats.noteGog') : t('stats.noteSteam'),
    problem: null
  }
}

export function visibleProviders(dashboard: Pick<AchievementsDashboard, 'providers'>, filter: ProviderFilter): DashboardProvider[] {
  const list = [...dashboard.providers].filter(item => inProvider(item.provider, filter))
  return list.sort((a, b) => providerOrder.indexOf(a.provider) - providerOrder.indexOf(b.provider))
}

export function emptyText(filter: ProviderFilter, state: StateFilter, providers: DashboardProvider[]): string {
  const live = providers.filter(item => item.ready)
  if (live.length === 0) return t('stats.emptyNone')
  if (state === 'recent') return t('stats.emptyRecent')
  if (state === 'inProgress') return t('stats.emptyInProgress')
  if (state === 'completed') return t('stats.emptyCompleted')
  if (filter !== 'all') return t('stats.emptyProvider', { name: PROVIDERS[filter].name })
  return t('stats.emptyGames')
}

export const MAX_VISIBLE = 3
export const NOTICE_MS = 7000
export const SEEN_LIMIT = 500

export interface NoticeCard extends UnlockNotice { key: string }
export interface NoticeQueue { shown: NoticeCard[]; queued: NoticeCard[]; seen: string[] }

export const emptyQueue: NoticeQueue = { shown: [], queued: [], seen: [] }

export const noticeKey = (notice: Pick<UnlockNotice, 'provider' | 'gameId' | 'gameTitle' | 'id' | 'hardcore'>) =>
  [notice.provider, notice.gameId ?? 'title:' + notice.gameTitle, notice.id, notice.hardcore ? 'hardcore' : 'softcore'].join('|')

export function enqueueNotices(queue: NoticeQueue, incoming: UnlockNotice[]): NoticeQueue {
  const seen = new Set(queue.seen)
  const fresh: NoticeCard[] = []
  for (const notice of incoming) {
    const key = noticeKey(notice)
    if (seen.has(key)) continue
    seen.add(key)
    fresh.push({ ...notice, key })
  }
  if (fresh.length === 0) return queue
  const room = Math.max(0, MAX_VISIBLE - queue.shown.length)
  const kept = [...seen].slice(-SEEN_LIMIT)
  return { shown: [...queue.shown, ...fresh.slice(0, room)], queued: [...queue.queued, ...fresh.slice(room)], seen: kept }
}

export function dismissNotice(queue: NoticeQueue, key: string): NoticeQueue {
  if (!queue.shown.some(card => card.key === key)) return queue
  const shown = queue.shown.filter(card => card.key !== key)
  const room = Math.max(0, MAX_VISIBLE - shown.length)
  return { shown: [...shown, ...queue.queued.slice(0, room)], queued: queue.queued.slice(room), seen: queue.seen }
}

export function noticeMeta(notice: Pick<UnlockNotice, 'provider' | 'points'>): string {
  const parts = [providerName(notice.provider)]
  if (typeof notice.points === 'number' && notice.points > 0) parts.push(pointsLabel(notice.points))
  return parts.join(' \u00b7 ')
}

export const noticeLabel = (notice: Pick<UnlockNotice, 'name' | 'gameTitle' | 'points' | 'hardcore' | 'provider'>) =>
  t('stats.noticeBase', { name: notice.name, game: notice.gameTitle }) + (notice.points ? ', ' + pointsLabel(notice.points) : '') + (notice.hardcore ? ', ' + t('stats.hardcoreLower') : '') + ', ' + providerName(notice.provider)
