// HowLongToBeat times the user typed in: reading what was typed, showing it, and choosing between
// those and IGDB's times. Tested by beat-times.test.mjs.
import { parseHours } from './backlog.ts'
import type { IgdbTimeToBeat } from './types'

export const MIN_BEAT_SECONDS = 60
export const MAX_BEAT_SECONDS = 36_000_000

export interface BeatTimes { mainSeconds: number | null; extrasSeconds: number | null; completeSeconds: number | null }
export type BeatField = keyof BeatTimes
export const BEAT_FIELDS: readonly BeatField[] = ['mainSeconds', 'extrasSeconds', 'completeSeconds']

export type BeatParse = { ok: true; seconds: number | null } | { ok: false; reason: 'format' | 'range' }

const westernDigits = (text: string) => text
  .replace(/[\u0660-\u0669]/g, digit => String(digit.charCodeAt(0) - 0x660))
  .replace(/[\u06f0-\u06f9]/g, digit => String(digit.charCodeAt(0) - 0x6f0))
  .replace(/[\u066b\u060c]/g, '.')

function readSeconds(clean: string): number | null {
  const half = /^(\d{1,6})?\s*½\s*h?$/.exec(clean)
  if (half) return (Number(half[1] ?? 0) + 0.5) * 3600
  const units = /^(?:(\d{1,6}(?:[.,]\d{1,2})?)\s*h)?\s*(?:(\d{1,6})\s*m)?$/.exec(clean)
  if (units && (units[1] || units[2])) {
    const hours = units[1] ? parseHours(units[1]) : 0
    const minutes = units[2] ? Number(units[2]) : 0
    if (hours === null) return null
    if (units[1] && units[2] && (minutes >= 60 || /[.,]/.test(units[1]))) return null
    return hours + minutes * 60
  }
  return parseHours(clean)
}

/** Hours as typed: 46, 46.5, 46,5, 46½, ½, 46h, 46h 30m or 30m, also with Arabic digits. Empty means no time. */
export function parseBeatTime(text: string): BeatParse {
  const clean = westernDigits(text).trim().toLowerCase().replace(/\s+/g, ' ')
  if (!clean) return { ok: true, seconds: null }
  const seconds = readSeconds(clean)
  if (seconds === null) return { ok: false, reason: 'format' }
  const rounded = Math.round(seconds)
  if (rounded < MIN_BEAT_SECONDS || rounded > MAX_BEAT_SECONDS) return { ok: false, reason: 'range' }
  return { ok: true, seconds: rounded }
}

/** The same style as IGDB's times: rounded to half hours, at least ½ h. */
export function beatTimeLabel(seconds: number): string {
  const halves = Math.max(1, Math.round(seconds / 1800))
  const whole = Math.floor(halves / 2)
  const half = halves % 2 === 1
  if (whole === 0) return '½ h'
  return whole + (half ? '½' : '') + ' h'
}

/** What goes back into the field when the times are edited; reading it again gives the same seconds for whole minutes. */
export function beatTimeInput(seconds: number | null): string {
  if (seconds === null) return ''
  if (seconds % 1800 === 0) return String(seconds / 3600)
  if (seconds % 60 === 0) {
    const hours = Math.floor(seconds / 3600)
    const minutes = (seconds % 3600) / 60
    return hours ? hours + 'h ' + minutes + 'm' : minutes + 'm'
  }
  return String(Math.round(seconds / 36) / 100)
}

export const hasBeatTimes = (times: BeatTimes | null | undefined): times is BeatTimes =>
  !!times && BEAT_FIELDS.some(field => times[field] !== null && times[field] !== undefined)

export type ShownTimes =
  | { source: 'own'; values: [string | undefined, string | undefined, string | undefined] }
  | { source: 'igdb'; values: [string | undefined, string | undefined, string | undefined]; count?: number }
  | { source: 'none' }

/** The user's own times replace IGDB's completely; the two are never mixed. */
export function shownTimes(own: BeatTimes | null | undefined, igdb: IgdbTimeToBeat | undefined): ShownTimes {
  if (hasBeatTimes(own)) {
    const label = (seconds: number | null) => seconds === null || seconds === undefined ? undefined : beatTimeLabel(seconds)
    return { source: 'own', values: [label(own.mainSeconds), label(own.extrasSeconds), label(own.completeSeconds)] }
  }
  if (igdb && (igdb.mainStory || igdb.mainExtras || igdb.completionist)) {
    return { source: 'igdb', values: [igdb.mainStory, igdb.mainExtras, igdb.completionist], count: igdb.count }
  }
  return { source: 'none' }
}
