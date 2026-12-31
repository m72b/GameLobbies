// What the Accounts section and the first-time setup say and do. Tested by accounts.test.mjs.
import type { AccountStatus, SetupChoice, SetupStore, SetupStoreInfo } from './types'

export type AccountState = 'ok' | 'partial' | 'off' | 'installed'
export interface AccountLine { state: AccountState; label: string; pill: string }

export function accountLine(status: AccountStatus): AccountLine {
  if (!status.available) return { state: 'installed', label: 'No sign-in for this store · games installed on this PC are found', pill: 'Installed only' }
  if (status.signingIn) return { state: 'partial', label: status.store === 'steam' ? 'Continue signing in to Steam in your browser' : status.store === 'gog' ? 'Sign in to GOG in your browser, then paste the address it ends on' : 'Finish signing in to ' + status.name + ' in its sign-in window', pill: 'Signing in' }
  if (!status.signedIn) return { state: 'off', label: status.store === 'playstation' ? 'Sign in to list your PS4 and PS5 games' : 'Not signed in · installed games only', pill: 'Not signed in' }
  if (status.mode === 'installed') return status.store === 'playstation' ? { state: 'partial', label: 'Signed in · PlayStation games are not listed', pill: 'Off' } : { state: 'partial', label: 'Signed in · showing installed games only', pill: 'Installed only' }
  if (status.store === 'steam' && !status.keySet) return { state: 'partial', label: 'Signed in · add a Steam Web API key to list the games you own', pill: 'Key missing' }
  if (status.last?.needsSignIn) return { state: 'partial', label: 'The saved sign-in no longer works · sign in again', pill: 'Sign in again' }
  if (status.store === 'steam') return { state: 'ok', label: 'Signed in · owned games and Steam playtime are synced', pill: 'Signed in' }
  if (status.store === 'gog') return { state: 'ok', label: 'Signed in · owned games and GOG playtime are synced', pill: 'Signed in' }
  if (status.store === 'playstation') return { state: 'ok', label: 'Signed in · PS4 and PS5 games you bought or played are listed (console only)', pill: 'Signed in' }
  return { state: 'ok', label: 'Signed in · owned games are synced', pill: 'Signed in' }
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

export const choiceLabel: Record<SetupChoice, string> = { signin: 'Sign in', installed: 'Installed files only', skip: 'Skip' }
