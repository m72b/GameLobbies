// Reads game controllers with the browser's Gamepad API and hands their actions to the screen.
//
// Polling (one requestAnimationFrame loop) runs only while at least one usable controller is connected, the
// page is visible and the window has focus. Otherwise nothing runs, so playing a game never moves a menu behind
// it. When the window comes back, every controller must be released before its buttons count again.
// The rules themselves are in ../shared/gamepad.ts.

import { useEffect, useRef, useState } from 'react'
import { createPadState, kindFromId, padName, restartPad, stepPad, type PadAction, type PadFrame, type PadKind, type PadState } from '../shared/gamepad'

export interface PadInfo {
  index: number
  id: string
  name: string
  /** The kind found from the controller's id. */
  kind: PadKind
  /** False for a controller without the standard layout: shown, but never used. */
  supported: boolean
}

export interface GamepadOptions {
  /** Swap select and back. */
  swap: boolean
  /** A kind chosen in Settings, or null for automatic. */
  kind: PadKind | null
  onAction(action: PadAction, pad: PadInfo): void
  /** Every frame of every supported controller. Keep it cheap. */
  onFrame?(pad: PadInfo, frame: PadFrame): void
  onConnect?(pad: PadInfo): void
  onDisconnect?(pad: PadInfo): void
}

interface Known { info: PadInfo; state: PadState }

function infoOf(pad: Gamepad): PadInfo {
  return { index: pad.index, id: pad.id, name: padName(pad.id) || pad.id, kind: kindFromId(pad.id), supported: pad.mapping === 'standard' }
}

function readPads(): Gamepad[] {
  try {
    return Array.from(navigator.getGamepads?.() ?? []).filter((pad): pad is Gamepad => !!pad && pad.connected)
  } catch {
    return []
  }
}

export function useGamepad(options: GamepadOptions): { pads: PadInfo[]; lastKind: PadKind | null } {
  const [pads, setPads] = useState<PadInfo[]>([])
  const [lastKind, setLastKind] = useState<PadKind | null>(null)
  const latest = useRef(options)
  latest.current = options

  useEffect(() => {
    const known = new Map<number, Known>()
    let frame = 0
    let last: PadKind | null = null

    const active = () => document.visibilityState === 'visible' && document.hasFocus()
    const publish = () => setPads([...known.values()].map(entry => entry.info))
    const usable = () => [...known.values()].some(entry => entry.info.supported)

    const reconcile = (present: Gamepad[]) => {
      let changed = false
      const seen = new Set(present.map(pad => pad.index))
      for (const [index, entry] of [...known]) {
        if (seen.has(index)) continue
        known.delete(index)
        changed = true
        latest.current.onDisconnect?.(entry.info)
      }
      for (const pad of present) {
        const entry = known.get(pad.index)
        if (entry && entry.info.id === pad.id) continue
        const info = infoOf(pad)
        known.set(pad.index, { info, state: createPadState(pad.id) })
        changed = true
        if (!entry) latest.current.onConnect?.(info)
      }
      if (changed) publish()
    }

    const tick = (time: number) => {
      frame = 0
      if (!active()) return
      const present = readPads()
      reconcile(present)
      for (const pad of present) {
        const entry = known.get(pad.index)
        if (!entry?.info.supported) continue
        const result = stepPad(pad, entry.state, time, { kind: latest.current.kind, swap: latest.current.swap })
        entry.state = result.state
        latest.current.onFrame?.(entry.info, result)
        for (const action of result.actions) latest.current.onAction(action, entry.info)
        if ((result.actions.length > 0 || result.held.length > 0) && last !== result.kind) {
          last = result.kind
          setLastKind(result.kind)
        }
      }
      if (known.size > 0 && usable()) frame = requestAnimationFrame(tick)
    }

    const start = () => {
      if (!frame && active() && known.size > 0 && usable()) frame = requestAnimationFrame(tick)
    }
    const stop = () => {
      if (frame) cancelAnimationFrame(frame)
      frame = 0
      for (const entry of known.values()) entry.state = restartPad(entry.state)
    }
    const resume = () => {
      if (!active()) return
      for (const entry of known.values()) entry.state = restartPad(entry.state)
      reconcile(readPads())
      start()
    }
    const changedFocus = () => { if (active()) resume(); else stop() }

    const onConnected = () => resume()
    const onDisconnected = (event: GamepadEvent) => {
      const entry = known.get(event.gamepad.index)
      if (!entry) return
      known.delete(event.gamepad.index)
      latest.current.onDisconnect?.(entry.info)
      publish()
    }

    window.addEventListener('gamepadconnected', onConnected)
    window.addEventListener('gamepaddisconnected', onDisconnected)
    window.addEventListener('focus', changedFocus)
    window.addEventListener('blur', changedFocus)
    document.addEventListener('visibilitychange', changedFocus)
    resume()
    return () => {
      window.removeEventListener('gamepadconnected', onConnected)
      window.removeEventListener('gamepaddisconnected', onDisconnected)
      window.removeEventListener('focus', changedFocus)
      window.removeEventListener('blur', changedFocus)
      document.removeEventListener('visibilitychange', changedFocus)
      if (frame) cancelAnimationFrame(frame)
      frame = 0
      known.clear()
    }
  }, [])

  return { pads, lastKind }
}
