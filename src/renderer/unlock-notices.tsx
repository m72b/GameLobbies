// Unlock notices shown when a refresh finds new achievements.

import { useCallback, useEffect, useRef, useState } from 'react'
import { X } from 'lucide-react'
import { NOTICE_MS, dismissNotice, emptyQueue, enqueueNotices, noticeLabel, noticeMeta, type NoticeCard } from '../shared/achievements'
import { HardcoreMark, Icon } from './achievement-parts'
import { ProviderIcon } from './store-icons'
import { t } from '../shared/i18n'

function UnlockCard({ card, onClose, onOpen }: { card: NoticeCard; onClose(key: string): void; onOpen(gameId: string): void }) {
  const [hover, setHover] = useState(false)
  const [focus, setFocus] = useState(false)
  const left = useRef(NOTICE_MS)
  const close = useRef(onClose)
  close.current = onClose
  const paused = hover || focus
  useEffect(() => {
    if (paused) return
    const started = Date.now()
    const timer = window.setTimeout(() => close.current(card.key), left.current)
    return () => { window.clearTimeout(timer); left.current = Math.max(0, left.current - (Date.now() - started)) }
  }, [paused, card.key])
  const body = <>
    <Icon src={card.icon} locked={false} masked={false} />
    <span className="unlock-body">
      <span className="unlock-kicker">{t('stats.achievementUnlocked')}</span>
      <b className="unlock-name">{card.name}</b>
      <span className="unlock-game">{card.gameTitle}</span>
      <span className="unlock-meta"><span><ProviderIcon provider={card.provider} size={12} /> {noticeMeta(card)}</span>{card.hardcore && <HardcoreMark />}</span>
    </span>
  </>
  return <div className="unlock-card" role="status" aria-label={noticeLabel(card)} onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)} onFocus={() => setFocus(true)} onBlur={event => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setFocus(false) }}>
    {card.gameId
      ? <button type="button" className="unlock-main" aria-label={t('stats.openTitle', { title: card.gameTitle })} onClick={() => { const id = card.gameId; onClose(card.key); if (id) onOpen(id) }}>{body}</button>
      : <div className="unlock-main">{body}</div>}
    <button type="button" className="unlock-close" aria-label={t('stats.dismiss')} onClick={() => onClose(card.key)}><X size={16} /></button>
  </div>
}

export function UnlockNotices({ enabled, onOpenGame }: { enabled: boolean; onOpenGame(gameId: string): void }) {
  const [queue, setQueue] = useState(emptyQueue)
  const on = useRef(enabled)
  on.current = enabled
  useEffect(() => window.lobby.achievements.onUnlocked(list => { if (on.current && list.length > 0) setQueue(current => enqueueNotices(current, list)) }), [])
  useEffect(() => { if (!enabled) setQueue(current => current.shown.length || current.queued.length ? { ...current, shown: [], queued: [] } : current) }, [enabled])
  const close = useCallback((key: string) => setQueue(current => dismissNotice(current, key)), [])
  return <div className="unlock-stack">{queue.shown.map(card => <UnlockCard key={card.key} card={card} onClose={close} onOpen={onOpenGame} />)}</div>
}
