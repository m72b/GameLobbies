// Formatting of playtime totals, session lengths and the live clock.

import { useEffect, useState } from 'react'
import { dateLocale, t } from '../shared/i18n'

export function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!active) return
    setNow(Date.now())
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [active])
  return now
}

export function formatTotal(seconds: number): string {
  if (!seconds || seconds < 1) return t('app.hoursNone')
  if (seconds < 60) return t('app.hoursUnderMinute')
  if (seconds < 3600) return t('app.hoursMinutes', { minutes: Math.round(seconds / 60) })
  const hours = Math.round(seconds / 360) / 10
  return t('app.totalHours', { count: Number.isInteger(hours) ? String(hours) : hours.toFixed(1) })
}

export function formatSession(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds))
  if (total < 60) return t('app.sessionSeconds', { seconds: total })
  if (total < 3600) return t('app.hoursMinutes', { minutes: Math.floor(total / 60) })
  const minutes = Math.floor((total % 3600) / 60)
  return t('app.playedHours', { hours: String(Math.floor(total / 3600)), minutes })
}

export function formatClock(seconds: number): string {
  const total = Math.max(0, Math.floor(seconds))
  const pad = (value: number) => String(value).padStart(2, '0')
  return Math.floor(total / 3600) + ':' + pad(Math.floor((total % 3600) / 60)) + ':' + pad(total % 60)
}

export const elapsedSeconds = (startedAt: number, now: number) => Math.max(0, Math.floor((now - startedAt) / 1000))
export const formatDate = (ms?: number) => ms ? new Date(ms).toLocaleDateString(dateLocale(), { month: 'short', day: 'numeric', year: 'numeric' }) : t('common.never')
export const formatTime = (ms: number) => new Date(ms).toLocaleTimeString(dateLocale(), { hour: 'numeric', minute: '2-digit' })
