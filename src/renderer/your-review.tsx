// The review the user writes for a game, under Achievements. It saves itself on this PC and is shown as
// plain text. It goes to Backloggd only with Save and send, and is read there only with Refresh.

import { useCallback, useEffect, useRef, useState } from 'react'
import { Copy, ExternalLink, RefreshCw } from 'lucide-react'
import type { BackloggdReview, BackloggdStatus } from '../shared/types'
import { MAX_REVIEW_CHARS, withNotes } from '../shared/reviews'
import { formatWhen, pageLink } from '../shared/backloggd'
import { notYetKey, reviewOnItsWay, reviewState, reviewText, waitingSend } from '../shared/backloggd-fields'
import { firstLine } from '../shared/folds'
import { Fold } from './fold'
import { ReviewText, readLog } from './backloggd-fields'
import { inOrder, useAutoText } from './game-notes'
import { formatDate, formatTime } from './format'
import { t } from '../shared/i18n'
import './game-notes.css'

const errorText = (caught: unknown, fallback: string) => caught instanceof Error ? caught.message : fallback

/** The spoiler mark of each review shown so far. `pending`: set by the user and not saved yet. */
type Marks = Map<string, { value: boolean; pending: boolean }>

export function YourReview({ gameId, libraryVersion, backloggd }: { gameId: string; libraryVersion: number; backloggd: { page: string; status: BackloggdStatus | null } | null }) {
  const [saved, setSaved] = useState<{ gameId: string; text: string; load: number } | null>(null)
  const [message, setMessage] = useState('')
  const [spoilers, setSpoilers] = useState(false)
  const [updatedAt, setUpdatedAt] = useState<number | null>(null)
  const marks = useRef<Marks>(new Map())
  useEffect(() => { setSaved(null); setMessage(''); setSpoilers(false); setUpdatedAt(null) }, [gameId])
  useEffect(() => {
    let live = true
    inOrder(() => window.lobby.reviewText.get(gameId)).then(next => {
      if (!live) return
      setSaved(before => ({ gameId, text: next.text, load: (before?.load ?? 0) + 1 }))
      setUpdatedAt(before => before === null || next.updatedAt === null ? next.updatedAt ?? before : Math.max(before, next.updatedAt))
      if (!marks.current.get(gameId)?.pending) { marks.current.set(gameId, { value: next.spoilers, pending: false }); setSpoilers(next.spoilers) }
    }).catch(caught => { if (!live) return; setSaved(null); setMessage(errorText(caught, t('game.reviewLoadFailed'))) })
    return () => { live = false }
  }, [gameId, libraryVersion])
  const loaded = saved?.gameId === gameId
  // The mark travels with the text it belongs to, also when another game is shown before it is saved.
  const save = useCallback(async (id: string, value: string) => {
    const mark = marks.current.get(id)
    await window.lobby.reviewText.save(id, value, mark?.value)
    if (mark) mark.pending = false
  }, [])
  const auto = useAutoText(gameId, loaded ? saved.load : 0, saved?.text ?? '', save)
  const { text, blur, state, error } = auto
  const edit = (value: string) => { setUpdatedAt(Date.now()); auto.edit(value) }
  const mark = (value: boolean) => { marks.current.set(gameId, { value, pending: true }); setSpoilers(value); edit(text) }
  const replace = (value: string, withSpoilers: boolean) => { marks.current.set(gameId, { value: withSpoilers, pending: true }); setSpoilers(withSpoilers); edit(value) }
  const copyNotes = async () => {
    setMessage('')
    try {
      const { notes } = await window.lobby.notes.get(gameId)
      auto.change(written => {
        const next = withNotes(written, notes)
        if (!notes.trim()) setMessage(t('game.noNotesYet'))
        else if (next.length > MAX_REVIEW_CHARS) setMessage(t('game.notesDontFit', { max: MAX_REVIEW_CHARS }))
        else { setUpdatedAt(Date.now()); return next }
        return null
      })
    } catch (caught) { setMessage(errorText(caught, t('game.notesReadFailed'))) }
  }

  const seen = useSeenReview(gameId, backloggd?.status ?? null, !!backloggd)
  const [conflictAt, setConflictAt] = useState<number | null>(null)
  useEffect(() => { setConflictAt(null) }, [gameId])
  const sides = reviewState({ text, spoilers, updatedAt }, seen, conflictAt)
  const found = loaded && sides.sync === 'differs' && seen ? seen.seenAt : null
  useEffect(() => { if (found !== null) setConflictAt(found) }, [found])
  const short = !backloggd || !loaded || sides.sync === 'none' ? '' : sides.sync === 'same' ? t('accounts.blOnBackloggd') : t(notYetKey(seen))

  return <Fold name="review" title={t('game.yourReview')} summary={(firstLine(text) || (loaded ? t('common.none') : '')) + (short && reviewText(text) ? ' · ' + short : '')} after={(error || message) && <div className="form-error" role="alert">{error || message}</div>}
    action={<button type="button" className="secondary-button" disabled={!loaded} onClick={() => void copyNotes()}><Copy size={16} /> {t('game.copyFromNotes')}</button>}>
    <textarea className="yn-notes" value={text} maxLength={MAX_REVIEW_CHARS} rows={8} disabled={!loaded} placeholder={t('game.reviewPlaceholder')} aria-label={t('game.yourReview')} onChange={event => edit(event.target.value)} onBlur={blur} />
    <div className="yn-hint">
      <span role="status">{state === 'saving' ? t('common.saving') : state === 'saved' ? t('common.saved') : backloggd ? '' : t('game.keptOnPc')}</span>
      <span>{text.length} / {MAX_REVIEW_CHARS}</span>
    </div>
    <label className="yn-spoilers"><input type="checkbox" checked={spoilers} disabled={!loaded || !text.trim()} onChange={event => mark(event.target.checked)} /> {t('accounts.blSpoilers')}</label>
    {backloggd && loaded && <OnBackloggd key={gameId} gameId={gameId} page={backloggd.page} status={backloggd.status} text={text} spoilers={spoilers} seen={seen} sides={sides} save={save} onUse={replace} />}
  </Fold>
}

/** The review as Backloggd last had it, from this PC. It is looked up again whenever a visit ends. */
function useSeenReview(gameId: string, status: BackloggdStatus | null, active: boolean) {
  const [seen, setSeen] = useState<{ gameId: string; review: BackloggdReview | null } | null>(null)
  useEffect(() => {
    if (!active) { setSeen(null); return }
    let live = true
    window.lobby.backloggd.review(gameId).then(review => { if (live) setSeen({ gameId, review }) }).catch(() => undefined)
    return () => { live = false }
  }, [gameId, status, active])
  return seen?.gameId === gameId ? seen.review : null
}

function OnBackloggd({ gameId, page, status, text, spoilers, seen, sides, save, onUse }: {
  gameId: string; page: string; status: BackloggdStatus | null; text: string; spoilers: boolean; seen: BackloggdReview | null
  sides: ReturnType<typeof reviewState>; save(gameId: string, text: string): Promise<void>; onUse(text: string, spoilers: boolean): void
}) {
  const [busy, setBusy] = useState<'read' | 'send' | null>(null)
  const [note, setNote] = useState('')
  const [problem, setProblem] = useState('')
  const live = useRef(true)
  useEffect(() => { live.current = true; return () => { live.current = false } }, [])
  const link = pageLink(page)
  const sends = status?.sends ?? []
  const onItsWay = reviewOnItsWay(sends, gameId)
  const work = async (kind: 'read' | 'send', job: () => Promise<void>, fallback: string) => {
    setBusy(kind); setNote(''); setProblem('')
    try { await job() } catch (caught) { if (live.current) setProblem(errorText(caught, fallback)) }
    finally { if (live.current) setBusy(null) }
  }
  const refresh = () => work('read', async () => {
    const view = await readLog(gameId)
    if (!live.current || view.read === 'read') return
    setNote([view.message, view.waitUntil !== undefined && view.waitUntil > Date.now() ? t('accounts.blRefreshWait', { time: formatWhen(view.waitUntil) }) : ''].filter(Boolean).join(' '))
  }, t('accounts.blReadFailed'))
  const send = () => work('send', async () => {
    await inOrder(() => save(gameId, text))
    await window.lobby.backloggd.sendFields(gameId, { review: { text: reviewText(text), spoilers } }, seen ? { review: { text: seen.text, spoilers: seen.spoilers } } : {})
  }, t('accounts.blSendFailed'))
  const empty = !text.trim()
  const when = seen ? formatDate(seen.seenAt) + ' · ' + formatTime(seen.seenAt) : ''
  const choose = sides.choose && !!seen && !onItsWay
  return <div className="blr">
    <p role="status">{onItsWay ? t('accounts.blReviewOnWay') : sides.sync === 'same' ? t('accounts.blReviewSame') : sides.sync === 'none' || choose ? '' : t(notYetKey(seen))}</p>
    {seen && <p className="muted-text">{!reviewText(seen.text) ? t('accounts.blReviewEmpty', { when }) : seen.source === 'sent' ? t('accounts.blReviewSent', { when }) : t('accounts.blReviewSeen', { when })}</p>}
    {choose && <>
      <p>{t('accounts.blReviewDiffers')}</p>
      <div className="blr-sides">
        {!empty && <ReviewText label={t('accounts.blReviewYours')} review={{ text, spoilers }} />}
        <ReviewText label={t('accounts.blReviewTheirs')} review={seen} />
      </div>
    </>}
    {!choose && seen && sides.replaces && <details className="blf-texts"><summary>{t('accounts.blReviewTheirs')}</summary><ReviewText label={t('accounts.blReviewTheirs')} review={seen} /></details>}
    {!empty && sides.sync !== 'same' && !onItsWay && <p className="muted-text">{t('accounts.blReviewGoesPublic')}{sides.replaces && ' ' + t('accounts.blReviewReplaces')}{waitingSend(sends, gameId) && ' ' + t('accounts.blReplacesWaiting')}</p>}
    <div className="account-actions">
      {!empty && sides.sync !== 'same' && !onItsWay && <button type="button" className="primary-button" disabled={busy !== null} onClick={() => void send()}>{choose ? t('accounts.blKeepMine') : t('accounts.blSaveSend')}</button>}
      {choose && <button type="button" className="secondary-button" disabled={busy !== null} onClick={() => onUse(seen.text, seen.spoilers)}>{t('accounts.blUseTheirs')}</button>}
      <button type="button" className="secondary-button" disabled={busy !== null} title={t('accounts.blRefreshTitle')} onClick={() => void refresh()}><RefreshCw size={16} /> {t('common.refresh')}</button>
      {link && <a className="external-link" href={link} title={t('accounts.blOpensGame')}>{t('accounts.blOpenOn')} <ExternalLink size={16} /></a>}
    </div>
    {busy === 'read' && <p className="muted-text" role="status">{t('accounts.blReading')}</p>}
    {note && <p className="muted-text" role="status">{note}</p>}
    {problem && <div className="form-error" role="alert">{problem}</div>}
  </div>
}
