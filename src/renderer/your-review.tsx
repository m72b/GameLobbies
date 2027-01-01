// The review the user writes for a game, under Achievements. Saved on this PC only and shown as plain text.

import { useEffect, useState } from 'react'
import { Copy } from 'lucide-react'
import { MAX_REVIEW_CHARS, withNotes } from '../shared/reviews'
import { firstLine } from '../shared/folds'
import { Fold } from './fold'
import { inOrder, useAutoText } from './game-notes'
import { t } from '../shared/i18n'
import './game-notes.css'

const save = (gameId: string, text: string) => window.lobby.reviewText.save(gameId, text)

export function YourReview({ gameId, libraryVersion }: { gameId: string; libraryVersion: number }) {
  const [saved, setSaved] = useState<{ gameId: string; text: string; load: number } | null>(null)
  const [message, setMessage] = useState('')
  useEffect(() => { setSaved(null); setMessage('') }, [gameId])
  useEffect(() => {
    let live = true
    inOrder(() => window.lobby.reviewText.get(gameId)).then(next => { if (live) setSaved(before => ({ gameId, text: next.text, load: (before?.load ?? 0) + 1 })) }).catch(caught => { if (!live) return; setSaved(null); setMessage(caught instanceof Error ? caught.message : t('game.reviewLoadFailed')) })
    return () => { live = false }
  }, [gameId, libraryVersion])
  const loaded = saved?.gameId === gameId
  const { text, edit, change, blur, state, error } = useAutoText(gameId, loaded ? saved.load : 0, saved?.text ?? '', save)
  const copyNotes = async () => {
    setMessage('')
    try {
      const { notes } = await window.lobby.notes.get(gameId)
      change(written => {
        const next = withNotes(written, notes)
        if (!notes.trim()) setMessage(t('game.noNotesYet'))
        else if (next.length > MAX_REVIEW_CHARS) setMessage(t('game.notesDontFit', { max: MAX_REVIEW_CHARS }))
        else return next
        return null
      })
    } catch (caught) { setMessage(caught instanceof Error ? caught.message : t('game.notesReadFailed')) }
  }
  return <Fold name="review" title={t('game.yourReview')} summary={firstLine(text) || (loaded ? t('common.none') : '')} after={(error || message) && <div className="form-error" role="alert">{error || message}</div>}
    action={<button type="button" className="secondary-button" disabled={!loaded} onClick={() => void copyNotes()}><Copy size={16} /> {t('game.copyFromNotes')}</button>}>
    <textarea className="yn-notes" value={text} maxLength={MAX_REVIEW_CHARS} rows={8} disabled={!loaded} placeholder={t('game.reviewPlaceholder')} aria-label={t('game.yourReview')} onChange={event => edit(event.target.value)} onBlur={blur} />
    <div className="yn-hint">
      <span role="status">{state === 'saving' ? t('common.saving') : state === 'saved' ? t('common.saved') : t('game.keptOnPc')}</span>
      <span>{text.length} / {MAX_REVIEW_CHARS}</span>
    </div>
  </Fold>
}
