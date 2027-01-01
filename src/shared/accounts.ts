// What the Accounts section and the first-time setup say and do. Tested by accounts.test.mjs.
import { t } from './i18n.ts'
import { valuesOf } from './messages.ts'
import type { AccountStatus, SetupChoice, SetupStore, SetupStoreInfo } from './types'

export type AccountState = 'ok' | 'partial' | 'off' | 'installed'
export interface AccountLine { state: AccountState; label: string; pill: string }

export function accountLine(status: AccountStatus): AccountLine {
  if (!status.available) return { state: 'installed', label: t('accounts.lineNoSignIn'), pill: t('accounts.pillInstalled') }
  if (status.signingIn) return { state: 'partial', label: status.store === 'steam' ? t('accounts.lineSteamSigningIn') : status.store === 'gog' ? t('accounts.lineGogSigningIn') : t('accounts.lineOtherSigningIn', { name: status.name }), pill: t('accounts.pillSigningIn') }
  if (!status.signedIn) return { state: 'off', label: status.store === 'playstation' ? t('accounts.lineSignInPlaystation') : t('accounts.lineNotSignedIn'), pill: t('accounts.pillNotSignedIn') }
  if (status.mode === 'installed') return status.store === 'playstation' ? { state: 'partial', label: t('accounts.linePlaystationOff'), pill: t('common.off') } : { state: 'partial', label: t('accounts.lineInstalledOnly'), pill: t('accounts.pillInstalled') }
  if (status.store === 'steam' && !status.keySet) return { state: 'partial', label: t('accounts.lineKeyMissing'), pill: t('accounts.pillKeyMissing') }
  if (status.last?.needsSignIn) return { state: 'partial', label: t('accounts.lineSignInExpired'), pill: t('accounts.signInAgain') }
  if (status.store === 'steam') return { state: 'ok', label: t('accounts.lineSteamOk'), pill: t('accounts.pillSignedIn') }
  if (status.store === 'gog') return { state: 'ok', label: t('accounts.lineGogOk'), pill: t('accounts.pillSignedIn') }
  if (status.store === 'playstation') return { state: 'ok', label: t('accounts.linePlaystationOk'), pill: t('accounts.pillSignedIn') }
  return { state: 'ok', label: t('accounts.lineOk'), pill: t('accounts.pillSignedIn') }
}

export const canSync = (status: AccountStatus) => status.available && status.signedIn && status.mode === 'account' && (status.store !== 'steam' || status.keySet) && !status.signingIn

export type SetupStep = 'welcome' | 'stores' | 'choices' | 'signin' | 'folders' | 'keys' | 'done'

export function setupSteps(choices: Partial<Record<SetupStore, SetupChoice>>): SetupStep[] {
  const signIn = Object.values(choices).includes('signin')
  return ['welcome', 'stores', 'choices', ...(signIn ? ['signin' as const] : []), 'folders', 'keys', 'done']
}

export const signInStores = (stores: SetupStoreInfo[], choices: Partial<Record<SetupStore, SetupChoice>>): SetupStoreInfo[] =>
  stores.filter(store => store.signIn && choices[store.id] === 'signin')

export const defaultChoice = (store: SetupStoreInfo): SetupChoice => store.signIn ? 'signin' : 'installed'

export function choicesFor(stores: SetupStoreInfo[], picked: SetupStore[], choices: Partial<Record<SetupStore, SetupChoice>>): Partial<Record<SetupStore, SetupChoice>> {
  const out: Partial<Record<SetupStore, SetupChoice>> = {}
  for (const store of stores) {
    if (!picked.includes(store.id)) { out[store.id] = 'skip'; continue }
    const choice = choices[store.id] ?? defaultChoice(store)
    out[store.id] = choice === 'signin' && !store.signIn ? 'installed' : choice
  }
  return out
}

export const setupOptions = (store: SetupStoreInfo): SetupChoice[] => !store.signIn ? ['installed', 'skip'] : store.id === 'playstation' ? ['signin', 'skip'] : ['signin', 'installed', 'skip']

export const choiceLabel: Record<SetupChoice, string> = { get signin() { return t('accounts.choiceSignIn') }, get installed() { return t('accounts.installedFiles') }, get skip() { return t('accounts.skip') } }

/** The store named in a "Signed in to {store} as {name}." message of Rust, in any language. */
export const signedInStore = (message: string): string | undefined => valuesOf(message, 'Signed in to {1} as {2}.')?.[0] // i18n-same: the English text of Rust
