// Dragging library cards into place. Pointer events, because Tauri's file drop handling
// swallows HTML5 drag and drop on Windows.
//
// The cards keep their DOM order during a drag and only slide to their new slots with a
// transform; the real order changes once, on drop. A copy of the held card follows the pointer.

import { useCallback, useEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent, type RefObject } from 'react'
import { slotDuringDrag } from '../shared/custom-order'
import { isRtl } from '../shared/i18n'
import { currentMotion, durationFor, play } from './motion'

const START_PX = 6
const EDGE_PX = 80
const EDGE_PX_PER_MS = 1.1

interface Options {
  scroll: RefObject<HTMLElement | null>
  grid: RefObject<HTMLElement | null>
  cols: number
  count: number
  rowStart(row: number): number
  /** Asked when a drag begins; return false to refuse it. */
  canDrag(): boolean
  onDrop(from: number, to: number): void
}

interface Held { from: number; to: number }

export function useCardDrag(options: Options) {
  const latest = useRef(options)
  latest.current = options
  const [held, setHeld] = useState<Held | null>(null)
  const [landing, setLanding] = useState<number | null>(null)
  const stop = useRef<(() => void) | null>(null)
  const cancel = useCallback(() => stop.current?.(), [])
  useEffect(() => cancel, [cancel])

  const start = (event: ReactPointerEvent<HTMLElement>, from: number) => {
    if (event.button !== 0 || event.pointerType === 'touch' || stop.current) return
    const card = event.currentTarget
    const pointerId = event.pointerId
    const box = card.getBoundingClientRect()
    const startX = event.clientX
    const startY = event.clientY
    let x = startX
    let y = startY
    let to = from
    let ghost: HTMLElement | null = null
    let frame = 0
    let lastFrame = 0

    const placeGhost = () => { if (ghost) ghost.style.transform = 'translate(' + (box.left + x - startX) + 'px,' + (box.top + y - startY) + 'px)' }

    const aim = () => {
      const { grid, cols, count, rowStart } = latest.current
      const area = grid.current?.getBoundingClientRect()
      if (!area || count === 0) return
      const col = Math.max(0, Math.min(cols - 1, Math.floor((isRtl() ? area.right - x : x - area.left) / (area.width / cols))))
      const lastRow = Math.ceil(count / cols) - 1
      let row = 0
      while (row < lastRow && y - area.top >= rowStart(row + 1)) row++
      const next = Math.min(count - 1, row * cols + col)
      if (next !== to) { to = next; setHeld({ from, to }) }
    }

    const autoScroll = (now: number) => {
      const area = latest.current.scroll.current
      const edge = area?.getBoundingClientRect()
      if (area && edge) {
        const up = Math.min(1, Math.max(0, (edge.top + EDGE_PX - y) / EDGE_PX))
        const down = Math.min(1, Math.max(0, (y - edge.bottom + EDGE_PX) / EDGE_PX))
        const before = area.scrollTop
        if (up || down) area.scrollTop += (down - up) * EDGE_PX_PER_MS * Math.min(50, now - lastFrame)
        if (area.scrollTop !== before) aim()
      }
      lastFrame = now
      frame = requestAnimationFrame(autoScroll)
    }

    const end = () => {
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', drop)
      window.removeEventListener('pointercancel', abort)
      window.removeEventListener('blur', abort)
      window.removeEventListener('keydown', key, true)
      cancelAnimationFrame(frame)
      document.documentElement.classList.remove('card-dragging')
      stop.current = null
    }

    const settle = (index: number) => {
      const copy = ghost
      ghost = null
      if (!copy) return
      const { grid, cols, rowStart } = latest.current
      const area = grid.current?.getBoundingClientRect()
      const ms = durationFor(200, currentMotion())
      if (!area || currentMotion() !== 'full') { copy.remove(); return }
      const column = isRtl() ? cols - 1 - index % cols : index % cols
      const left = area.left + column * ((area.width + (area.width - cols * box.width) / Math.max(1, cols - 1)) / cols)
      const top = area.top + rowStart(Math.floor(index / cols))
      const slide = play(copy, [{ transform: copy.style.transform }, { transform: 'translate(' + left + 'px,' + top + 'px)' }], ms, { fill: 'forwards' })
      if (!slide) { copy.remove(); return }
      const landed = () => { copy.remove(); setLanding(null) }
      setLanding(index)
      slide.finished.then(landed, landed)
    }

    const abort = () => {
      end()
      settle(from)
      setHeld(null)
    }

    const move = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return
      if (next.buttons === 0) { abort(); return }
      x = next.clientX
      y = next.clientY
      if (!ghost) {
        if (Math.hypot(x - startX, y - startY) < START_PX) return
        if (!latest.current.canDrag()) { end(); return }
        ghost = card.cloneNode(true) as HTMLElement
        ghost.removeAttribute('data-game-id')
        ghost.removeAttribute('tabindex')
        ghost.setAttribute('aria-hidden', 'true')
        ghost.classList.add('card-ghost')
        ghost.style.width = box.width + 'px'
        document.body.append(ghost)
        document.documentElement.classList.add('card-dragging')
        setHeld({ from, to })
        lastFrame = performance.now()
        frame = requestAnimationFrame(autoScroll)
      }
      placeGhost()
      aim()
    }

    const drop = (next: PointerEvent) => {
      if (next.pointerId !== pointerId) return
      const dragged = !!ghost
      end()
      if (!dragged) return
      // The release also fires a click, which would open the game.
      const swallow = (click: MouseEvent) => { click.stopPropagation(); click.preventDefault() }
      window.addEventListener('click', swallow, { capture: true, once: true })
      window.setTimeout(() => window.removeEventListener('click', swallow, true), 0)
      settle(to)
      setHeld(null)
      if (to !== from) latest.current.onDrop(from, to)
    }

    const key = (pressed: KeyboardEvent) => {
      if (!ghost) return
      pressed.preventDefault()
      pressed.stopImmediatePropagation()
      if (pressed.key === 'Escape') abort()
    }

    stop.current = abort
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', drop)
    window.addEventListener('pointercancel', abort)
    window.addEventListener('blur', abort)
    window.addEventListener('keydown', key, true)
  }

  const styleFor = (index: number): CSSProperties | undefined => {
    if (!held) return undefined
    const slot = slotDuringDrag(index, held.from, held.to)
    const { cols, rowStart } = options
    const across = (slot % cols - index % cols) * (isRtl() ? -1 : 1)
    const down = rowStart(Math.floor(slot / cols)) - rowStart(Math.floor(index / cols))
    return { transform: 'translate(calc(' + across + ' * (100% + var(--grid-gap,var(--gap)))),' + down + 'px)' }
  }

  const isHeld = (index: number) => held ? held.from === index : landing === index

  return { start, cancel, styleFor, isHeld }
}
