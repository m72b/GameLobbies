// Cover helpers: displayable URL, placeholder styles and the per-URL load state shared by every
// card (a URL is requested once, a failed one is retried later).

import { useCallback, useSyncExternalStore, type CSSProperties } from 'react'
import type { Game } from '../shared/types'
import { coverUrl } from './lobby-api'

export const colors = ['#224d67', '#563339', '#32513d', '#544433', '#34394e', '#6c3c2b']

export function coverSrc(value?: string): string | undefined {
  if (!value) return undefined
  try {
    const url = new URL(coverUrl(value), window.location.href)
    if (url.protocol !== 'https:' && url.origin !== 'http://lobby-cover.localhost' && url.origin !== 'http://lobby-shot.localhost') return undefined
    return url.href
  } catch { return undefined }
}

export function cssUrl(src: string) {
  return `url("${src.replace(/[\\"\r\n\f]/g, character => `\\${character}`)}")`
}

export function coverStyle(game: Game, index: number): CSSProperties {
  const color = colors[index % colors.length]
  return {
    backgroundImage: `linear-gradient(155deg, ${color}, #161719)`,
    backgroundSize: 'cover',
    backgroundPosition: 'center',
    backgroundRepeat: 'no-repeat'
  }
}

export function coverLayerStyle(src: string): CSSProperties {
  return {
    backgroundImage: `linear-gradient(0deg,rgba(0,0,0,.22),transparent 50%),${cssUrl(src)}`,
    backgroundSize: 'cover',
    backgroundPosition: 'center',
    backgroundRepeat: 'no-repeat'
  }
}


export type CoverStatus = 'none' | 'loading' | 'loaded' | 'error'

const RETRY_AFTER_MS = 30_000
const MAX_RETAINED = 300

const states = new Map<string, { status: 'loading' | 'loaded' | 'error'; at: number }>()
const listeners = new Map<string, Set<() => void>>()
const retained = new Map<string, HTMLImageElement>()
const retryTimers = new Map<string, number>()

function setStatus(src: string, status: 'loading' | 'loaded' | 'error') {
  states.set(src, { status, at: Date.now() })
  listeners.get(src)?.forEach(listener => listener())
}

function load(src: string) {
  const state = states.get(src)
  if (state && (state.status !== 'error' || Date.now() - state.at < RETRY_AFTER_MS)) return
  setStatus(src, 'loading')
  const image = new Image()
  image.decoding = 'async'
  image.onload = () => {
    retained.delete(src)
    retained.set(src, image)
    if (retained.size > MAX_RETAINED) retained.delete(retained.keys().next().value!)
    setStatus(src, 'loaded')
  }
  image.onerror = () => {
    setStatus(src, 'error')
    if (!retryTimers.has(src)) {
      retryTimers.set(src, window.setTimeout(() => {
        retryTimers.delete(src)
        if (listeners.get(src)?.size) load(src)
      }, RETRY_AFTER_MS))
    }
  }
  image.src = src
}

export function useCoverStatus(src?: string): CoverStatus {
  const subscribe = useCallback((listener: () => void) => {
    if (!src) return () => {}
    let set = listeners.get(src)
    if (!set) listeners.set(src, set = new Set())
    set.add(listener)
    load(src)
    return () => {
      set.delete(listener)
      if (!set.size) listeners.delete(src)
    }
  }, [src])
  return useSyncExternalStore(subscribe, () => src ? states.get(src)?.status ?? 'loading' : 'none')
}

export function justLoaded(src: string) {
  const state = states.get(src)
  return state?.status === 'loaded' && Date.now() - state.at < 600
}
