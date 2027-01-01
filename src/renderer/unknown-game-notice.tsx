// The notice that offers to add a program noticed as a game.

import { useEffect, useMemo, useState } from 'react'
import { CloudDownload, Gamepad2, Plus, X } from 'lucide-react'
import type { AddedLocalGame, UnknownGame } from '../shared/types'
import { moreText, neverAskNotice, pickUnknownGame, unknownGameText } from '../shared/unknown-games'
import { t } from '../shared/i18n'

const CLAIM_CHECK_MS = 1000
const CLAIM_CHECKS = 8

export function UnknownGameNotice({ enabled, scanning, say, onAdded, onScan }: {
  enabled: boolean
  scanning: boolean
  say(text: string): void
  onAdded(result: AddedLocalGame): void
  onScan(): Promise<void>
}) {
  const [list, setList] = useState<UnknownGame[]>([])
  const [busy, setBusy] = useState(false)
  const [missed, setMissed] = useState<string[]>([])
  const [added, setAdded] = useState<string[]>([])

  useEffect(() => {
    if (!enabled) { setList([]); return }
    let live = true
    void window.lobby.unknownGames.list().then(next => { if (live) setList(next) }).catch(() => undefined)
    const off = window.lobby.unknownGames.onChanged(next => { if (live) setList(next) })
    return () => { live = false; off() }
  }, [enabled])

  const picked = useMemo(() => enabled ? pickUnknownGame(list.filter(item => !added.includes(item.id))) : null, [enabled, list, added])
  if (!picked) return null
  const { game, more } = picked
  const text = unknownGameText(game, missed.includes(game.id))
  const fail = (error: unknown, fallback: string) => say(error instanceof Error ? error.message : fallback)

  const add = async () => {
    setBusy(true)
    try {
      const result = await window.lobby.unknownGames.add(game.id)
      if (!result) return
      setAdded(current => [...current, game.id])
      onAdded(result)
      say(t('app.addedTitle', { title: result.games.find(item => item.id === result.gameId)?.title ?? game.title }))
    } catch (error) { fail(error, t('app.couldNotAddGame')) }
    finally { setBusy(false) }
  }
  const scan = async () => {
    setBusy(true)
    try {
      await onScan()
      let next = await window.lobby.unknownGames.list()
      for (let check = 0; check < CLAIM_CHECKS && next.some(item => item.id === game.id); check++) {
        await new Promise(resolve => window.setTimeout(resolve, CLAIM_CHECK_MS))
        next = await window.lobby.unknownGames.list()
      }
      setList(next)
      if (next.some(item => item.id === game.id)) setMissed(current => [...current.filter(id => id !== game.id), game.id])
    } catch (error) { fail(error, t('app.libraryScanFailed')) }
    finally { setBusy(false) }
  }
  const dismiss = async (forever: boolean) => {
    setBusy(true)
    try {
      setList(await window.lobby.unknownGames.dismiss(game.id, forever))
      if (forever) say(neverAskNotice(game.title))
    } catch (error) { fail(error, t('app.couldNotSaveThat')) }
    finally { setBusy(false) }
  }

  const mainBusy = busy || (text.action === 'scan' && scanning)
  return <div className="unknown-notice" role="status" aria-live="polite" title={game.exe}>
    <Gamepad2 size={16} strokeWidth={1.5} aria-hidden="true" className="unknown-notice-icon" />
    <div className="unknown-notice-body">
      <b>{text.heading}</b>
      <span>{text.detail}</span>
      <div className="unknown-notice-actions">
        <button type="button" className="primary-button" disabled={mainBusy} onClick={() => void (text.action === 'scan' ? scan() : add())}>
          {text.action === 'scan' ? <CloudDownload size={16} strokeWidth={1.5} aria-hidden="true" /> : <Plus size={16} strokeWidth={1.5} aria-hidden="true" />}
          {text.actionLabel}
        </button>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void dismiss(true)}>{t('app.notAGame')}</button>
        {more > 0 && <small className="unknown-notice-more">{moreText(more)}</small>}
      </div>
    </div>
    <button type="button" className="update-notice-close" title={t('common.notNow')} aria-label={t('app.notNowTitle', { title: game.title })} disabled={busy} onClick={() => void dismiss(false)}><X size={16} strokeWidth={1.5} /></button>
  </div>
}
