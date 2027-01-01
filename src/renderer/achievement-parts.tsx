// Small parts shared by the achievements views: error text, icons and the game thumbnail.

import { useState } from 'react'
import { EyeOff, Flame, Trophy } from 'lucide-react'
import { ProviderIcon } from './store-icons'
import { t } from '../shared/i18n'

export const errorText = (reason: unknown, fallback: string) => reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : fallback

export function Icon({ src, locked, masked }: { src: string | null; locked: boolean; masked: boolean }) {
  const [failed, setFailed] = useState(false)
  if (masked) return <span className="ach-icon fallback" aria-hidden="true"><EyeOff size={16} /></span>
  if (!src || failed) return <span className={'ach-icon fallback' + (locked ? ' locked' : '')} aria-hidden="true"><Trophy size={16} /></span>
  return <img className={'ach-icon' + (locked ? ' locked' : '')} src={src} alt="" loading="lazy" decoding="async" width={40} height={40} onError={() => setFailed(true)} />
}

export function HardcoreMark() {
  return <span className="ach-hardcore"><Flame size={14} aria-hidden="true" /> {t('stats.hardcore')}</span>
}

export function GameThumb({ src }: { src: string | null }) {
  const [failed, setFailed] = useState(false)
  if (!src || failed) return <span className="ach-thumb fallback" aria-hidden="true"><ProviderIcon provider="retroachievements" size={16} /></span>
  return <img className="ach-thumb" src={src} alt="" loading="lazy" decoding="async" width={40} height={40} onError={() => setFailed(true)} />
}