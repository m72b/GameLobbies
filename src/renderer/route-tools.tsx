// Launch options editor for a route; the backend checks and confirms them again.

import { useEffect, useId, useState } from 'react'
import { ExternalLink } from 'lucide-react'
import { LAUNCH_OPTIONS_HELP, argsSupport, argsText, type ArgsSupport } from '../shared/routes'
import { t } from '../shared/i18n'
import { formatTotal } from './format'
import { T } from './language'
import type { ArgsPreview, CustomLauncher, GameRoute, UnlinkPreview } from '../shared/types'

const errorText = (error: unknown, fallback: string) => error instanceof Error ? error.message : typeof error === 'string' ? error : fallback

export type RouteTool = 'name' | 'args' | 'unlink'

export function commandText(argv: readonly string[]): string {
  return argsText(JSON.stringify(argv))
}

const fileName = (path: string) => path.split(/[\\/]/).pop() || path

type Check = { state: 'idle' } | { state: 'checking' } | { state: 'ok'; preview: ArgsPreview } | { state: 'error'; message: string }

function useOptionsCheck(text: string, check: (text: string) => Promise<ArgsPreview>, key: string): Check {
  const [result, setResult] = useState<Check>({ state: 'idle' })
  useEffect(() => {
    if (!text.trim()) { setResult({ state: 'idle' }); return }
    let live = true
    setResult(previous => previous.state === 'idle' ? { state: 'checking' } : previous)
    const timer = window.setTimeout(() => {
      check(text)
        .then(preview => { if (live) setResult({ state: 'ok', preview }) })
        .catch(caught => { if (live) setResult({ state: 'error', message: errorText(caught, t('folders.loCannotBeUsed')) }) })
    }, 350)
    return () => { live = false; window.clearTimeout(timer) }
  }, [text, key]) // eslint-disable-line react-hooks/exhaustive-deps
  return result
}

export function LaunchOptionsField({ value, onChange, check, checkKey, launcher, autoFocus, disabled }: {
  value: string
  onChange(value: string): void
  check(text: string): Promise<ArgsPreview>
  checkKey: string
  launcher?: string
  autoFocus?: boolean
  disabled?: boolean
}) {
  const id = useId()
  const result = useOptionsCheck(value, check, checkKey)
  const invalid = result.state === 'error'
  return <div className="lo-field">
    <label htmlFor={id + '-input'}>{t('folders.launchOptions')} <span className="lo-optional">{t('folders.optionalParen')}</span></label>
    <input id={id + '-input'} value={value} maxLength={1000} placeholder={t('folders.loPlaceholder')} autoFocus={autoFocus} disabled={disabled}
      spellCheck={false} autoComplete="off" aria-invalid={invalid} aria-describedby={id + '-feedback ' + id + '-hint'} onChange={event => onChange(event.target.value)} />
    <div id={id + '-feedback'} aria-live="polite">
      {result.state === 'error' && <div className="lo-error">{result.message}</div>}
      {result.state === 'ok' && result.preview.argv.length > 0 && <div className="lo-preview" title={result.preview.program + ' ' + commandText(result.preview.argv)}>
        <span>{t('folders.loRuns')}</span><code>{fileName(result.preview.program)} {commandText(result.preview.argv)}</code>
      </div>}
    </div>
    <p id={id + '-hint'} className="lo-hint">
      {launcher
        ? <>{t('folders.loAfterLauncher', { launcher })}</>
        : <>{t('folders.loPassedToExe')}</>}
      {' '}{t('folders.loSeparate')}
      {' '}<a className="lo-help" href={LAUNCH_OPTIONS_HELP}>{t('folders.loHelp')} <ExternalLink size={16} /></a>
    </p>
  </div>
}

export function LaunchOptionsEditor({ route, support, pending, autoFocus, onSave, onCheck, onClose }: {
  route: GameRoute
  support: Extract<ArgsSupport, { ok: true }>
  pending: boolean
  autoFocus?: boolean
  onSave(args: string): Promise<void>
  onCheck(args: string): Promise<ArgsPreview>
  onClose(): void
}) {
  const stored = argsText(route.launchArgs)
  const [args, setArgs] = useState(stored)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const unchanged = args.trim() === stored.trim()
  const confirming = pending && unchanged && !!stored
  const save = async (text: string) => {
    setBusy(true); setError('')
    try { await onSave(text); onClose() }
    catch (caught) { setError(errorText(caught, t('folders.couldNotSaveOptions'))) }
    finally { setBusy(false) }
  }
  return <form className="lo-editor" onSubmit={event => { event.preventDefault(); void save(args) }}>
    <LaunchOptionsField value={args} onChange={setArgs} check={onCheck} checkKey={route.sourceId + '|' + route.launchTarget} launcher={support.launcher} autoFocus={autoFocus} disabled={busy} />
    {confirming && <div className="lo-pending" role="status"><b>{t('folders.needsConfirmation')}</b> {support.launcher ? t('folders.loPendingLauncher', { launcher: support.launcher }) : t('folders.loPendingExe')}</div>}
    {error && <div className="form-error" role="alert">{error}</div>}
    <div className="settings-actions">
      <button className="primary-button" disabled={busy || (unchanged && !confirming)}>{confirming ? t('folders.confirmOptions') : args.trim() ? t('folders.saveOptions') : t('folders.removeOptions')}</button>
      {stored && args.trim() && <button type="button" className="secondary-button" disabled={busy} onClick={() => void save('')}>{t('common.remove')}</button>}
      <button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button>
    </div>
  </form>
}

export function LaunchOptionsDialog({ title, routeLabel, ...editor }: Parameters<typeof LaunchOptionsEditor>[0] & { title: string; routeLabel: string }) {
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) editor.onClose() }}>
    <div className="modal lo-dialog" role="dialog" aria-modal="true" aria-labelledby="lo-dialog-title">
      <div className="modal-head"><h2 id="lo-dialog-title">{t('folders.launchOptions')}</h2></div>
      <p className="lo-for"><T id="folders.loFor" values={{ title, route: routeLabel }} tags={{ b: text => <b>{text}</b> }} /></p>
      <LaunchOptionsEditor {...editor} autoFocus />
    </div>
  </div>
}

export function RouteToolPanel({ tool, route, launchers, canUnlink, onRename, onArgs, onArgsPending, onArgsCheck, onUnlinkPreview, onUnlink, onClose }: {
  tool: RouteTool
  route: GameRoute
  launchers: readonly CustomLauncher[]
  canUnlink: boolean
  onRename(name: string): Promise<void>
  onArgs(args: string): Promise<void>
  onArgsPending(): Promise<boolean>
  onArgsCheck(args: string): Promise<ArgsPreview>
  onUnlinkPreview(): Promise<UnlinkPreview>
  onUnlink(): Promise<void>
  onClose(): void
}) {
  const [name, setName] = useState(route.name ?? '')
  const [preview, setPreview] = useState<UnlinkPreview | null>(null)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const support = argsSupport(route, launchers)

  useEffect(() => {
    if (tool !== 'args' || !route.launchArgs) { setPending(false); return }
    let live = true
    onArgsPending().then(next => { if (live) setPending(next) }).catch(() => { if (live) setPending(false) })
    return () => { live = false }
  }, [tool, route.sourceId, route.launchTarget, route.launchArgs, launchers]) // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (tool !== 'unlink' || !canUnlink) return
    let live = true
    setPreview(null); setError('')
    onUnlinkPreview().then(next => { if (live) setPreview(next) }).catch(caught => { if (live) setError(errorText(caught, t('folders.couldNotPrepare'))) })
    return () => { live = false }
  }, [tool, route.sourceId, route.launchTarget]) // eslint-disable-line react-hooks/exhaustive-deps

  const run = async (action: () => Promise<void>, fallback: string) => {
    setBusy(true); setError('')
    try { await action(); onClose() }
    catch (caught) { setError(errorText(caught, fallback)) }
    finally { setBusy(false) }
  }

  return <div className="gp-route-tool">
    {tool === 'name' && <form onSubmit={event => { event.preventDefault(); void run(() => onRename(name), t('folders.couldNotRename')) }}>
      <label>{t('folders.routeName')}<input value={name} maxLength={60} placeholder={t('folders.routeNamePlaceholder')} autoFocus onChange={event => setName(event.target.value)} /></label>
      <p className="muted-text">{t('folders.routeNameHelp')}</p>
      <div className="settings-actions"><button className="primary-button" disabled={busy}>{t('folders.saveName')}</button><button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button></div>
    </form>}
    {tool === 'args' && (support.ok
      ? <LaunchOptionsEditor route={route} support={support} pending={pending} autoFocus onSave={onArgs} onCheck={onArgsCheck} onClose={onClose} />
      : <><p className="muted-text">{support.reason}</p><div className="settings-actions"><button type="button" className="secondary-button" onClick={onClose}>{t('common.close')}</button></div></>)}
    {tool === 'unlink' && (!canUnlink
      ? <><p className="muted-text">{t('folders.onlyRoute')}</p><div className="settings-actions"><button type="button" className="secondary-button" onClick={onClose}>{t('common.close')}</button></div></>
      : preview
        ? <>
          <p className="muted-text">{preview.restores
            ? <T id="folders.unlinkRestores" values={{ title: preview.title, count: preview.sessions, playtime: formatTotal(preview.playtimeSeconds) }} tags={{ b: text => <b>{text}</b> }} />
            : <T id="folders.unlinkNewGame" values={{ title: preview.title }} tags={{ b: text => <b>{text}</b> }} />}</p>
          <ul className="review-games"><li>{t('folders.moves', { routes: preview.routes.join(', ') })}</li><li>{t('folders.stays', { routes: preview.remaining.join(', ') })}</li></ul>
          <div className="settings-actions"><button type="button" className="primary-button" disabled={busy} onClick={() => void run(onUnlink, t('folders.couldNotUnlink'))}>{t('folders.unlink')}</button><button type="button" className="secondary-button" onClick={onClose}>{t('common.cancel')}</button></div>
        </>
        : !error && <p className="muted-text">{t('folders.preparing')}</p>)}
    {tool !== 'args' && error && <div className="form-error" role="alert">{error}</div>}
  </div>
}
