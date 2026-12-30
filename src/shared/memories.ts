// The game page's Memories timeline: the user's written memories, the achievements unlocked and
// the screenshots taken, grouped by local calendar day (newest day first). Achievements and
// screenshots are derived from existing data on every render and are never saved as memories.
// Tested by memories.test.mjs.
import type { Achievement, Screenshot } from './types'
import type { GameMemory } from './notes-types'

export const DAY_LIMIT = 5
export const ACHIEVEMENT_LIMIT = 6
export const SHOT_LIMIT = 8

export type TimelineFilter = 'all' | 'written' | 'achievements' | 'screenshots'

const pad = (value: number) => String(value).padStart(2, '0')

/** The local calendar day of a time in milliseconds, as YYYY-MM-DD. */
export function dayKey(ms: number): string {
  const date = new Date(ms)
  return date.getFullYear() + '-' + pad(date.getMonth() + 1) + '-' + pad(date.getDate())
}

/** When a screenshot was taken, or (when that is unknown) added. `taken` says which one `at` is. */
export function shotMoment(shot: Pick<Screenshot, 'takenAt' | 'addedAt'>): { at: number; taken: boolean } {
  const taken = typeof shot.takenAt === 'number' && Number.isFinite(shot.takenAt) && shot.takenAt > 0
  return taken ? { at: shot.takenAt as number, taken: true } : { at: shot.addedAt, taken: false }
}

/** "Taken Dec 29, 2026, 2:32 PM", or "Added ..." when the taken time is unknown. */
export function shotCaption(shot: Pick<Screenshot, 'takenAt' | 'addedAt'>): string {
  const { at, taken } = shotMoment(shot)
  const date = new Date(at)
  return (taken ? 'Taken ' : 'Added ') + date.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' }) + ', ' + date.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
}

export interface WrittenEntry { memory: GameMemory; /** The linked screenshot, when its file is still there. */ shot: Screenshot | null }
export interface AchievementEntry { achievement: Achievement; at: number }
export interface ShotEntry { shot: Screenshot; at: number; taken: boolean }
export interface TimelineDay { day: string; written: WrittenEntry[]; achievements: AchievementEntry[]; screenshots: ShotEntry[] }

/** An achievement belongs on the timeline only when it is unlocked and has an unlock time. */
const hasUnlockDate = (item: Achievement) => item.unlocked && typeof item.unlockedAt === 'number' && Number.isFinite(item.unlockedAt) && item.unlockedAt > 0

/** Newest day first. A screenshot linked to a written memory shows with that memory only. */
export function buildTimeline(memories: GameMemory[], shots: Screenshot[], achievements: Achievement[]): TimelineDay[] {
  const days = new Map<string, TimelineDay>()
  const day = (key: string) => {
    let entry = days.get(key)
    if (!entry) { entry = { day: key, written: [], achievements: [], screenshots: [] }; days.set(key, entry) }
    return entry
  }
  const byId = new Map(shots.map(shot => [shot.id, shot] as const))
  const linked = new Set<string>()
  for (const memory of memories) {
    const shot = memory.screenshotId ? byId.get(memory.screenshotId) ?? null : null
    if (memory.screenshotId) linked.add(memory.screenshotId)
    day(memory.date).written.push({ memory, shot: shot && !shot.missing ? shot : null })
  }
  const seen = new Set<string>()
  for (const item of achievements) {
    if (seen.has(item.id)) continue
    seen.add(item.id)
    if (hasUnlockDate(item)) day(dayKey(item.unlockedAt as number)).achievements.push({ achievement: item, at: item.unlockedAt as number })
  }
  const seenShots = new Set<string>()
  for (const shot of shots) {
    if (shot.missing || linked.has(shot.id) || seenShots.has(shot.id)) continue
    seenShots.add(shot.id)
    const { at, taken } = shotMoment(shot)
    day(dayKey(at)).screenshots.push({ shot, at, taken })
  }
  const out = [...days.values()].sort((a, b) => a.day < b.day ? 1 : a.day > b.day ? -1 : 0)
  for (const entry of out) {
    entry.achievements.sort((a, b) => b.at - a.at)
    entry.screenshots.sort((a, b) => b.at - a.at)
  }
  return out
}

export interface TimelineCounts { written: number; achievements: number; screenshots: number }
export function timelineCounts(days: TimelineDay[]): TimelineCounts {
  const counts = { written: 0, achievements: 0, screenshots: 0 }
  for (const entry of days) { counts.written += entry.written.length; counts.achievements += entry.achievements.length; counts.screenshots += entry.screenshots.length }
  return counts
}

/** The filter buttons show only when more than one kind of entry exists. */
export const kindsPresent = (counts: TimelineCounts) => (counts.written > 0 ? 1 : 0) + (counts.achievements > 0 ? 1 : 0) + (counts.screenshots > 0 ? 1 : 0)

/** Keeps one kind of entry; a day left empty is dropped. */
export function filterTimeline(days: TimelineDay[], filter: TimelineFilter): TimelineDay[] {
  if (filter === 'all') return days
  return days
    .map(entry => ({ day: entry.day, written: filter === 'written' ? entry.written : [], achievements: filter === 'achievements' ? entry.achievements : [], screenshots: filter === 'screenshots' ? entry.screenshots : [] }))
    .filter(entry => entry.written.length + entry.achievements.length + entry.screenshots.length > 0)
}

export const limitDays = (days: TimelineDay[], expanded: boolean, limit = DAY_LIMIT) => expanded ? days : days.slice(0, limit)

/** At most `limit` items until expanded; `more` is how many are held back. */
export function limitItems<T>(items: T[], expanded: boolean, limit: number): { shown: T[]; more: number } {
  if (expanded || items.length <= limit) return { shown: items, more: 0 }
  return { shown: items.slice(0, limit), more: items.length - limit }
}

/** Every picture of the timeline in reading order (a day's memories first, then its screenshots), each once. */
export function timelinePictures(days: TimelineDay[]): Screenshot[] {
  const out: Screenshot[] = []
  const seen = new Set<string>()
  const add = (shot: Screenshot | null) => { if (shot && !seen.has(shot.id)) { seen.add(shot.id); out.push(shot) } }
  for (const entry of days) {
    for (const item of entry.written) add(item.shot)
    for (const item of entry.screenshots) add(item.shot)
  }
  return out
}

/** The date a new memory should get when a screenshot is picked: its taken day, or null when only the added time is known. */
export function takenDay(shot: Pick<Screenshot, 'takenAt' | 'addedAt'>): string | null {
  const { at, taken } = shotMoment(shot)
  return taken ? dayKey(at) : null
}
