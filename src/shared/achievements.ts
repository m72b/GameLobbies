// Pure logic behind the game page's Achievements section, the Achievements overview and the unlock
// notices: order, filter, hide spoilers, wording. Rust sends the data already combined
// (definitions, progress, global percentages); this only decides what the page shows. Tested by
// achievements.test.mjs, achievement-dashboard.test.mjs and unlock-notices.test.mjs.
import type { Achievement, AchievementProblem, AchievementProblemKind, AchievementProvider, AchievementSource, AchievementsDashboard, AchievementsView, DashboardGame, DashboardProvider, DashboardUnlock, RetroMatch, RetroStatus, UnlockNotice } from './types'

export type ProviderIconKind = 'steam' | 'gog' | 'retroachievements'

/** Every provider name lives here, so another provider or manual tracking is one entry each. */
export const PROVIDERS: Record<AchievementProvider, { name: string; /** What the id is called in the interface. */ idLabel: string; /** Where the id is found. */ idHelp: string; icon: ProviderIconKind }> = {
  steam: { name: 'Steam', idLabel: 'Steam App ID', idHelp: 'the number after /app/ in the game\u2019s Steam store address, for example store.steampowered.com/app/620', icon: 'steam' },
  gog: { name: 'GOG', idLabel: 'GOG product ID', idHelp: 'found from the game\u2019s GOG entry', icon: 'gog' },
  retroachievements: { name: 'RetroAchievements', idLabel: 'RetroAchievements game ID', idHelp: 'the number at the end of the game\u2019s page address, for example retroachievements.org/game/1', icon: 'retroachievements' }
}
export const providerName = (provider: AchievementProvider) => PROVIDERS[provider]?.name ?? 'the store'

export const RETRO_SITE_URL = 'https://retroachievements.org'
export const RETRO_KEY_URL = 'https://retroachievements.org/controlpanel.php'
export const RETRO_DOCS_URL = 'https://api-docs.retroachievements.org/getting-started.html'
export const retroGameUrl = (id: number | string) => RETRO_SITE_URL + '/game/' + id

export const providerOrder: AchievementProvider[] = ['steam', 'gog', 'retroachievements']

export const pickProvider = (wanted: AchievementProvider | null, providers: AchievementProvider[]): AchievementProvider | null =>
  wanted && providers.includes(wanted) ? wanted : providers[0] ?? null

export const showProviderSwitch = (providers: AchievementProvider[]) => providers.length > 1

export const HIDDEN_NAME = 'Hidden achievement'
export const HIDDEN_DESCRIPTION = 'Details stay hidden until you unlock it'
export const COLLAPSED_COUNT = 8

export type AchievementFilter = 'all' | 'unlocked' | 'locked'

/**
 * A Steam App ID from what a person types: the number itself, or a store page address such as
 * `https://store.steampowered.com/app/620/Portal_2/`. Returns null when it is neither.
 */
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

/** A RetroAchievements game id from what a person types: the number, or a retroachievements.org/game/<id> address. */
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

/** One row per achievement id. A duplicate keeps the first position, but an unlocked copy wins over a locked one. */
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

/** Unlocked first (newest first), then the locked ones in the order the game defines them. Stable. */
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

/** The rows to draw: the ordered list, filtered, and cut to the first few unless expanded. */
export function visibleAchievements(list: Achievement[], filter: AchievementFilter, expanded: boolean, limit = COLLAPSED_COUNT) {
  const filtered = filterAchievements(orderAchievements(list), filter)
  return { rows: expanded ? filtered : filtered.slice(0, limit), matching: filtered.length }
}

export interface AchievementRow {
  id: string
  /** Hidden and still locked, and not revealed: nothing real is carried below. */
  masked: boolean
  name: string
  description: string | null
  icon: string | null
  unlocked: boolean
  unlockedAt: number | null
  globalPercent: number | null
  /** The achievement is a hidden one (revealed or unlocked or not), so a Hide button can be offered. */
  hidden: boolean
  points: number | null
  hardcore: boolean
}

/** What a row may show. A masked row never receives the real name, description or icon. */
export function toRow(item: Achievement, revealed: boolean): AchievementRow {
  const masked = item.hidden && !item.unlocked && !revealed
  const points = typeof item.points === 'number' && Number.isFinite(item.points) ? item.points : null
  const base = { id: item.id, masked, unlocked: item.unlocked, unlockedAt: item.unlockedAt ?? item.hardcoreAt ?? null, globalPercent: item.globalPercent, hidden: item.hidden, points, hardcore: item.unlocked && !!item.hardcore }
  if (masked) return { ...base, name: HIDDEN_NAME, description: HIDDEN_DESCRIPTION, icon: null }
  return { ...base, name: item.name || item.id, description: item.description?.trim() || null, icon: (item.unlocked ? item.icon : item.iconLocked ?? item.icon) || null }
}

/** "73.9%", "<0.1%", "100%". Null when the percentage is unknown. */
export function formatPercent(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return ''
  if (value <= 0) return '0%'
  if (value < 0.1) return '<0.1%'
  const rounded = Math.round(Math.min(100, value) * 10) / 10
  return (Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1)) + '%'
}

export const plural = (count: number, one: string, many: string) => count + ' ' + (count === 1 ? one : many)

/** "12 of 50 unlocked", or just "50 achievements" while the player's progress is not known. */
export function summaryText(view: Pick<AchievementsView, 'total' | 'unlocked' | 'progress'>): string {
  if (view.progress === 'unknown') return plural(view.total, 'achievement', 'achievements')
  return view.unlocked + ' of ' + view.total + ' unlocked'
}

/** Says where the progress is from when it is not the account's own online record. */
export function originNote(view: Pick<AchievementsView, 'progress' | 'progressOrigin'>): string {
  if (view.progress !== 'recorded') return ''
  if (view.progressOrigin === 'thisPc') return 'Steam has none of this progress online, so it comes from the Steam app on this PC.'
  if (view.progressOrigin === 'otherAccount') return 'This progress is from another Steam account that played this game on this PC.'
  return ''
}

/** Whole percent clamped to 0..100 for the bar. */
export const clampPercent = (value: number) => Number.isFinite(value) ? Math.max(0, Math.min(100, Math.round(value))) : 0

/** Problems that Settings can fix (which page: `settingsPage`). */
export const fixedInSettings = (kind: AchievementProblemKind) => kind === 'missingKey' || kind === 'missingSteamId' || kind === 'missingSignIn' || kind === 'rejected' || kind === 'missingUser' || kind === 'unknownUser' || kind === 'disabled'

/** Steam uses an API key, GOG the account sign-in. */
export const settingsPage = (provider: AchievementProvider): { section: 'api-keys' | 'accounts'; label: string } => provider === 'gog' ? { section: 'accounts', label: 'Open Accounts' } : { section: 'api-keys', label: 'Open API keys' }

/** What to say when the store answered and nothing is unlocked. */
export function noProgressNote(source: Pick<AchievementSource, 'provider' | 'manual'>): string {
  if (source.provider === 'gog') return 'GOG has no recorded progress for your account in this game. Achievements only reach GOG when you play while signed in to GOG Galaxy.'
  return 'Steam has no recorded progress for your account in this game.' + (source.manual ? ' Playing a copy from outside Steam does not record achievements on Steam, so they stay locked here.' : '')
}

/** Whether a new look at the provider could help once the person comes back from Settings. */
export const mayHaveNewCredentials = (view: Pick<AchievementsView, 'problem'>) => !!view.problem && fixedInSettings(view.problem.kind)

export const pointsLabel = (value: number) => value + (value === 1 ? ' point' : ' points')

export function viewSummary(view: Pick<AchievementsView, 'provider' | 'total' | 'unlocked' | 'progress' | 'hardcore'>): string {
  const base = summaryText(view)
  if (view.provider !== 'retroachievements' || view.progress === 'unknown' || !view.hardcore || view.unlocked <= 0) return base
  return base + ', ' + view.hardcore.unlocked + ' hardcore'
}

export function pointsSummary(points: AchievementsView['points']): string {
  if (!points) return ''
  const text = points.earned + ' of ' + points.total + ' points'
  return points.earnedHardcore > 0 ? text + ', ' + points.earnedHardcore + ' from hardcore' : text
}

export function barPercents(view: Pick<AchievementsView, 'percent' | 'hardcore'>): { all: number; hardcore: number | null } {
  return { all: clampPercent(view.percent), hardcore: view.hardcore ? Math.min(clampPercent(view.hardcore.percent), clampPercent(view.percent)) : null }
}

export function matchingText(matching: RetroStatus['matching']): string {
  if (!matching || matching.total <= 0) return ''
  return 'Checking ROMs ' + Math.min(matching.done, matching.total) + ' of ' + matching.total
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
  if (match.status === 'unmatched') return reason || 'GameLobbies could not tell which RetroAchievements game this is.'
  if (match.status === 'unsupported') return reason || 'This system or file type cannot be identified automatically.'
  if (match.status === 'ambiguous') return reason || 'More than one game could match this file. Choose the right one.'
  if (match.status === 'removed') return 'You removed the match for this game.'
  if (match.status === 'pending') return 'Checking this ROM\u2026'
  return match.by === 'user' ? 'Chosen by you' : 'Identified from the file'
}

export const retroNoSetText = 'This game has no achievement set on RetroAchievements yet.'

export function gameLine(view: Pick<AchievementsView, 'title' | 'consoleName'>): string {
  return [view.title, view.consoleName].filter(Boolean).join(' \u00b7 ')
}

export type ProviderFilter = 'all' | AchievementProvider
export type StateFilter = 'all' | 'recent' | 'inProgress' | 'completed'

export const PROVIDER_FILTERS: Array<[ProviderFilter, string]> = [['all', 'All providers'], ['steam', PROVIDERS.steam.name], ['gog', PROVIDERS.gog.name], ['retroachievements', PROVIDERS.retroachievements.name]]
export const STATE_FILTERS: Array<[StateFilter, string]> = [['all', 'All'], ['recent', 'Recently unlocked'], ['inProgress', 'In progress'], ['completed', 'Completed']]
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

export const otherAccountText = 'From another Steam account on this PC'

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
  if (game.state === 'unknown') return 'Progress not loaded'
  const base = game.unlocked + ' of ' + game.total + ' unlocked'
  return game.hardcore !== null && game.unlocked > 0 ? base + ', ' + game.hardcore + ' hardcore' : base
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
    message: entry.provider === 'retroachievements' ? 'Add your RetroAchievements username and Web API key under API keys to see its achievements here.' : entry.provider === 'gog' ? 'Sign in to GOG under Accounts to see its achievements here. GOG achievements appear once a game page has loaded them.' : 'Steam achievements appear here once a game page has loaded them.',
    problem: null
  }
}

export function visibleProviders(dashboard: Pick<AchievementsDashboard, 'providers'>, filter: ProviderFilter): DashboardProvider[] {
  const list = [...dashboard.providers].filter(item => inProvider(item.provider, filter))
  return list.sort((a, b) => providerOrder.indexOf(a.provider) - providerOrder.indexOf(b.provider))
}

export function emptyText(filter: ProviderFilter, state: StateFilter, providers: DashboardProvider[]): string {
  const live = providers.filter(item => item.ready)
  if (live.length === 0) return 'No achievements to show yet.'
  if (state === 'recent') return 'Nothing unlocked recently.'
  if (state === 'inProgress') return 'No games in progress.'
  if (state === 'completed') return 'No completed games yet.'
  if (filter !== 'all') return 'No ' + PROVIDERS[filter].name + ' games with achievements yet.'
  return 'No games with achievements yet.'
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
  'Achievement unlocked: ' + notice.name + ', ' + notice.gameTitle + (notice.points ? ', ' + pointsLabel(notice.points) : '') + (notice.hardcore ? ', hardcore' : '') + ', ' + providerName(notice.provider)
