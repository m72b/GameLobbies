// Controller support badge and details on the game page.

import { useCallback, useEffect, useRef, useState } from 'react'
import { Gamepad2 } from 'lucide-react'
import { MAX_INPUT_NOTES_CHARS, MAX_PREFERRED_CHARS } from '../shared/notes-types'
import type { ControllerSupport, GameInput } from '../shared/notes-types'
import { Fold } from './fold'
import { inOrder } from './game-notes'
import { t } from '../shared/i18n'
import './game-notes.css'

const none: GameInput = { support: 'unknown', supportSource: '', preferred: '', notes: '', updatedAt: 0, steamCheckedAt: 0 }
export const SUPPORT_LABELS: Record<ControllerSupport, string> = {
  get full() { return t('game.ctrlFull') },
  get partial() { return t('game.ctrlPartial') },
  get none() { return t('game.ctrlNone') },
  get unknown() { return t('game.ctrlUnknown') }
}
const SHORT_LABELS: Record<ControllerSupport, string> = {
  get full() { return t('game.ctrlShortFull') },
  get partial() { return t('game.ctrlShortPartial') },
  get none() { return t('game.ctrlShortNone') },
  get unknown() { return t('common.unknown') }
}
const CONTROLLERS = ['Xbox', 'PlayStation', 'Switch Pro', 'Steam Controller', 'Keyboard & mouse', 'Other'] // i18n-same

export function useGameInput(gameId: string, libraryVersion: number) {
  const [input, setInput] = useState<GameInput>(none)
  const [loaded, setLoaded] = useState(false)
  const edited = useRef(false)
  const unsaved = useRef(false)
  useEffect(() => {
    let live = true
    edited.current = false; unsaved.current = false
    setInput(none); setLoaded(false)
    window.lobby.notes.refreshInput(gameId).then(next => { if (live && !edited.current) setInput(next) }).catch(() => {})
    return () => { live = false }
  }, [gameId])
  // Read again when the library changes, as linking and unlinking move these details between games.
  useEffect(() => {
    let live = true
    inOrder(() => window.lobby.notes.getInput(gameId)).then(next => { if (live) { if (!unsaved.current) setInput(next); setLoaded(true) } }).catch(() => { if (live) setLoaded(false) })
    return () => { live = false }
  }, [gameId, libraryVersion])
  return { input, setInput, loaded, edited, unsaved }
}

export type GameInputState = ReturnType<typeof useGameInput>

export function ControllerBadge({ input }: { input: GameInput }) {
  if (input.support !== 'full' && input.support !== 'partial') return null
  const label = input.support === 'full' ? t('game.ctrlShortFull') : t('game.ctrlShortPartial')
  return <div className={'yn-badge ' + input.support} title={input.supportSource === 'steam' ? t('game.ctrlFromSteam', { label: SUPPORT_LABELS[input.support] }) : SUPPORT_LABELS[input.support]}>
    <Gamepad2 size={16} /> <span>{t('game.ctrlBadge', { label })}</span>
  </div>
}

export function ControllerBlock({ gameId, state }: { gameId: string; state: GameInputState }) {
  const { input, setInput, loaded, edited, unsaved } = state
  const [error, setError] = useState('')
  const [saved, setSaved] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  const pending = useRef<{ gameId: string; value: GameInput } | null>(null)
  useEffect(() => { setError(''); setSaved(false) }, [gameId])

  const flush = useCallback(() => {
    window.clearTimeout(timer.current)
    const job = pending.current
    if (!job) return
    pending.current = null
    inOrder(() => window.lobby.notes.saveInput(job.gameId, { support: job.value.support, preferred: job.value.preferred, notes: job.value.notes }))
      .then(next => { if (!pending.current) unsaved.current = false; setInput(prev => pending.current ? prev : { ...prev, supportSource: next.supportSource, support: next.support }); setError(''); setSaved(true) })
      .catch(e => { setError(e instanceof Error ? e.message : t('game.couldNotSave')); setSaved(false) })
  }, [setInput, unsaved])
  useEffect(() => flush, [gameId, flush])

  const change = (patch: Partial<GameInput>) => {
    edited.current = true; unsaved.current = true
    setSaved(false)
    const value = { ...input, ...patch }
    if (patch.support !== undefined) value.supportSource = patch.support === 'unknown' ? '' : 'user'
    setInput(value)
    pending.current = { gameId, value }
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(flush, patch.support !== undefined ? 0 : 800)
  }

  const source = input.supportSource === 'steam' ? t('game.fromSteam') : input.supportSource === 'user' ? t('game.setByYou') : ''
  return <Fold side name="controller" title={t('game.controller')} summary={SHORT_LABELS[input.support]} after={error && <div className="form-error" role="alert">{error}</div>}>
    <div className="yn-fields">
      <label>{t('game.support')}
        <select value={input.support} disabled={!loaded} onChange={event => change({ support: event.target.value as ControllerSupport })}>
          <option value="unknown">{t('game.ctrlUnknown')}</option>
          <option value="full">{t('game.ctrlShortFull')}</option>
          <option value="partial">{t('game.ctrlShortPartial')}</option>
          <option value="none">{t('game.ctrlNone')}</option>
        </select>
      </label>
      {source && <small className="muted-text">{source}{input.supportSource === 'user' && ' · ' + t('game.steamWontChange')}</small>}
      <label>{t('game.preferredController')}
        <input list="yn-controllers" value={input.preferred} maxLength={MAX_PREFERRED_CHARS} disabled={!loaded} placeholder={t('game.preferredPlaceholder')} onChange={event => change({ preferred: event.target.value })} />
        <datalist id="yn-controllers">{CONTROLLERS.map(name => <option key={name} value={name} />)}</datalist>
      </label>
      <label>{t('game.inputNotes')}
        <textarea value={input.notes} rows={3} maxLength={MAX_INPUT_NOTES_CHARS} disabled={!loaded} placeholder={t('game.inputNotesPlaceholder')} onChange={event => change({ notes: event.target.value })} />
      </label>
      <small className="muted-text" role="status">{saved ? t('common.saved') : ''}</small>
    </div>
  </Fold>
}
