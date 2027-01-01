// Assigning a game to a custom launcher and the "waiting for the launcher" dialogs.

import { useEffect, useMemo, useState } from 'react'
import { Check, Link2, X } from 'lucide-react'
import { Fold } from './fold'
import { LauncherIcon } from './launcher-icon'
import { T } from './language'
import { assignTargetLabel, isLabelOnly, linkedMessage, playsWithText } from '../shared/launchers'
import { t } from '../shared/i18n'
import type { AssignmentOption, CustomLauncher, Game } from '../shared/types'

function useAssignments(game: Game, launchers: CustomLauncher[], libraryVersion = 0): AssignmentOption[] | null {
  const [options, setOptions] = useState<AssignmentOption[] | null>(null)
  const routesKey = game.routes.map(route => route.sourceId + '|' + route.launchTarget + '|' + (route.launcherId ?? '') + '|' + (route.assigned ? 1 : 0)).join('\n')
  useEffect(() => {
    let live = true
    window.lobby.launchers.assignments(game.id).then(next => { if (live) setOptions(next) }).catch(() => { if (live) setOptions([]) })
    return () => { live = false }
  }, [game.id, routesKey, libraryVersion, launchers])
  return options
}

export function LauncherBlock({ game, launchers, libraryVersion, onOpenLink, onUnassign }: {
  game: Game
  launchers: CustomLauncher[]
  libraryVersion: number
  onOpenLink(): void
  onUnassign(launcherId: string): Promise<void>
}) {
  const options = useAssignments(game, launchers, libraryVersion) ?? []
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  useEffect(() => { setError('') }, [game.id])

  const byId = useMemo(() => new Map(launchers.map(launcher => [launcher.id, launcher])), [launchers])
  const listed = options.filter(option => option.listed && byId.has(option.launcherId))
  const canLink = options.some(option => !option.listed && byId.has(option.launcherId))

  const remove = async (launcherId: string) => {
    setBusy(true); setError('')
    try { await onUnassign(launcherId) } catch (e) { setError(e instanceof Error ? e.message : t('folders.somethingWrong')) } finally { setBusy(false) }
  }

  if (launchers.length === 0) return null
  return <Fold side name="launchers" className="gp-launchers" title={t('folders.launchers')} summary={listed.map(option => byId.get(option.launcherId)!.name).join(', ') || t('common.none')}>
    {listed.length === 0 && <div className="muted-text">{t('folders.notInAnyLauncher')}</div>}
    {listed.map(option => {
      const launcher = byId.get(option.launcherId)!
      return <div className="gp-route-row" key={option.launcherId}>
        <span className="store-badge small"><LauncherIcon launcher={launcher} /></span>
        <span className="route-name"><span className="route-label">{launcher.name}</span><small>{option.assigned ? (isLabelOnly(launcher) ? t('folders.listedHere') : playsWithText(launcher)) : t('folders.addedInLauncher')}</small></span>
        {option.assigned && <button type="button" className="gp-launcher-remove" disabled={busy} title={t('folders.unlinkFrom', { name: launcher.name })} aria-label={t('folders.unlinkFrom', { name: launcher.name })} onClick={() => void remove(option.launcherId)}><X size={16} /></button>}
      </div>
    })}
    {canLink && <div className="gp-launcher-add"><button type="button" className="secondary-button" onClick={onOpenLink}><Link2 size={16} /> {t('folders.linkToLauncherButton')}</button></div>}
    {error && <div className="form-error" role="alert">{error}</div>}
  </Fold>
}

export function LinkLauncherDialog({ game, launchers, onGames, onClose }: {
  game: Game
  launchers: CustomLauncher[]
  onGames(games: Game[]): void
  onClose(): void
}) {
  const options = useAssignments(game, launchers)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState<{ launcherId: string; message: string } | null>(null)
  const [choosing, setChoosing] = useState<{ launcherId: string; index: number } | null>(null)
  const byId = useMemo(() => new Map(launchers.map(launcher => [launcher.id, launcher])), [launchers])
  const shown = (options ?? []).filter(option => byId.has(option.launcherId))

  const run = async (work: () => Promise<void>) => {
    setBusy(true); setError('')
    try { await work() } catch (e) { setError(e instanceof Error ? e.message : t('folders.somethingWrong')) } finally { setBusy(false) }
  }
  const linked = (launcher: CustomLauncher) => { setChoosing(null); setDone({ launcherId: launcher.id, message: linkedMessage(launcher) }) }
  const link = (launcher: CustomLauncher) => run(async () => {
    const result = await window.lobby.launchers.link(game.id, launcher.id)
    onGames(result.games)
    linked(launcher)
  })
  const linkChosen = (launcher: CustomLauncher, option: AssignmentOption, index: number) => run(async () => {
    const target = option.targets[index]
    onGames(await window.lobby.launchers.assign(game.id, launcher.id, target?.routeIndex, target?.kind))
    linked(launcher)
  })
  const unlink = (launcherId: string) => run(async () => {
    onGames(await window.lobby.launchers.unassign(game.id, launcherId))
    setDone(null)
  })

  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget && !busy) onClose() }}>
    <div className="modal link-modal link-launcher-modal" role="dialog" aria-modal="true" aria-labelledby="link-launcher-title">
      <div className="modal-head"><h2 id="link-launcher-title">{t('folders.linkToLauncher')}</h2><button type="button" aria-label={t('common.close')} disabled={busy} onClick={onClose}><X size={16} /></button></div>
      <p><T id="folders.chooseLauncherFor" values={{ title: game.title }} tags={{ b: text => <b>{text}</b> }} /></p>
      {done && <div className="link-launcher-done" role="status">
        <Check size={16} /><span>{done.message}</span>
        <button type="button" className="link-button" disabled={busy} onClick={() => void unlink(done.launcherId)}>{t('folders.undo')}</button>
      </div>}
      <div className="link-game-list link-launcher-list">
        {options === null && <div className="empty-inline">{t('folders.loadingLaunchers')}</div>}
        {options !== null && shown.length === 0 && <div className="empty-inline">{t('folders.noLaunchersAddOne')}</div>}
        {shown.map(option => {
          const launcher = byId.get(option.launcherId)!
          const ownGame = option.listed && !option.assigned
          const blocked = !option.listed && !!option.problem
          const status = option.assigned ? (isLabelOnly(launcher) ? t('folders.listedHere') : playsWithText(launcher))
            : ownGame ? t('folders.addedInLauncher')
            : option.problem ? option.problem
            : isLabelOnly(launcher) ? t('folders.listsGameHere')
            : option.targets[0] ? t('folders.getsTarget', { target: assignTargetLabel(option.targets[0], game.routes) }) : ''
          const picking = choosing?.launcherId === option.launcherId ? choosing : null
          const style = { '--launcher-color': launcher.color } as React.CSSProperties
          return <div className={'link-launcher-row' + (blocked || ownGame ? ' disabled' : '') + (option.assigned ? ' linked' : '')} key={option.launcherId} style={style}>
            <div className="link-launcher-line">
              <span className="link-launcher-icon"><LauncherIcon launcher={launcher} size={17} /></span>
              <span className="link-launcher-text"><b>{launcher.name}</b><small title={status}>{status}</small></span>
              {option.assigned
                ? <><span className="link-launcher-state">{t('folders.linkedState')}</span><button type="button" className="secondary-button" disabled={busy} onClick={() => void unlink(option.launcherId)}>{t('folders.unlink')}</button></>
                : !option.listed && !option.problem && <button type="button" className="primary-button" disabled={busy} aria-label={t('folders.linkGameTo', { title: game.title, name: launcher.name })} onClick={() => void link(launcher)}>{t('folders.link')}</button>}
            </div>
            {!option.listed && !option.problem && option.targets.length > 1 && !picking && <button type="button" className="link-button link-launcher-choose" disabled={busy} onClick={() => setChoosing({ launcherId: option.launcherId, index: 0 })}>{t('folders.chooseWhichFile')}</button>}
            {picking && <div className="link-launcher-pick">
              <select aria-label={t('folders.whatLauncherGets', { name: launcher.name })} value={picking.index} disabled={busy} onChange={event => setChoosing({ launcherId: option.launcherId, index: Number(event.target.value) })}>
                {option.targets.map((item, i) => <option key={item.kind + item.target} value={i} title={item.target}>{assignTargetLabel(item, game.routes)}</option>)}
              </select>
              <button type="button" className="secondary-button" disabled={busy} onClick={() => void linkChosen(launcher, option, picking.index)}>{t('folders.linkWithThis')}</button>
              <button type="button" className="link-button" disabled={busy} onClick={() => setChoosing(null)}>{t('common.cancel')}</button>
            </div>}
          </div>
        })}
      </div>
      {error && <div className="form-error" role="alert">{error}</div>}
      <p className="link-launcher-note">{t('folders.launchOptionsNote')}</p>
      <div className="modal-actions"><button type="button" className="primary-button" disabled={busy} onClick={onClose}>{t('common.done')}</button></div>
    </div>
  </div>
}

export interface WaitingLaunch { game: Game; pendingId: string; launcherName: string }

export function LauncherWaitDialog({ wait, onClose, onStarted }: { wait: WaitingLaunch; onClose(): void; onStarted(): void }) {
  const [running, setRunning] = useState(false)
  const [expired, setExpired] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  useEffect(() => {
    let live = true
    const check = () => window.lobby.library.pendingLaunch(wait.pendingId).then(status => {
      if (!live) return
      setRunning(status.launcherRunning)
      setExpired(!status.pending)
    }).catch(() => {})
    void check()
    const timer = window.setInterval(() => void check(), 1500)
    return () => { live = false; window.clearInterval(timer) }
  }, [wait.pendingId])
  const cancel = () => { void window.lobby.library.cancelLaunch(wait.pendingId).catch(() => {}); onClose() }
  const go = async () => {
    setBusy(true); setError('')
    try {
      await window.lobby.library.continueLaunch(wait.game.id, wait.pendingId)
      onStarted()
    } catch (e) {
      setError(e instanceof Error ? e.message : t('folders.couldNotLaunch'))
      setBusy(false)
    }
  }
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget && !busy) cancel() }}>
    <div className="modal launcher-wait" role="dialog" aria-modal="true" aria-labelledby="launcher-wait-title">
      <div className="modal-head"><h2 id="launcher-wait-title">{t('folders.waitingFor', { name: wait.launcherName })}</h2></div>
      <p><T id="folders.waitContinue" values={{ title: wait.game.title, name: wait.launcherName }} tags={{ b: text => <b>{text}</b> }} /></p>
      <div className={'launcher-wait-status' + (running ? ' ready' : '')} aria-live="polite">
        <span className="gp-live-dot" />{expired ? t('folders.launchExpired') : running ? t('folders.launcherRunning', { name: wait.launcherName }) : t('folders.startingLauncher', { name: wait.launcherName })}
      </div>
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="modal-actions">
        <button type="button" className="secondary-button" onClick={cancel} disabled={busy}>{t('common.cancel')}</button>
        <button type="button" className="primary-button" onClick={() => void go()} disabled={busy || expired} autoFocus>{t('folders.continue')}</button>
      </div>
    </div>
  </div>
}
