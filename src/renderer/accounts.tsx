// Store accounts UI: sign-in state, the sign-in notes and the Accounts section of Settings.

import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { Check, LogIn, RefreshCw, ShieldCheck, X } from 'lucide-react'
import { dateLocale, t } from '../shared/i18n'
import type { AccountMode, AccountStatus, AccountStore, BlockedGame } from '../shared/types'
import { formatDate } from './format'
import { accountLine, canSync } from '../shared/accounts'
import { StoreIcon } from './store-icons'
import { useKeysUi } from './api-keys'
import { BackloggdCard, type Backloggd } from './backloggd'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

const iconName: Record<AccountStore, string> = { steam: 'Steam', gog: 'GOG', battlenet: 'Battle.net', playstation: 'PlayStation', xbox: 'Xbox', epic: 'Epic Games' }

export function useAccounts(say: (text: string) => void, onChanged: () => void) {
  const [statuses, setStatuses] = useState<AccountStatus[]>([])
  const [busy, setBusy] = useState<AccountStore | null>(null)
  const sayRef = useRef(say); sayRef.current = say
  const changedRef = useRef(onChanged); changedRef.current = onChanged
  const seen = useRef(new Map<AccountStore, number>())
  const take = useCallback((next: AccountStatus[], announce: boolean) => {
    for (const status of next) {
      const at = status.notice?.at ?? 0
      const before = seen.current.get(status.store)
      seen.current.set(status.store, at)
      if (announce && status.notice && before !== undefined && at > before) sayRef.current(status.notice.message)
    }
    setStatuses(next)
    changedRef.current()
  }, [])
  useEffect(() => {
    void window.lobby.accounts.status().then(next => take(next, false)).catch(() => undefined)
    return window.lobby.accounts.onChanged(next => take(next, true))
  }, [take])
  const run = async (store: AccountStore, action: () => Promise<AccountStatus[]>, fallback: string) => {
    setBusy(store)
    try { take(await action(), true); return true }
    catch (error) { sayRef.current(errorText(error, fallback)); return false }
    finally { setBusy(null) }
  }
  return {
    statuses, busy,
    get: (store: AccountStore) => statuses.find(status => status.store === store),
    signIn: (store: AccountStore) => run(store, () => window.lobby.accounts.signIn(store), t('accounts.signInFailed')),
    cancel: (store: AccountStore) => run(store, () => window.lobby.accounts.cancelSignIn(), t('accounts.cancelFailed')),
    signOut: (store: AccountStore) => run(store, () => window.lobby.accounts.signOut(store), t('accounts.signOutFailed')),
    setMode: (store: AccountStore, mode: AccountMode) => run(store, () => window.lobby.accounts.setMode(store, mode), t('accounts.modeFailed')),
    sync: (store: AccountStore) => run(store, () => window.lobby.accounts.sync(store), t('accounts.syncFailed')),
    submitCode: (store: AccountStore, code: string) => run(store, () => window.lobby.accounts.submitCode(store, code), t('accounts.codeFailed'))
  }
}
export type Accounts = ReturnType<typeof useAccounts>

const steamNote = () => t('accounts.steamNote')
const gogNote = () => t('accounts.gogNote')
const playstationNote = () => t('accounts.playstationNote')
const windowNote = () => t('accounts.windowNote')

export function SignInNote({ store }: { store?: AccountStore }) {
  const text = store === 'steam' ? steamNote() : store === 'gog' ? gogNote() : store === 'playstation' ? playstationNote() : store ? windowNote() : [steamNote(), gogNote(), windowNote(), playstationNote()].join(' ')
  return <p className="account-note"><ShieldCheck size={16} aria-hidden="true" /><span>{text}</span></p>
}

export function StoreSignIn({ accounts, status }: { accounts: Accounts; status: AccountStatus }) {
  const busy = accounts.busy === status.store
  const steam = status.store === 'steam'
  const gog = status.store === 'gog'
  const [pasted, setPasted] = useState('')
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!pasted.trim()) return
    void accounts.submitCode(status.store, pasted).then(done => { if (done) setPasted('') })
  }
  if (status.signingIn && gog) return <form className="account-paste" onSubmit={submit}>
    <label className="field-label">{t('accounts.gogAddress')}
      <input type="text" value={pasted} onChange={event => setPasted(event.target.value)} placeholder="https://embed.gog.com/on_login_success?origin=client&code=…" /* i18n-same */ autoComplete="off" spellCheck={false} maxLength={4096} aria-describedby="gog-paste-help" />
    </label>
    <small id="gog-paste-help" className="muted-text">{t('accounts.gogPasteHelp')}</small>
    <div className="account-actions">
      <button type="submit" className="primary-button" disabled={busy || !pasted.trim()}>{t('accounts.continue')}</button>
      <button type="button" className="secondary-button" disabled={busy} onClick={() => void accounts.signIn('gog')}>{t('accounts.gogAgain')}</button>
      <button type="button" className="secondary-button" disabled={busy} onClick={() => void accounts.cancel('gog')}>{t('accounts.cancelSignIn')}</button>
    </div>
  </form>
  if (status.signingIn) return <div className="account-actions"><span className="account-waiting" role="status">{steam ? t('accounts.continueBrowser') : t('accounts.finishWindow', { name: status.name })}</span><button type="button" className="secondary-button" disabled={busy} onClick={() => void accounts.cancel(status.store)}>{t('accounts.cancelSignIn')}</button></div>
  const again = status.signedIn
  const label = again ? t('accounts.signInAgain') : steam ? t('accounts.signInSteam') : gog ? t('accounts.signInGog') : t('accounts.signInTo', { name: status.name })
  return <div className="account-actions"><button type="button" className={again ? 'secondary-button' : 'primary-button'} disabled={busy} onClick={() => void accounts.signIn(status.store)}><LogIn size={16} /> {label}</button></div>
}

function AccountRow({ status, accounts }: { status: AccountStatus; accounts: Accounts }) {
  const { openSheet } = useKeysUi()
  const [confirming, setConfirming] = useState<'out' | 'installed' | null>(null)
  const line = accountLine(status)
  const busy = accounts.busy === status.store
  const isConsole = status.store === 'playstation'
  return <div className="account-row">
    <span className="store-badge small"><StoreIcon store={iconName[status.store]} /></span>
    <div className="account-main">
      <div className="key-row-title"><b>{status.name}</b><span className={'key-pill ' + (line.state === 'ok' ? 'set' : line.state === 'partial' ? 'partial' : '')}>{line.pill}</span></div>
      <small>{line.label}</small>
      {isConsole && status.signedIn && status.mode === 'account' && <small>{t('accounts.playstationByHand')}</small>}
      {status.last && status.signedIn && <small className={status.last.ok ? 'account-last' : 'key-row-problem'}>{status.last.ok ? <Check size={14} strokeWidth={1.5} /> : <X size={14} strokeWidth={1.5} />} {status.last.message} · {new Date(status.last.checkedAt).toLocaleString(dateLocale())}</small>}
      {status.notice && !status.notice.ok && <small className="key-row-problem" role="status"><X size={14} strokeWidth={1.5} /> {status.notice.message}</small>}
      {status.store === 'gog' && status.signedIn && status.notice?.ok && status.notice.message.startsWith('Signed in to GOG as ') && <small className="account-last" role="status">{status.notice.message} <button type="button" className="link-button" onClick={() => setConfirming('out')}>{t('accounts.notYou')}</button></small>}{/* i18n-same: compared with the backend's message */}
      {status.available && <>
        {(!status.signedIn || status.last?.needsSignIn) && <StoreSignIn accounts={accounts} status={status} />}
        {status.signedIn && <div className="account-actions">
          <label className="account-mode">{t('accounts.use')}<select value={status.mode} disabled={busy || status.signingIn} aria-label={t('accounts.howUses', { name: status.name })} onChange={event => { const mode = event.target.value as AccountMode; if (mode === 'installed') setConfirming('installed'); else { setConfirming(null); void accounts.setMode(status.store, mode) } }}>
            <option value="account">{isConsole ? t('accounts.modeAccountConsole') : t('accounts.modeAccount')}</option>
            <option value="installed">{isConsole ? t('accounts.modeOffConsole') : t('accounts.installedFiles')}</option>
          </select></label>
          {status.store === 'steam' && !status.keySet && <button type="button" className="primary-button" onClick={() => openSheet('steam')}>{t('accounts.addKey')}</button>}
          <button type="button" className="secondary-button" disabled={busy || !canSync(status)} onClick={() => void accounts.sync(status.store)}><RefreshCw size={16} className={busy ? 'spin' : ''} /> {t('accounts.syncNow')}</button>
          {confirming === 'out'
            ? <span className="confirm-group"><span>{t('accounts.confirmSignOut')}</span><button type="button" className="secondary-button danger" disabled={busy} onClick={() => { setConfirming(null); void accounts.signOut(status.store) }}>{t('accounts.signOut')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
            : confirming === 'installed'
              ? <span className="confirm-group"><span>{isConsole ? t('accounts.confirmOffConsole') : t('accounts.confirmInstalled')}</span><button type="button" className="secondary-button danger" disabled={busy} onClick={() => { setConfirming(null); void accounts.setMode(status.store, 'installed') }}>{isConsole ? t('accounts.turnOff') : t('accounts.installedOnlyButton')}</button><button type="button" className="secondary-button" onClick={() => setConfirming(null)}>{t('common.cancel')}</button></span>
              : <button type="button" className="secondary-button" disabled={busy} onClick={() => setConfirming('out')}>{t('accounts.signOut')}</button>}
        </div>}

      </>}
    </div>
  </div>
}

function BlockedGamesCard() {
  const [entries, setEntries] = useState<BlockedGame[] | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [message, setMessage] = useState('')
  useEffect(() => {
    let live = true
    const load = () => window.lobby.blocked.list().then(next => { if (live) setEntries(next) }).catch(error => { if (live) setMessage(errorText(error, t('accounts.blockedLoadFailed'))) })
    void load()
    const off = window.lobby.blocked.onChanged(() => void load())
    return () => { live = false; off() }
  }, [])
  const allow = async (entry: BlockedGame) => {
    const key = entry.store + ':' + entry.storeId
    setBusy(key)
    try { setEntries(await window.lobby.blocked.allow(entry.store, entry.storeId)); setMessage(t(entry.store === 'playstation' ? 'accounts.allowedAgainSync' : 'accounts.allowedAgain', { title: entry.title })) }
    catch (error) { setMessage(errorText(error, t('accounts.allowFailed'))) }
    finally { setBusy(null) }
  }
  return <div className="settings-card" id="settings-blocked-games">
    <div className="card-heading"><div><h3>{t('accounts.blockedTitle')}</h3><p>{t('accounts.blockedHelp')}</p></div></div>
    {entries && entries.length === 0 && <p className="muted-text">{t('accounts.blockedEmpty')}</p>}
    {entries?.map(entry => {
      const key = entry.store + ':' + entry.storeId
      return <div className="account-row" key={key}>
        <div className="account-main">
          <div className="key-row-title"><b>{entry.title}</b></div>
          <small>{t('accounts.blockedLine', { store: entry.storeName || entry.store, date: formatDate(entry.blockedAt) })}</small>
        </div>
        <div className="account-actions"><button type="button" className="secondary-button" disabled={busy === key} aria-label={t('accounts.allowAgainName', { title: entry.title })} onClick={() => void allow(entry)}>{t('accounts.allowAgain')}</button></div>
      </div>
    })}
    {message && <small className="muted-text" role="status">{message}</small>}
  </div>
}

export function AccountsSection({ accounts, backloggd, onRunSetup }: { accounts: Accounts; backloggd: Backloggd; onRunSetup(): void }) {
  return <>
    <div className="settings-card">
      <div className="card-heading"><div><h3>{t('accounts.title')}</h3><p>{t('accounts.intro')}</p></div></div>
      {accounts.statuses.map(status => <AccountRow key={status.store} status={status} accounts={accounts} />)}
    </div>
    <BackloggdCard backloggd={backloggd} />
    <BlockedGamesCard />
    <div className="settings-card">
      <h3>{t('accounts.setupTitle')}</h3>
      <p className="muted-text">{t('accounts.setupHelp')}</p>
      <div className="settings-actions"><button type="button" className="secondary-button" onClick={onRunSetup}>{t('accounts.runSetup')}</button></div>
    </div>
    <SignInNote />
  </>
}
