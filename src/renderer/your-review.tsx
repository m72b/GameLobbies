// The review the user writes for a game, under Achievements. Saved on this PC only and shown as plain text.

import { useEffect, useState } from 'react'
import { Copy } from 'lucide-react'
import { MAX_REVIEW_CHARS, withNotes } from '../shared/reviews'
import { firstLine } from '../shared/folds'
import { Fold } from './fold'
import { useAutoText } from './game-notes'
import './game-notes.css'

const save = (gameId: string, text: string) => window.lobby.reviewText.save(gameId, text)

export function YourReview({ gameId }: { gameId: string }) {
  const [saved, setSaved] = useState<{ gameId: string; text: string } | null>(null)
  const [message, setMessage] = useState('')
  useEffect(() => {
    let live = true
    setSaved(null); setMessage('')
    window.lobby.reviewText.get(gameId).then(next => { if (live) setSaved({ gameId, text: next.text }) }).catch(caught => { if (live) setMessage(caught instanceof Error ? caught.message : 'Could not load your review') })
    return () => { live = false }
  }, [gameId])
  const loaded = saved?.gameId === gameId
  const { text, edit, change, blur, state, error } = useAutoText(gameId, loaded, saved?.text ?? '', save)
  const copyNotes = async () => {
    setMessage('')
    try {
      const { notes } = await window.lobby.notes.get(gameId)
      change(written => {
        const next = withNotes(written, notes)
        if (!notes.trim()) setMessage('You have no notes for this game yet.')
        else if (next.length > MAX_REVIEW_CHARS) setMessage('Your notes don’t fit: a review can be at most ' + MAX_REVIEW_CHARS.toLocaleString() + ' characters.')
        else return next
        return null
      })
    } catch (caught) { setMessage(caught instanceof Error ? caught.message : 'Could not read your notes') }
  }
  return <Fold name="review" title="Your review" summary={firstLine(text) || (loaded ? 'None' : '')} after={(error || message) && <div className="form-error" role="alert">{error || message}</div>}
    action={<button type="button" className="secondary-button" disabled={!loaded} onClick={() => void copyNotes()}><Copy size={16} /> Copy from my notes</button>}>
    <textarea className="yn-notes" value={text} maxLength={MAX_REVIEW_CHARS} rows={8} disabled={!loaded} placeholder="What did you think of it?" aria-label="Your review" onChange={event => edit(event.target.value)} onBlur={blur} />
    <div className="yn-hint">
      <span role="status">{state === 'saving' ? 'Saving…' : state === 'saved' ? 'Saved' : 'Kept only on this PC'}</span>
      <span>{text.length} / {MAX_REVIEW_CHARS}</span>
    </div>
  </Fold>
}
