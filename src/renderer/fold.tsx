// A section of the game page that folds down to one line. Which ones are open is remembered for every game.

import { useId, useState, type ReactNode } from 'react'
import { ChevronDown } from 'lucide-react'
import { parseFolds, toggleFold } from '../shared/folds'
import './fold.css'

const KEY = 'gameLobby.openSections'
const read = () => { try { return parseFolds(window.localStorage.getItem(KEY)) } catch { return [] } }

export function useFold(name: string) {
  const [open, setOpen] = useState(() => read().includes(name))
  const toggle = () => {
    setOpen(!open)
    try { window.localStorage.setItem(KEY, JSON.stringify(toggleFold(read(), name, !open))) } catch { /* folds again next time */ }
  }
  return { open, toggle }
}

export function FoldHead({ title, summary, open, onToggle, controls, headingId, side, children }: { title: string; summary?: ReactNode; open: boolean; onToggle(): void; controls: string; headingId?: string; side?: boolean; children?: ReactNode }) {
  const Heading = side ? 'h3' : 'h2'
  return <div className="fold-head">
    <Heading id={headingId}>
      <button type="button" className="fold-toggle" aria-expanded={open} aria-controls={controls} onClick={onToggle}>
        <span className="fold-title">{title}</span>
        <span className="fold-summary">{summary}</span>
        <ChevronDown size={16} className="fold-chevron" aria-hidden="true" />
      </button>
    </Heading>
    {children}
  </div>
}

// `before` and `after` stay visible while folded: errors and questions must not be hidden.
export function Fold({ name, title, summary, side, className, busy, action, before, after, children }: { name: string; title: string; summary?: ReactNode; side?: boolean; className?: string; busy?: boolean; action?: ReactNode; before?: ReactNode; after?: ReactNode; children: ReactNode }) {
  const { open, toggle } = useFold(name)
  const id = useId()
  return <section className={'fold' + (side ? ' gp-side-block' : '') + (className ? ' ' + className : '')} aria-labelledby={id} aria-busy={busy || undefined}>
    <FoldHead title={title} summary={summary} open={open} onToggle={toggle} controls={id + 'body'} headingId={id} side={side}>{open && action}</FoldHead>
    {before}
    <div className="fold-body" id={id + 'body'} hidden={!open}>{open && children}</div>
    {after}
  </section>
}
