// Steam Web API key and SteamID form.

import { useState } from 'react'
import { Check, X } from 'lucide-react'
import type { SteamOwnedStatus } from '../shared/types'
import { cleanPaste } from './igdb-setup'
import { steamSummary } from '../shared/api-keys'
import { dateLocale, t } from '../shared/i18n'
import { T } from './language'

const API_KEY_URL = 'https://steamcommunity.com/dev/apikey'
const PRIVACY_URL = 'https://steamcommunity.com/my/edit/settings'
const ACCOUNT_URL = 'https://store.steampowered.com/account/'

export function steamKeyHint(value: string): string | null {
  const v = cleanPaste(value)
  if (!v) return null
  if (!/^[0-9a-fA-F]{32}$/.test(v)) return t('settings.steamKeyHint')
  return null
}

export function steamIdHint(value: string): string | null {
  const v = cleanPaste(value)
  if (!v) return null
  if (!/^7656119\d{10}$/.test(v)) return t('settings.steamIdHint')
  return null
}

export function SteamOwnedSetup({ status, busy, error, onSave, onRemove }: {
  status: SteamOwnedStatus
  busy: boolean
  error: string
  onSave(key: string, steamId: string): Promise<boolean>
  onRemove(): Promise<void>
}) {
  const [key, setKey] = useState('')
  const [steamId, setSteamId] = useState('')
  const [confirming, setConfirming] = useState(false)
  const keyHint = steamKeyHint(key)
  const idHint = steamIdHint(steamId)
  const empty = !cleanPaste(key) && !cleanPaste(steamId)
  const save = async () => { if (await onSave(cleanPaste(key), cleanPaste(steamId))) { setKey(''); setSteamId('') } }
  const remove = async () => { setConfirming(false); await onRemove() }
  return <div className="steam-owned">
    <p className="muted-text">{t('settings.steamIntro')}</p>
    <ol className="igdb-steps">
      <li><T id="settings.steamStepKey" tags={{ a: text => <a className="external-link" href={API_KEY_URL}>{text}</a> }} /></li>
      <li><T id="settings.steamStepId" tags={{ a: text => <a className="external-link" href={ACCOUNT_URL}>{text}</a> }} /></li>
      <li><T id="settings.steamStepPrivacy" tags={{ a: text => <a className="external-link" href={PRIVACY_URL}>{text}</a> }} /></li>
    </ol>
    <form className="igdb-form" onSubmit={event => { event.preventDefault(); if (!empty && !keyHint && !idHint) void save() }}>
      <label className="field-label">{t('settings.steamApiKey')}
        <input type="password" value={key} onChange={event => setKey(event.target.value)} onBlur={() => setKey(cleanPaste(key))} placeholder={status.keySet ? t('settings.keySavedPlaceholder') : t('settings.keyPlaceholder')} autoComplete="new-password" spellCheck={false} maxLength={256} aria-invalid={!!keyHint} aria-describedby={keyHint ? 'steam-key-hint' : undefined} />
      </label>
      {keyHint && <div className="igdb-hint" id="steam-key-hint" role="status">{keyHint}</div>}
      <label className="field-label">SteamID64{/* i18n-same */}
        <input type="text" inputMode="numeric" value={steamId} onChange={event => setSteamId(event.target.value)} onBlur={() => setSteamId(cleanPaste(steamId))} placeholder={status.steamIdSet ? t('settings.steamIdSavedPlaceholder') : '7656119…'} autoComplete="off" spellCheck={false} maxLength={64} aria-invalid={!!idHint} aria-describedby={idHint ? 'steam-id-hint' : undefined} />
      </label>
      {idHint && <div className="igdb-hint" id="steam-id-hint" role="status">{idHint}</div>}
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="settings-actions">
        <button className="secondary-button" disabled={busy || empty || !!keyHint || !!idHint}>{busy ? t('settings.working') : t('common.save')}</button>
        {(status.keySet || status.steamIdSet) && (confirming
          ? <span className="confirm-group"><span>{t('settings.steamRemovePrompt')}</span><button type="button" className="secondary-button danger" disabled={busy} onClick={() => void remove()}>{t('common.remove')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(false)}>{t('common.cancel')}</button></span>
          : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming(true)}>{t('common.remove')}</button>)}
      </div>
    </form>
    <div className="sgdb-status-row" role="status">
      <span className="sgdb-status">{steamSummary(status).label}</span>
      {status.last && <span className={'sgdb-test ' + (status.last.ok ? 'ok' : 'fail')}>{status.last.ok ? <Check size={14} strokeWidth={1.5} /> : <X size={14} strokeWidth={1.5} />} {status.last.message}{status.last.checkedAt ? ' · ' + new Date(status.last.checkedAt).toLocaleString(dateLocale()) : ''}</span>}
    </div>
  </div>
}
