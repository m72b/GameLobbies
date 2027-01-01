// IGDB credentials form with its paste cleaning, hints and connection test.

import { useEffect, useRef, useState } from 'react'
import { Check, X } from 'lucide-react'
import type { IgdbCredentialStatus } from '../shared/types'
import { t } from '../shared/i18n'
import { T } from './language'

const CONSOLE_URL = 'https://dev.twitch.tv/console/apps'
const REGISTER_DOCS_URL = 'https://dev.twitch.tv/docs/authentication/register-app/'
const IGDB_DOCS_URL = 'https://api-docs.igdb.com/#account-creation'
const REDIRECT_URL = 'http://localhost'
const CATEGORY = 'Application Integration' // i18n-same

export const cleanPaste = (value: string) => value.trim()

export function credentialHint(label: string, value: string): { text: string; blocking: boolean } | null {
  const v = cleanPaste(value)
  if (!v) return null
  if (/\s/.test(v)) return { text: t('game.hintSpace', { label }), blocking: true }
  if (!/^[a-z0-9]+$/.test(v)) return { text: t('game.hintChars', { label }), blocking: false }
  if (v.length !== 30) return { text: t('game.hintLength', { label, length: String(v.length) }), blocking: false }
  return null
}

export function describeTest(ok: boolean, message: string): string {
  if (ok) return t('game.testOk')
  const m = message.toLowerCase()
  if (m.includes('rejected')) return t('game.testRejected')
  if (m.includes('could not reach')) return t('game.testOffline')
  if (m.includes('limiting requests')) return t('game.testLimited')
  if (m.includes('add your igdb')) return t('game.testNoKeys')
  return message
}

function CopyButton({ value, label }: { value: string; label: string }) {
  const [copied, setCopied] = useState(false)
  const timer = useRef<number | undefined>(undefined)
  useEffect(() => () => window.clearTimeout(timer.current), [])
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(true)
      window.clearTimeout(timer.current)
      timer.current = window.setTimeout(() => setCopied(false), 1800)
    } catch { setCopied(false) }
  }
  return <button type="button" className="secondary-button igdb-copy" onClick={() => void copy()} aria-label={label}>{copied ? t('game.copied') : t('game.copy')}</button>
}

export interface IgdbSetupProps {
  status: IgdbCredentialStatus
  clientId: string
  secret: string
  busy: boolean
  testing: boolean
  test: { ok: boolean; message: string } | null
  onClientId(value: string): void
  onSecret(value: string): void
  onSave(): void
  onClear(): void
  onTest(): void
}

export function IgdbSetup(p: IgdbSetupProps) {
  const configured = p.status.clientIdSet && p.status.clientSecretSet
  const [showSteps, setShowSteps] = useState<boolean | null>(null)
  const open = showSteps ?? !(configured && p.test?.ok !== false)
  const idHint = credentialHint(t('game.clientId'), p.clientId)
  const secretHint = credentialHint(t('game.clientSecret'), p.secret)
  const blocked = !!(idHint?.blocking || secretHint?.blocking)
  const empty = !cleanPaste(p.clientId) && !cleanPaste(p.secret)
  const state = configured ? t('game.credsSaved') : p.status.clientIdSet ? t('game.secretMissing') : p.status.clientSecretSet ? t('game.idMissing') : t('game.notConfigured')

  return <>
    <p>{t('game.igdbIntro')}</p>
    {configured && <button type="button" className="link-button igdb-toggle" aria-expanded={open} aria-controls="igdb-walkthrough" onClick={() => setShowSteps(!open)}>{open ? t('game.hideSteps') : t('game.showSteps')}</button>}
    {open && <ol className="igdb-steps igdb-walkthrough" id="igdb-walkthrough">
      <li>
        <T id="game.igdbStep1" tags={{ b: text => <b>{text}</b> }} />
        <div className="igdb-step-actions"><a className="secondary-button" href={CONSOLE_URL}>{t('game.openTwitchConsole')}</a></div>
      </li>
      <li>
        <T id="game.igdbStep2" tags={{ b: text => <b>{text}</b> }} />
        <dl className="igdb-values">
          <dt>{t('game.igdbName')}</dt><dd>{t('game.igdbNameHint')}</dd>
          <dt>{t('game.igdbRedirect')}</dt><dd><code>{REDIRECT_URL}</code><CopyButton value={REDIRECT_URL} label={t('game.copyRedirect')} /> {t('game.thenChooseAdd')}</dd>
          <dt>{t('game.igdbCategory')}</dt><dd><code>{CATEGORY}</code><CopyButton value={CATEGORY} label={t('game.copyCategory')} /></dd>
          <dt>{t('game.igdbClientType')}</dt><dd>{t('game.igdbConfidential')}</dd>
        </dl>
        {t('game.igdbTick')}
      </li>
      <li><T id="game.igdbStep3" tags={{ b: text => <b>{text}</b> }} /></li>
      <li><T id="game.igdbStep4" tags={{ b: text => <b>{text}</b> }} /></li>
      <li><T id="game.igdbStep5" tags={{ b: text => <b>{text}</b> }} /></li>
    </ol>}
    {open && <div className="igdb-links igdb-doc-links"><a className="external-link" href={REGISTER_DOCS_URL}>{t('game.twitchRegisterDocs')}</a><a className="external-link" href={IGDB_DOCS_URL}>{t('game.igdbSetupGuide')}</a></div>}
    <form className="igdb-form" onSubmit={event => { event.preventDefault(); if (!empty && !blocked) p.onSave() }}>
      <label className="field-label">{t('game.clientId')}
        <input type="text" value={p.clientId} onChange={event => p.onClientId(event.target.value)} onBlur={() => p.onClientId(cleanPaste(p.clientId))} placeholder={p.status.clientIdSet ? t('game.savedNewId') : t('game.pasteId')} autoComplete="off" spellCheck={false} maxLength={256} aria-invalid={!!idHint} aria-describedby={idHint ? 'igdb-id-hint' : undefined} />
      </label>
      {idHint && <div className="igdb-hint" id="igdb-id-hint" role="status">{idHint.text}</div>}
      <label className="field-label">{t('game.clientSecret')}
        <input type="password" value={p.secret} onChange={event => p.onSecret(event.target.value)} onBlur={() => p.onSecret(cleanPaste(p.secret))} placeholder={p.status.clientSecretSet ? t('game.savedNewSecret') : t('game.pasteSecret')} autoComplete="new-password" spellCheck={false} maxLength={256} aria-invalid={!!secretHint} aria-describedby={secretHint ? 'igdb-secret-hint' : undefined} />
      </label>
      {secretHint && <div className="igdb-hint" id="igdb-secret-hint" role="status">{secretHint.text}</div>}
      <div className="settings-actions">
        <button className="secondary-button" disabled={p.busy || empty || blocked}>{t('common.save')}</button>
        {(p.status.clientIdSet || p.status.clientSecretSet) && <button type="button" className="secondary-button" disabled={p.busy} onClick={p.onClear}>{t('game.clearCredentials')}</button>}
      </div>
    </form>
    <div className="sgdb-status-row">
      <span className="sgdb-status">{state}</span>
      <button type="button" className="secondary-button" disabled={!configured || p.testing} onClick={p.onTest}>{p.testing ? t('game.testing') : t('game.testConnection')}</button>
      {p.test && <span className={'sgdb-test ' + (p.test.ok ? 'ok' : 'fail')} role="status">{p.test.ok ? <Check size={14} strokeWidth={1.5} /> : <X size={14} strokeWidth={1.5} />} {describeTest(p.test.ok, p.test.message)}</span>}
    </div>
  </>
}
