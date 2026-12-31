// Applies the motion setting (full, reduced, off) to the page and plays animations.

import { EASE, EASE_MOVE, durationFor, motionLevel, parseMotion, type MotionLevel } from '../shared/motion'
import type { MotionPreference } from '../shared/types'

const query = () => { try { return window.matchMedia('(prefers-reduced-motion: reduce)') } catch { return null } }

export const osPrefersReducedMotion = (): boolean => !!query()?.matches

export function currentMotion(): MotionLevel {
  return parseMotion(document.documentElement.dataset.motion)
}

export function applyMotion(preference: MotionPreference, animationsOn: boolean): () => void {
  const media = query()
  const set = () => { document.documentElement.dataset.motion = motionLevel(!!media?.matches, preference, animationsOn) }
  set()
  media?.addEventListener?.('change', set)
  return () => media?.removeEventListener?.('change', set)
}

export function play(element: Element, keyframes: Keyframe[], ms: number, options: KeyframeAnimationOptions = {}): Animation | null {
  if (!(ms > 0) || typeof element.animate !== 'function') return null
  return element.animate(keyframes, { duration: ms, easing: EASE, ...options })
}

export { EASE, EASE_MOVE, durationFor }
