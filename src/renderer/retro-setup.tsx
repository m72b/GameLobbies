// RetroAchievements account form.

import { useEffect, useState } from 'react'
import { Check, RefreshCw, X } from 'lucide-react'
import type { RetroStatus } from '../shared/types'
import { RETRO_DOCS_URL, RETRO_KEY_URL, matchingText } from '../shared/achievements'
import { retroSummary } from '../shared/api-keys'
import { cleanPaste } from './igdb-setup'

export function retroKeyHint(value: string): string | null {
  const v = cleanPaste(value)
  if (!v) return null
  if (!/^[A-Za-z0-9]{16,64}$/.test(v)) return 'This does not look like a Web API key. You can still save it and use Test connection.'
  return null
}

export function RetroSetup({ status, busy, testing, refreshing, error, onSave, onTest, onRemove, onEnabled, onRefresh }: {
  status: RetroStatus
  busy: boolean
  testing: boolean
  refreshing: boolean
  error: string
  onSave(username: string, key: string): Promise<boolean>
  onTest(): Promise<void>
  onRemove(): Promise<void>
  onEnabled(enabled: boolean): Promise<void>
  onRefresh(): Promise<void>
}) {
  const [username, setUsername] = useState(status.username ?? '')
  const [key, setKey] = useState('')
  const [confirming, setConfirming] = useState(false)
  useEffect(() => { setUsername(status.username ?? '') }, [status.username])
  const keyHint = retroKeyHint(key)
  const name = cleanPaste(username)
  const canSave = !!name && (status.keySet || !!cleanPaste(key))
  const progress = matchingText(status.matching)
  const saved = status.keySet && !!status.username
  const save = async () => { if (await onSave(name, cleanPaste(key))) setKey('') }
  const remove = async () => { setConfirming(false); await onRemove(); setKey('') }
  return <div className="retro-key">
    <p className="muted-text">With your RetroAchievements username and Web API key, GameLobbies shows the official achievements for your ROM games and the progress you have recorded. The key is encrypted by Windows and is not shown again.</p>
    <p className="muted-text">Only your username, your key and game numbers are sent to retroachievements.org. ROM files are never uploaded. They are only read on this PC to tell which game they are.</p>
    <ol className="igdb-steps">
      <li>Sign in at retroachievements.org and copy your Web API key from your <a className="external-link inline" href={RETRO_KEY_URL}>settings page</a>.</li>
      <li>Read the <a className="external-link inline" href={RETRO_DOCS_URL}>official API instructions</a> if you need help finding it.</li>
    </ol>
    <form className="igdb-form" onSubmit={event => { event.preventDefault(); if (canSave) void save() }}>
      <label className="field-label">RetroAchievements username
        <input type="text" value={username} onChange={event => setUsername(event.target.value)} onBlur={() => setUsername(cleanPaste(username))} placeholder="Your username" autoComplete="off" spellCheck={false} maxLength={64} />
      </label>
      <label className="field-label">Web API key
        <input type="password" value={key} onChange={event => setKey(event.target.value)} onBlur={() => setKey(cleanPaste(key))} placeholder={status.keySet ? 'Saved \u00b7 enter a new key to replace it' : 'Paste your Web API key'} autoComplete="new-password" spellCheck={false} maxLength={128} aria-invalid={!!keyHint} aria-describedby={keyHint ? 'retro-key-hint' : undefined} />
      </label>
      {keyHint && <div className="igdb-hint" id="retro-key-hint" role="status">{keyHint}</div>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="settings-actions">
        <button className="secondary-button" disabled={busy || !canSave}>{busy ? 'Working\u2026' : 'Save'}</button>
        <button type="button" className="secondary-button" disabled={!saved || testing || busy} onClick={() => void onTest()}>{testing ? 'Testing\u2026' : 'Test connection'}</button>
        {(status.keySet || status.username) && (confirming
          ? <span className="confirm-group"><span>Remove the key and stop showing RetroAchievements?</span><button type="button" className="secondary-button danger" disabled={busy} onClick={() => void remove()}>Remove</button><button type="button" className="secondary-button" onClick={() => setConfirming(false)}>Cancel</button></span>
          : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>Remove</button>)}
      </div>
    </form>
    <div className="toggle-row"><div><b>Use RetroAchievements</b><small>Turn off to stop all requests. Your saved key and saved progress are kept.</small></div><input type="checkbox" aria-label="Use RetroAchievements" checked={status.enabled} disabled={!saved || busy} onChange={event => void onEnabled(event.target.checked)} /></div>
    <div className="settings-actions">
      <button type="button" className="secondary-button" disabled={!saved || !status.enabled || refreshing} onClick={() => void onRefresh()}><RefreshCw size={16} className={refreshing ? 'ach-spin' : undefined} aria-hidden="true" /> {refreshing ? 'Refreshing\u2026' : 'Refresh progress'}</button>
    </div>
    <div className="sgdb-status-row retro-key-state" role="status">
      <span className="sgdb-status">{retroSummary(status).label}</span>
      {progress && <span className="sgdb-status">{progress}</span>}
      {status.last && <span className={'sgdb-test ' + (status.last.ok ? 'ok' : 'fail')}>{status.last.ok ? <Check size={14} strokeWidth={1.5} /> : <X size={14} strokeWidth={1.5} />} {status.last.message}{status.last.checkedAt ? ' \u00b7 ' + new Date(status.last.checkedAt).toLocaleString() : ''}</span>}
    </div>
  </div>
}
