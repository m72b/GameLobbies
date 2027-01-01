// Controls for a game's launch types (files the user picked and named).

import { useEffect, useState } from 'react'
import { ChevronDown, Plus, Settings2 } from 'lucide-react'
import { routeRef } from '../shared/routes'
import type { GameRoute, GameShortcuts, ShortcutAction } from '../shared/types'
import { t } from '../shared/i18n'

export function ShortcutControls({ gameId, route, index, running, libraryVersion }: {
  gameId: string; route: GameRoute; index: number; running: boolean; libraryVersion: number
}) {
  const [links, setLinks] = useState<GameShortcuts | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [open, setOpen] = useState(false)
  const [name, setName] = useState('')
  useEffect(() => {
    if (busy) return
    let live = true
    window.lobby.library.shortcuts(gameId, routeRef(route, index), 'get')
      .then(value => { if (live) setLinks(value) })
      .catch(e => { if (live) setError(e.message) })
    return () => { live = false }
  }, [gameId, route.sourceId, route.launchTarget, index, libraryVersion, busy])

  async function run(action: ShortcutAction, options?: { name?: string; suggestion?: number }) {
    setBusy(true)
    setError('')
    try {
      const next = await window.lobby.library.shortcuts(gameId, routeRef(route, index), action, options)
      if (action === 'add' && next.types.length > (links?.types.length ?? 0)) setName('')
      setLinks(next)
    }
    catch (e) { setError(e instanceof Error ? e.message : String(e)) }
    finally { setBusy(false) }
  }

  const types = links?.types ?? []
  return <div className="game-shortcuts">
    <div className="gp-route">
      {types.length > 0 && <label className="gp-route-pick">
        <span className="gp-route-label">{t('app.launchType')}</span>
        <span className="gp-route-select">
          <select value={links?.selected ?? ''} disabled={busy} title={types.find(item => item.name === links?.selected)?.path}
            onChange={event => void run('select', event.target.value ? { name: event.target.value } : undefined)}>
            <option value="">{t('app.normal')}</option>
            {types.map(item => <option key={item.name} value={item.name} title={item.path}>{item.name}</option>)}
          </select>
          <ChevronDown size={16} />
        </span>
      </label>}
      <button type="button" className="gp-options-button" aria-expanded={open} onClick={() => setOpen(!open)}>
        {types.length ? t('app.editLaunchTypes') : <><Plus size={16} /> {t('app.launchTypes')}</>}{!links?.configure && !!links?.suggestions.length && ' · ' + t('app.setupFound')}
      </button>
    </div>
    {links?.configure && <button type="button" className="secondary-button" disabled={busy || running}
      title={links.configure} onClick={() => void run('configure')}><Settings2 size={16} /> {t('app.configure')}</button>}
    {open && <div className="game-shortcut-editor">
      <b>{t('app.launchTypes')}</b>
      <small>{t('app.launchTypesHelp')}</small>
      {types.map(item => <div key={item.name}>
        <b>{item.name}</b>
        <span>{item.path}</span>
        <button type="button" className="gp-options-button" aria-label={t('app.removeName', { name: item.name })} disabled={busy} onClick={() => void run('remove', { name: item.name })}>{t('common.remove')}</button>
      </div>)}
      <form onSubmit={event => { event.preventDefault(); void run('add', { name }) }}>
        <input type="text" value={name} maxLength={60} disabled={busy} aria-label={t('app.launchTypeName')} placeholder={t('app.launchTypeNameHint')} onChange={event => setName(event.target.value)} />
        <button type="submit" className="secondary-button" disabled={busy}>{t('app.chooseFile')}</button>
      </form>
      <div>
        <b>{t('app.configure')}</b>
        <span>{links?.configure || t('app.configureHint')}</span>
        <button type="button" className="gp-options-button" aria-label={t('app.chooseConfigureFile')} disabled={busy} onClick={() => void run('pickConfigure')}>{t('common.browse')}</button>
        {links?.configure && <button type="button" className="gp-options-button" aria-label={t('app.removeConfigureFile')} disabled={busy} onClick={() => void run('clearConfigure')}>{t('common.remove')}</button>}
      </div>
      {!links?.configure && links?.suggestions.map((path, i) => <div key={path}>
        <span>{path}</span>
        <button type="button" className="gp-options-button" disabled={busy} onClick={() => void run('suggest', { suggestion: i })}>{t('app.useForConfigure')}</button>
      </div>)}
    </div>}
    {error && <div role="alert" className="gp-options-error">{error}</div>}
  </div>
}
