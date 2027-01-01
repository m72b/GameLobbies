// RetroAchievements account form.

import { useEffect, useState } from 'react'
import { Check, RefreshCw, X } from 'lucide-react'
import type { RetroStatus } from '../shared/types'
import { RETRO_DOCS_URL, RETRO_KEY_URL, matchingText } from '../shared/achievements'
import { retroSummary } from '../shared/api-keys'
import { cleanPaste } from './igdb-setup'
import { dateLocale, t } from '../shared/i18n'
import { T } from './language'

export function retroKeyHint(value: string): string | null {
  const v = cleanPaste(value)
  if (!v) return null
  if (!/^[A-Za-z0-9]{16,64}$/.test(v)) return t('stats.retroKeyHint')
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
    <p className="muted-text">{t('stats.retroIntro1')}</p>
    <p className="muted-text">{t('stats.retroIntro2')}</p>
    <ol className="igdb-steps">
      <li><T id="stats.retroStep1" tags={{ a: text => <a className="external-link inline" href={RETRO_KEY_URL}>{text}</a> }} /></li>
      <li><T id="stats.retroStep2" tags={{ a: text => <a className="external-link inline" href={RETRO_DOCS_URL}>{text}</a> }} /></li>
    </ol>
    <form className="igdb-form" onSubmit={event => { event.preventDefault(); if (canSave) void save() }}>
      <label className="field-label">{t('stats.retroUsername')}
        <input type="text" value={username} onChange={event => setUsername(event.target.value)} onBlur={() => setUsername(cleanPaste(username))} placeholder={t('stats.yourUsername')} autoComplete="off" spellCheck={false} maxLength={64} />
      </label>
      <label className="field-label">{t('stats.webApiKey')}
        <input type="password" value={key} onChange={event => setKey(event.target.value)} onBlur={() => setKey(cleanPaste(key))} placeholder={status.keySet ? t('stats.savedNewKey') : t('stats.pasteWebKey')} autoComplete="new-password" spellCheck={false} maxLength={128} aria-invalid={!!keyHint} aria-describedby={keyHint ? 'retro-key-hint' : undefined} />
      </label>
      {keyHint && <div className="igdb-hint" id="retro-key-hint" role="status">{keyHint}</div>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="settings-actions">
        <button className="secondary-button" disabled={busy || !canSave}>{busy ? t('stats.working') : t('common.save')}</button>
        <button type="button" className="secondary-button" disabled={!saved || testing || busy} onClick={() => void onTest()}>{testing ? t('game.testing') : t('game.testConnection')}</button>
        {(status.keySet || status.username) && (confirming
          ? <span className="confirm-group"><span>{t('stats.removeKeyConfirm')}</span><button type="button" className="secondary-button danger" disabled={busy} onClick={() => void remove()}>{t('common.remove')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(false)}>{t('common.cancel')}</button></span>
          : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>{t('common.remove')}</button>)}
      </div>
    </form>
    <div className="toggle-row"><div><b>{t('stats.useRetro')}</b><small>{t('stats.useRetroNote')}</small></div><input type="checkbox" aria-label={t('stats.useRetro')} checked={status.enabled} disabled={!saved || busy} onChange={event => void onEnabled(event.target.checked)} /></div>
    <div className="settings-actions">
      <button type="button" className="secondary-button" disabled={!saved || !status.enabled || refreshing} onClick={() => void onRefresh()}><RefreshCw size={16} className={refreshing ? 'ach-spin' : undefined} aria-hidden="true" /> {refreshing ? t('stats.refreshing') : t('stats.refreshProgress')}</button>
    </div>
    <div className="sgdb-status-row retro-key-state" role="status">
      <span className="sgdb-status">{retroSummary(status).label}</span>
      {progress && <span className="sgdb-status">{progress}</span>}
      {status.last && <span className={'sgdb-test ' + (status.last.ok ? 'ok' : 'fail')}>{status.last.ok ? <Check size={14} strokeWidth={1.5} /> : <X size={14} strokeWidth={1.5} />} {status.last.message}{status.last.checkedAt ? ' \u00b7 ' + new Date(status.last.checkedAt).toLocaleString(dateLocale()) : ''}</span>}
    </div>
  </div>
}
