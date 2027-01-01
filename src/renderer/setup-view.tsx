// First-time setup of store accounts.

import { useEffect, useMemo, useRef, useState } from 'react'
import { ArrowLeft, ArrowRight, Check, X } from 'lucide-react'
import type { Settings, AccountStore, SetupChoice, SetupInfo, SetupStore, SetupStoreInfo } from '../shared/types'
import { choiceLabel, choicesFor, defaultChoice, setupOptions, setupSteps, signInStores, type SetupStep } from '../shared/accounts'
import { t } from '../shared/i18n'
import { StoreIcon } from './store-icons'
import { LibraryFoldersSection, useLocalScan } from './library-settings'
import { ApiKeysSection, type ApiKeys } from './api-keys'
import { SteamOwnedSetup } from './steam-owned-setup'
import { SignInNote, StoreSignIn, type Accounts } from './accounts'
import { GlMark } from './gl-mark'
import { LanguageRow } from './language'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

const stepTitles: Record<SetupStep, string> = {
  get welcome() { return t('settings.stepWelcome') }, get stores() { return t('settings.stepStores') }, get choices() { return t('settings.stepChoices') }, get signin() { return t('settings.stepSignIn') },
  get folders() { return t('settings.pageLibraryFolders') }, get keys() { return t('settings.stepKeys') }, get done() { return t('settings.stepDone') }
}

const iconName: Record<SetupStore, string> = { steam: 'Steam', epic: 'Epic Games', gog: 'GOG', xbox: 'Xbox', battlenet: 'Battle.net', playstation: 'PlayStation', ea: 'EA app', ubisoft: 'Ubisoft', itch: 'itch.io' } // i18n-same

export function SetupView({ info, settings, onSettings, accounts, keys, say, onDone }: { info: SetupInfo; settings: Settings; onSettings(next: Settings): void; accounts: Accounts; keys: ApiKeys; say(text: string): void; onDone(scan: boolean): void }) {
  const stored = info.state?.choices ?? {}
  const [picked, setPicked] = useState<SetupStore[]>(() => info.stores.filter(store => stored[store.id] && stored[store.id] !== 'skip').map(store => store.id))
  const [choices, setChoices] = useState<Partial<Record<SetupStore, SetupChoice>>>(stored)
  const all = useMemo(() => choicesFor(info.stores, picked, choices), [info.stores, picked, choices])
  const steps = setupSteps(all)
  const [step, setStep] = useState<SetupStep>('welcome')
  const [saving, setSaving] = useState(false)
  const localScan = useLocalScan()
  const body = useRef<HTMLDivElement>(null)
  const index = Math.max(0, steps.indexOf(step))
  useEffect(() => { body.current?.scrollTo({ top: 0 }); body.current?.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true }) }, [step])

  const saveChoices = async () => {
    try { await window.lobby.setup.save({ choices: all }); return true }
    catch (error) { say(errorText(error, t('settings.setupSaveFailed'))); return false }
  }
  const go = async (to: SetupStep) => {
    if (step === 'choices' && !(await saveChoices())) return
    setStep(to)
  }
  const next = () => void go(steps[Math.min(steps.length - 1, index + 1)])
  const back = () => setStep(steps[Math.max(0, index - 1)])
  const skipAll = async () => {
    setSaving(true)
    try { await window.lobby.setup.save({ skipped: true }); onDone(false) }
    catch (error) { say(errorText(error, t('settings.setupSkipFailed'))) }
    finally { setSaving(false) }
  }
  const finish = async () => {
    setSaving(true)
    try { await window.lobby.setup.save({ choices: all, completed: true }); onDone(true) }
    catch (error) { say(errorText(error, t('settings.setupFinishFailed'))) }
    finally { setSaving(false) }
  }
  const toggle = (store: SetupStoreInfo) => setPicked(current => current.includes(store.id) ? current.filter(id => id !== store.id) : [...current, store.id])

  return <div className="settings-view setup-view">
    <header className="settings-head" data-tauri-drag-region="deep">
      <div className="brand"><GlMark size={20} className="gl-mark" />{t('settings.setupTitle')}</div>
      <ol className="setup-progress" aria-label={t('settings.setupSteps')}>{steps.map((item, i) => <li key={item} className={i < index ? 'done' : i === index ? 'current' : ''} aria-current={i === index ? 'step' : undefined}><span>{stepTitles[item]}</span></li>)}</ol>
      <button type="button" className="link-button setup-skip" disabled={saving} onClick={() => void skipAll()}>{t('settings.skipSetup')}</button>
    </header>
    <div className="setup-body" ref={body}>
      <main className="setup-content" key={step}>
        <div className="step-count">{t('settings.stepCount', { step: index + 1, total: steps.length })}</div>
        <h1 tabIndex={-1}>{stepTitles[step]}</h1>

        {step === 'welcome' && <>
          <p className="settings-description">{t('settings.welcomeIntro')}</p>
          <p className="muted-text">{t('settings.welcomeNext')}</p>
          <div className="settings-card"><LanguageRow value={settings.language} onChange={language => void window.lobby.settings.save({ language }).then(onSettings).catch(error => say(errorText(error, t('app.settingsNotSaved'))))} /></div>
        </>}

        {step === 'stores' && <>
          <p className="settings-description">{t('settings.storesQuestion')}</p>
          <div className="setup-stores" role="group" aria-label={t('settings.storesLabel')}>
            {info.stores.map(store => <button type="button" key={store.id} className={'setup-store' + (picked.includes(store.id) ? ' picked' : '')} aria-pressed={picked.includes(store.id)} onClick={() => toggle(store)}>
              <span className="store-badge small"><StoreIcon store={iconName[store.id]} /></span><b>{store.name}</b>{picked.includes(store.id) && <Check size={16} className="setup-check" />}
            </button>)}
          </div>
          <p className="muted-text">{t('settings.storesOther')}</p>
        </>}

        {step === 'choices' && <>
          {picked.length === 0 && <p className="settings-description">{t('settings.noStoresPicked')}</p>}
          {info.stores.filter(store => picked.includes(store.id)).map(store => {
            const options = setupOptions(store)
            const current = all[store.id] ?? defaultChoice(store)
            return <div className="settings-card setup-choice" key={store.id}>
              <div className="setup-choice-head"><span className="store-badge small"><StoreIcon store={iconName[store.id]} /></span><b>{store.name}</b>{!store.signIn && store.id !== 'ea' && store.id !== 'ubisoft' && store.id !== 'itch' && <span className="setup-note">{t('settings.installedOnly')}</span>}</div>
              <p className="muted-text">{store.note}</p>
              <div className="chip-group" role="radiogroup" aria-label={t('settings.howToUse', { name: store.name })}>
                {options.map(option => <button type="button" key={option} role="radio" aria-checked={current === option} className={'chip ' + (current === option ? 'active' : '')} onClick={() => setChoices(value => ({ ...value, [store.id]: option }))}>{option === 'signin' ? (store.id === 'steam' ? t('settings.signInThroughSteam') : t('settings.signInTo', { name: store.name })) : choiceLabel[option]}</button>)}
              </div>
            </div>
          })}
        </>}

        {step === 'signin' && <>
          <p className="settings-description">{t('settings.signInIntro')}</p>
          {signInStores(info.stores, all).map(store => {
            const status = accounts.get(store.id as AccountStore)
            if (!status) return null
            const steamStore = store.id === 'steam'
            return <div className="settings-card setup-choice" key={store.id}>
              <div className="setup-choice-head"><span className="store-badge small"><StoreIcon store={iconName[store.id]} /></span><b>{steamStore ? t('settings.signInThroughSteam') : t('settings.signInTo', { name: store.name })}</b></div>
              {status.signedIn && !status.signingIn
                ? <p className="setup-ok" role="status"><Check size={14} strokeWidth={1.5} /> {t('settings.signedInTo', { name: store.name })}</p>
                : <p className="muted-text">{steamStore
                  ? t('settings.signInSteamHelp')
                  : store.id === 'gog'
                    ? t('settings.signInGogHelp')
                    : store.id === 'playstation'
                      ? t('settings.signInPlayStationHelp')
                      : t('settings.signInStoreHelp', { name: store.name })}</p>}
              {status.notice && !status.notice.ok && <p className="key-row-problem" role="status"><X size={14} strokeWidth={1.5} /> {status.notice.message}</p>}
              <StoreSignIn accounts={accounts} status={status} />
              <SignInNote store={status.store} />
              {steamStore && <div className="setup-key">
                <h3>{t('settings.thenAddSteamKey')}</h3>
                <SteamOwnedSetup status={keys.steam.status} busy={keys.steam.busy} error={keys.steam.error} onSave={keys.steam.save} onRemove={keys.steam.remove} />
              </div>}
            </div>
          })}
        </>}

        {step === 'folders' && <>
          <p className="settings-description">{t('settings.foldersIntro')}</p>
          <LibraryFoldersSection scan={localScan} onOpenReview={() => say(t('settings.reviewLater'))} say={say} />
        </>}

        {step === 'keys' && <>
          <p className="settings-description">{t('settings.keysIntro')}</p>
          <ApiKeysSection keys={keys} />
        </>}

        {step === 'done' && <>
          <p className="settings-description">{accounts.statuses.some(s => s.signedIn && s.mode === 'account') ? t('settings.doneScanAccounts') : t('settings.doneScan')}</p>
          <p className="muted-text">{t('settings.doneLater')}</p>
        </>}
      </main>
    </div>
    <footer className="setup-foot">
      {index > 0 ? <button type="button" className="secondary-button" disabled={saving} onClick={back}><ArrowLeft size={16} /> {t('common.back')}</button> : <span />}
      <span className="setup-foot-space" />
      {step !== 'done' && step !== 'welcome' && <button type="button" className="link-button" disabled={saving} onClick={next}>{t('settings.skipStep')}</button>}
      {step === 'done'
        ? <button type="button" className="primary-button" disabled={saving} onClick={() => void finish()}>{saving ? t('settings.finishing') : t('settings.finishAndScan')}</button>
        : <button type="button" className="primary-button" disabled={saving} onClick={next}>{step === 'welcome' ? t('settings.getStarted') : t('common.next')} <ArrowRight size={16} /></button>}
    </footer>
  </div>
}
