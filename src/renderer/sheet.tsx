// A panel that slides in from the right over a scrim; focus stays inside and returns on close.
// Render it while `open`: it stays mounted for the slide-out. Focus is taken on first show only, so
// typing is never interrupted.

import { useEffect, useRef, useState, type ReactNode } from 'react'
import { X } from 'lucide-react'
import { currentMotion, durationFor, play } from './motion'
import { isRtl, t } from '../shared/i18n'

const FOCUSABLE = 'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),summary,[tabindex]:not([tabindex="-1"])'
const ENTER_MS = 220
const EXIT_MS = 160

export function Sheet({ open, title, subtitle, onClose, children }: { open: boolean; title: string; subtitle?: string; onClose(): void; children: ReactNode }) {
  const panel = useRef<HTMLDivElement>(null)
  const scrim = useRef<HTMLDivElement>(null)
  const [shown, setShown] = useState(open)
  const restore = useRef<HTMLElement | null>(null)
  const closing = useRef(false)

  useEffect(() => {
    if (open) { setShown(true); closing.current = false }
  }, [open])

  useEffect(() => {
    if (!open || !shown) return
    restore.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    const level = currentMotion()
    const ms = durationFor(ENTER_MS, level)
    if (panel.current) play(panel.current, level === 'full' ? [{ transform: 'translateX(' + (isRtl() ? -28 : 28) + 'px)', opacity: 0 }, { transform: 'none', opacity: 1 }] : [{ opacity: 0 }, { opacity: 1 }], ms)
    if (scrim.current) play(scrim.current, [{ opacity: 0 }, { opacity: 1 }], ms)
    const first = panel.current?.querySelector<HTMLElement>('[data-autofocus]') ?? panel.current?.querySelector<HTMLElement>(FOCUSABLE)
    first?.focus({ preventScroll: true })
    return () => { const back = restore.current; restore.current = null; if (back?.isConnected) back.focus({ preventScroll: true }) }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shown])

  useEffect(() => {
    if (open || !shown || closing.current) return
    closing.current = true
    const level = currentMotion()
    const ms = durationFor(EXIT_MS, level)
    const done = () => setShown(false)
    const slide = panel.current && play(panel.current, level === 'full' ? [{ transform: 'none', opacity: 1 }, { transform: 'translateX(' + (isRtl() ? -20 : 20) + 'px)', opacity: 0 }] : [{ opacity: 1 }, { opacity: 0 }], ms, { fill: 'forwards' })
    if (scrim.current) play(scrim.current, [{ opacity: 1 }, { opacity: 0 }], ms, { fill: 'forwards' })
    if (slide) slide.finished.then(done, done)
    else done()
  }, [open, shown])

  useEffect(() => {
    if (!open) return
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') { event.preventDefault(); event.stopImmediatePropagation(); onClose(); return }
      if (event.key !== 'Tab' || !panel.current) return
      const items = [...panel.current.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(item => item.offsetParent !== null || item === document.activeElement)
      if (!items.length) { event.preventDefault(); return }
      const active = document.activeElement
      const first = items[0]; const last = items[items.length - 1]
      if (!panel.current.contains(active)) { event.preventDefault(); first.focus(); return }
      if (event.shiftKey && active === first) { event.preventDefault(); last.focus() }
      else if (!event.shiftKey && active === last) { event.preventDefault(); first.focus() }
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  }, [open, onClose])

  if (!shown) return null
  return <div className="sheet-root">
    <div className="sheet-scrim" ref={scrim} onMouseDown={onClose} />
    <div className="sheet" ref={panel} role="dialog" aria-modal="true" aria-label={title}>
      <header className="sheet-head">
        <div><h2>{title}</h2>{subtitle && <p>{subtitle}</p>}</div>
        <button type="button" className="sheet-close" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button>
      </header>
      <div className="sheet-body">{children}</div>
    </div>
  </div>
}
