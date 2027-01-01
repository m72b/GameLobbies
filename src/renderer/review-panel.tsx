// The scan review section: items a scan found but would not decide on its own.

import { useCallback, useEffect, useState } from 'react'
import { HealthCheckCard, HealthItem, healthLabels, healthTitle, isHealthItem, type HealthKind } from './health-items'
import { LinkReview } from './link-review'
import { t } from '../shared/i18n'
import type { IgnoredPath, ReviewItem, ReviewResolution } from '../shared/types'

const errorText = (error: unknown) => error instanceof Error ? error.message : typeof error === 'string' ? error : t('folders.couldNotApplyDecision')

type ItemProps<K extends ReviewItem['kind']> = { item: Extract<ReviewItem, { kind: K }>; apply(resolution: ReviewResolution): void; busy: boolean }

function DuplicateItem({ item, apply, busy, onLinked }: ItemProps<'duplicate'> & { onLinked(): void }) {
  const [reviewing, setReviewing] = useState(false)
  return <>
    <p className="muted-text">{t('folders.reviewDuplicateHelp')}</p>
    <ul className="review-games">{item.details.games.map(game => <li key={game.gameId}><b>{game.title}</b>{game.paths.map(path => <div className="root-path" key={path} title={path}>{path}</div>)}</li>)}</ul>
    <div className="settings-actions">
      <button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'keep-separate' })}>{t('folders.keepSeparate')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => setReviewing(true)}>{t('folders.linkEllipsis')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'dismiss' })}>{t('folders.dismiss')}</button>
    </div>
    {reviewing && <LinkReview gameIds={item.details.games.map(game => game.gameId)} reviewId={item.id} onClose={() => setReviewing(false)} onLinked={() => { setReviewing(false); onLinked() }} />}
  </>
}
function ExeItem({ item, apply, busy }: ItemProps<'ambiguous-exe'>) {
  const [exe, setExe] = useState('')
  return <>
    <p className="muted-text">{t('folders.reviewExeHelp')}</p>
    <div className="root-path" title={item.details.folder}>{item.details.folder}</div>
    <fieldset className="review-choices"><legend>{t('folders.executableFor', { title: item.details.title })}</legend>
      {item.details.candidates.map(candidate => <label key={candidate}><input type="radio" name={'exe-' + item.id} checked={exe === candidate} onChange={() => setExe(candidate)} /> {candidate}</label>)}</fieldset>
    <div className="settings-actions"><button type="button" className="primary-button" disabled={busy || !exe} onClick={() => apply({ action: 'choose-exe', executable: exe })}>{t('folders.useThisExecutable')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'ignore', path: item.details.folder })}>{t('folders.ignoreFolder')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'dismiss' })}>{t('folders.dismiss')}</button></div>
  </>
}

function UncertainRomItem({ item, apply, busy }: ItemProps<'uncertain-rom'>) {
  const [emulator, setEmulator] = useState(item.details.emulators.length === 1 ? item.details.emulators[0].id : '')
  const systems = item.details.systems.map(system => system.name).join(', ')
  return <>
    <p className="muted-text">{t('folders.reviewRomHelp', { systems })}</p>
    <div className="root-path" title={item.details.path}>{item.details.path}</div>
    {item.details.emulators.length === 0
      ? <p className="muted-text">{t('folders.noEmulatorRuns', { systems })}</p>
      : <fieldset className="review-choices"><legend>{t('folders.emulatorFor', { title: item.details.title })}</legend>
        {item.details.emulators.map(option => <label key={option.id}><input type="radio" name={'emu-' + item.id} checked={emulator === option.id} onChange={() => setEmulator(option.id)} /> {option.name}{option.systems.length ? ' · ' + option.systems.map(id => item.details.systems.find(system => system.id === id)?.name ?? id).join(', ') : ''}</label>)}</fieldset>}
    <div className="settings-actions"><button type="button" className="primary-button" disabled={busy || !emulator} onClick={() => apply({ action: 'choose-emulator', emulatorId: emulator })}>{t('folders.useThisEmulator')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'ignore', path: item.details.path })}>{t('folders.ignoreFile')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'dismiss' })}>{t('folders.dismiss')}</button></div>
  </>
}

function PathItem({ item, apply, busy }: ItemProps<'unsupported' | 'unreadable'>) {
  return <>
    <div className="root-path" title={item.details.path}>{item.details.path}</div>
    <p className="muted-text">{item.details.reason}</p>
    <div className="settings-actions"><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'ignore', path: item.details.path })}>{t('folders.ignore')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'dismiss' })}>{t('folders.dismiss')}</button></div>
  </>
}

function ShortcutItem({ item, apply, busy }: ItemProps<'shortcut'>) {
  return <>
    <p className="muted-text">{t('folders.reviewShortcutHelp')}</p>
    <div className="root-path" title={item.details.shortcut}>{item.details.shortcut}</div>
    <dl className="review-shortcut"><dt>{t('folders.runs')}</dt><dd className="root-path" title={item.details.target}>{item.details.target || t('folders.nothingParen')}</dd><dt>{t('folders.arguments')}</dt><dd className="root-path" title={item.details.arguments}>{item.details.arguments || t('folders.noneParen')}</dd></dl>
    <div className="settings-actions"><button type="button" className="primary-button" disabled={busy} onClick={() => apply({ action: 'confirm-shortcut' })}>{t('folders.confirmAndAdd')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'ignore', path: item.details.shortcut })}>{t('folders.ignore')}</button><button type="button" className="secondary-button" disabled={busy} onClick={() => apply({ action: 'dismiss' })}>{t('folders.dismiss')}</button></div>
  </>
}

const kindLabels: Record<Exclude<ReviewItem['kind'], HealthKind>, string> = {
  get duplicate() { return t('folders.kindDuplicate') },
  get 'ambiguous-exe'() { return t('folders.kindAmbiguousExe') },
  get unsupported() { return t('folders.kindUnsupported') },
  get unreadable() { return t('folders.kindUnreadable') },
  get shortcut() { return t('folders.kindShortcut') },
  get 'uncertain-rom'() { return t('folders.kindUncertainRom') }
}
const itemTitle = (item: ReviewItem) => isHealthItem(item) ? healthTitle(item) : item.kind === 'duplicate' ? item.details.title + ' · ' + item.details.system : item.kind === 'ambiguous-exe' || item.kind === 'shortcut' || item.kind === 'uncertain-rom' ? item.details.title : item.details.path.split(/[\\/]/).filter(Boolean).pop() ?? item.details.path

export function ReviewSection({ say }: { say(text: string): void }) {
  const [items, setItems] = useState<ReviewItem[]>([])
  const [ignored, setIgnored] = useState<IgnoredPath[]>([])
  const [error, setError] = useState('')
  const [busyId, setBusyId] = useState<string | null>(null)
  const [loaded, setLoaded] = useState(false)
  const reload = useCallback(() => Promise.all([window.lobby.review.list().then(setItems), window.lobby.review.ignored().then(setIgnored)])
    .then(() => setError('')).catch(caught => setError(errorText(caught))).finally(() => setLoaded(true)), [])
  useEffect(() => {
    void reload()
    return window.lobby.review.onChanged(() => { void reload() })
  }, [reload])
  const apply = async (id: string, resolution: ReviewResolution) => {
    setBusyId(id); setError('')
    try { setItems(await window.lobby.review.resolve(id, resolution)); say(t('folders.decisionSaved')); void window.lobby.review.ignored().then(setIgnored) }
    catch (caught) { setError(errorText(caught)); void reload() }
    finally { setBusyId(null) }
  }
  const run = async (id: string, action: () => Promise<ReviewItem[]>, done: string) => {
    setBusyId(id); setError('')
    try { setItems(await action()); say(done) }
    catch (caught) { setError(errorText(caught)); void reload() }
    finally { setBusyId(null) }
  }
  const unignore = async (path: string) => {
    try { setIgnored(await window.lobby.review.unignore(path)); say(t('folders.restoredNextScan')) }
    catch (caught) { setError(errorText(caught)) }
  }
  return <>
    <HealthCheckCard say={say} onError={setError} />
    <div className="settings-card">
      <h3>{t('folders.needsReviewCount', { count: items.length })}</h3>
      <p className="muted-text">{t('folders.needsReviewHelp')}</p>
      {error && <div className="form-error" role="alert">{error}</div>}
      {loaded && items.length === 0 && <div className="empty-inline">{t('folders.nothingToReview')}</div>}
      {items.map(item => <div className="review-item" key={item.id}>
        <div className="emu-name"><span className="status-pill">{isHealthItem(item) ? healthLabels[item.kind] : kindLabels[item.kind]}</span><b>{itemTitle(item)}</b></div>
        {isHealthItem(item) && <HealthItem item={item} busy={busyId === item.id} run={(action, done) => void run(item.id, action, done)} />}
        {item.kind === 'duplicate' && <DuplicateItem item={item} busy={busyId === item.id} apply={resolution => void apply(item.id, resolution)} onLinked={() => { say(t('folders.gamesLinked')); void reload() }} />}
        {item.kind === 'ambiguous-exe' && <ExeItem item={item} busy={busyId === item.id} apply={resolution => void apply(item.id, resolution)} />}
        {(item.kind === 'unsupported' || item.kind === 'unreadable') && <PathItem item={item} busy={busyId === item.id} apply={resolution => void apply(item.id, resolution)} />}
        {item.kind === 'shortcut' && <ShortcutItem item={item} busy={busyId === item.id} apply={resolution => void apply(item.id, resolution)} />}
        {item.kind === 'uncertain-rom' && <UncertainRomItem item={item} busy={busyId === item.id} apply={resolution => void apply(item.id, resolution)} />}
      </div>)}
    </div>
    <div className="settings-card">
      <details className="collapsible"><summary>{t('folders.ignoredPaths', { count: ignored.length })}</summary>
        <p className="muted-text">{t('folders.ignoredPathsHelp')}</p>
        {ignored.length === 0 && <div className="empty-inline">{t('folders.nothingIgnored')}</div>}
        {ignored.map(item => <div className="root-row" key={item.path}><div className="root-main"><div className="root-path" title={item.path}>{item.path}</div></div><button type="button" className="secondary-button" onClick={() => void unignore(item.path)}>{t('folders.restore')}</button></div>)}
      </details>
    </div>
  </>
}
