// Pure logic behind the game page's Achievements section: order, filter, hide spoilers, wording.
// Rust sends the data already combined (definitions, progress, global percentages); this only
// decides what the page shows. Tested by achievements.test.mjs.
import type { Achievement, AchievementProblemKind, AchievementProvider, AchievementSource, AchievementsView } from './types'

/** Every provider name lives here, so RetroAchievements and manual tracking are one entry each. */
export const PROVIDERS: Record<AchievementProvider, { name: string; /** What the id is called in the interface. */ idLabel: string; /** Where the id is found. */ idHelp: string }> = {
  steam: { name: 'Steam', idLabel: 'Steam App ID', idHelp: 'the number after /app/ in the game\u2019s Steam store address, for example store.steampowered.com/app/620' },
  gog: { name: 'GOG', idLabel: 'GOG product ID', idHelp: 'found from the game\u2019s GOG entry' }
}
export const providerName = (provider: AchievementProvider) => PROVIDERS[provider]?.name ?? 'the store'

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
}

/** What a row may show. A masked row never receives the real name, description or icon. */
export function toRow(item: Achievement, revealed: boolean): AchievementRow {
  const masked = item.hidden && !item.unlocked && !revealed
  const base = { id: item.id, masked, unlocked: item.unlocked, unlockedAt: item.unlockedAt, globalPercent: item.globalPercent, hidden: item.hidden }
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
export const fixedInSettings = (kind: AchievementProblemKind) => kind === 'missingKey' || kind === 'missingSteamId' || kind === 'missingSignIn' || kind === 'rejected'

/** Steam uses an API key, GOG the account sign-in. */
export const settingsPage = (provider: AchievementProvider): { section: 'api-keys' | 'accounts'; label: string } => provider === 'gog' ? { section: 'accounts', label: 'Open Accounts' } : { section: 'api-keys', label: 'Open API keys' }

/** What to say when the store answered and nothing is unlocked. */
export function noProgressNote(source: Pick<AchievementSource, 'provider' | 'manual'>): string {
  if (source.provider === 'gog') return 'GOG has no recorded progress for your account in this game. Achievements only reach GOG when you play while signed in to GOG Galaxy.'
  return 'Steam has no recorded progress for your account in this game.' + (source.manual ? ' Playing a copy from outside Steam does not record achievements on Steam, so they stay locked here.' : '')
}

/** Whether a new look at the provider could help once the person comes back from Settings. */
export const mayHaveNewCredentials = (view: Pick<AchievementsView, 'problem'>) => !!view.problem && fixedInSettings(view.problem.kind)
