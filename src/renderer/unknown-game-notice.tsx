import { useEffect, useMemo, useState } from 'react'
import { CloudDownload, Gamepad2, Plus, X } from 'lucide-react'
import type { AddedLocalGame, UnknownGame } from '../shared/types'
import { moreText, neverAskNotice, pickUnknownGame, unknownGameText } from '../shared/unknown-games'

/** How often and how many times the list is read after a scan, before saying it found nothing. */
const CLAIM_CHECK_MS = 1000
const CLAIM_CHECKS = 8

/**
 * Offers to add a PC game that is being played but is not in the library. One entry at a time
 * (the running one first, then the longest played). The list comes from the backend: loaded at
 * startup and kept current by `unknownGames.onChanged`.
 */
export function UnknownGameNotice({ enabled, scanning, say, onAdded, onScan }: {
  /** `suggestUnknownGames` with tracking and outside-launch detection on. */
  enabled: boolean
  scanning: boolean
  say(text: string): void
  /** The library after an add; the page is not changed. */
  onAdded(result: AddedLocalGame): void
  /** App's library scan. Resolves when it is finished (it reports its own errors). */
  onScan(): Promise<void>
}) {
  const [list, setList] = useState<UnknownGame[]>([])
  const [busy, setBusy] = useState(false)
  // Store entries a scan was run for and that are still listed afterwards.
  const [missed, setMissed] = useState<string[]>([])
  // Added here. The backend still lists an entry until its next check counts the time played.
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
      say('Added ' + (result.games.find(item => item.id === result.gameId)?.title ?? game.title))
    } catch (error) { fail(error, 'Could not add the game') }
    finally { setBusy(false) }
  }
  const scan = async () => {
    setBusy(true)
    try {
      await onScan()
      // A game the scan found leaves the list at the backend's next check, a few seconds later.
      let next = await window.lobby.unknownGames.list()
      for (let check = 0; check < CLAIM_CHECKS && next.some(item => item.id === game.id); check++) {
        await new Promise(resolve => window.setTimeout(resolve, CLAIM_CHECK_MS))
        next = await window.lobby.unknownGames.list()
      }
      setList(next)
      if (next.some(item => item.id === game.id)) setMissed(current => [...current.filter(id => id !== game.id), game.id])
    } catch (error) { fail(error, 'Library scan failed') }
    finally { setBusy(false) }
  }
  const dismiss = async (forever: boolean) => {
    setBusy(true)
    try {
      setList(await window.lobby.unknownGames.dismiss(game.id, forever))
      if (forever) say(neverAskNotice(game.title))
    } catch (error) { fail(error, 'Could not save that') }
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
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void dismiss(true)}>Not a game</button>
        {more > 0 && <small className="unknown-notice-more">{moreText(more)}</small>}
      </div>
    </div>
    <button type="button" className="update-notice-close" title="Not now" aria-label={'Not now: ' + game.title} disabled={busy} onClick={() => void dismiss(false)}><X size={16} strokeWidth={1.5} /></button>
  </div>
}
