// Corner notices for save backups, styled like the achievement unlock notices.
// A "saved" notice closes itself after a few seconds (paused on hover or focus); failed and delayed ones stay until dismissed.

import { useCallback, useEffect, useRef, useState } from 'react'
import { CircleCheck, Clock, TriangleAlert, X } from 'lucide-react'
import { SAVED_NOTICE_MS, addNotice, noticeKicker, noticeLabel, noticeSticky, removeNotice, type NoticeCard } from '../shared/save-backups'
import { t } from '../shared/i18n'
import './save-backups.css'

const icons = { saved: CircleCheck, failed: TriangleAlert, deferred: Clock }

function NoticeItem({ card, onClose, onOpen }: { card: NoticeCard; onClose(key: string): void; onOpen(gameId: string): void }) {
  const [hover, setHover] = useState(false)
  const [focus, setFocus] = useState(false)
  const left = useRef(SAVED_NOTICE_MS)
  const close = useRef(onClose)
  close.current = onClose
  const paused = hover || focus
  const sticky = noticeSticky(card.kind)
  useEffect(() => {
    if (sticky || paused) return
    const started = Date.now()
    const timer = window.setTimeout(() => close.current(card.key), left.current)
    return () => { window.clearTimeout(timer); left.current = Math.max(0, left.current - (Date.now() - started)) }
  }, [paused, sticky, card.key])
  const Icon = icons[card.kind]
  return <div className={'unlock-card sb-notice ' + card.kind} role={card.kind === 'saved' ? 'status' : 'alert'} aria-label={noticeLabel(card)}
    onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)} onFocus={() => setFocus(true)} onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setFocus(false) }}>
    <button type="button" className="unlock-main" aria-label={t('saves.openNotice', { title: card.title })} onClick={() => { onClose(card.key); onOpen(card.gameId) }}>
      <span className="sb-notice-icon"><Icon size={16} aria-hidden="true" /></span>
      <span className="unlock-body">
        <span className="unlock-kicker">{noticeKicker(card.kind)}</span>
        <b className="unlock-name">{card.title}</b>
        <span className="unlock-game">{card.message}</span>
      </span>
    </button>
    <button type="button" className="unlock-close" aria-label={t('saves.dismiss')} onClick={() => onClose(card.key)}><X size={16} /></button>
  </div>
}

export function SaveBackupNotices({ onOpenGame }: { onOpenGame(gameId: string): void }) {
  const [cards, setCards] = useState<NoticeCard[]>([])
  const count = useRef(0)
  useEffect(() => window.lobby.saveBackups.onNotice(notice => setCards(current => addNotice(current, notice, 'sb' + ++count.current))), [])
  const close = useCallback((key: string) => setCards(current => removeNotice(current, key)), [])
  return <div className="unlock-stack">{cards.map(card => <NoticeItem key={card.key} card={card} onClose={close} onOpen={onOpenGame} />)}</div>
}
