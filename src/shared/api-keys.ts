// What the API keys screens say about each optional key. Tested by api-keys.test.mjs.
import { t } from './i18n.ts'
import type { IgdbCredentialStatus, RetroStatus, SteamOwnedStatus } from './types'

export type KeyId = 'steamgriddb' | 'igdb' | 'steam' | 'retroachievements'
export type KeyState = 'set' | 'partial' | 'unset'
export interface KeySummary { state: KeyState; label: string }

export const keyOrder: KeyId[] = ['steamgriddb', 'igdb', 'steam', 'retroachievements']

export const keyInfo: Record<KeyId, { name: string; unlocks: string }> = {
  steamgriddb: { get name() { return t('settings.keySgdbName') }, get unlocks() { return t('settings.keySgdbUnlocks') } },
  igdb: { get name() { return t('settings.keyIgdbName') }, get unlocks() { return t('settings.keyIgdbUnlocks') } },
  steam: { get name() { return t('settings.keySteamName') }, get unlocks() { return t('settings.keySteamUnlocks') } },
  retroachievements: { get name() { return t('settings.keyRetroName') }, get unlocks() { return t('settings.keyRetroUnlocks') } }
}

export const sgdbSummary = (keySet: boolean): KeySummary => keySet ? { state: 'set', label: t('settings.keySaved') } : { state: 'unset', label: t('settings.noKeySet') }

export function igdbSummary(status: IgdbCredentialStatus): KeySummary {
  if (status.clientIdSet && status.clientSecretSet) return { state: 'set', label: t('settings.credentialsSaved') }
  if (status.clientIdSet) return { state: 'partial', label: t('settings.clientSecretMissing') }
  if (status.clientSecretSet) return { state: 'partial', label: t('settings.clientIdMissing') }
  return { state: 'unset', label: t('settings.notConfigured') }
}

export function steamSummary(status: SteamOwnedStatus): KeySummary {
  if (status.keySet && status.steamIdSet) return { state: 'set', label: t('settings.keyAndSteamIdSaved') }
  if (status.keySet) return { state: 'partial', label: t('settings.steamIdMissing') }
  if (status.steamIdSet) return { state: 'partial', label: t('settings.apiKeyMissing') }
  return { state: 'unset', label: t('settings.steamNotSetUp') }
}

export function retroSummary(status: RetroStatus): KeySummary {
  const username = !!status.username
  if (status.keySet && username) return { state: 'set', label: status.enabled ? t('settings.usernameAndKeySaved') : t('settings.usernameAndKeySavedOff') }
  if (status.keySet) return { state: 'partial', label: t('settings.usernameMissing') }
  if (username) return { state: 'partial', label: t('settings.webApiKeyMissing') }
  return { state: 'unset', label: t('settings.notSetUp') }
}

export const pillWord = (state: KeyState) => state === 'set' ? t('settings.pillSet') : state === 'partial' ? t('settings.pillIncomplete') : t('common.notSet')
