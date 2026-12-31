// Controls for a game's launch types (files the user picked and named).

import { useEffect, useState } from 'react'
import { ChevronDown, Plus, Settings2 } from 'lucide-react'
import { routeRef } from '../shared/routes'
import type { GameRoute, GameShortcuts, ShortcutAction } from '../shared/types'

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
        <span className="gp-route-label">Launch type</span>
        <span className="gp-route-select">
          <select value={links?.selected ?? ''} disabled={busy} title={types.find(item => item.name === links?.selected)?.path}
            onChange={event => void run('select', event.target.value ? { name: event.target.value } : undefined)}>
            <option value="">Normal</option>
            {types.map(item => <option key={item.name} value={item.name} title={item.path}>{item.name}</option>)}
          </select>
          <ChevronDown size={16} />
        </span>
      </label>}
      <button type="button" className="gp-options-button" aria-expanded={open} onClick={() => setOpen(!open)}>
        {types.length ? 'Edit launch types' : <><Plus size={16} /> Launch types</>}{!links?.configure && !!links?.suggestions.length && ' · Setup found'}
      </button>
    </div>
    {links?.configure && <button type="button" className="secondary-button" disabled={busy || running}
      title={links.configure} onClick={() => void run('configure')}><Settings2 size={16} /> Configure</button>}
    {open && <div className="game-shortcut-editor">
      <b>Launch types</b>
      <small>Add the files this game can start with, such as its launcher, the game's own .exe or a .bat file, and name each one. Any file type works. Play uses the one you select; Normal starts the game as before. A launch type skips the custom launcher and its launch options.</small>
      {types.map(item => <div key={item.name}>
        <b>{item.name}</b>
        <span>{item.path}</span>
        <button type="button" className="gp-options-button" aria-label={'Remove ' + item.name} disabled={busy} onClick={() => void run('remove', { name: item.name })}>Remove</button>
      </div>)}
      <form onSubmit={event => { event.preventDefault(); void run('add', { name }) }}>
        <input type="text" value={name} maxLength={60} disabled={busy} aria-label="Launch type name" placeholder="Name, such as Launcher or Direct" onChange={event => setName(event.target.value)} />
        <button type="submit" className="secondary-button" disabled={busy}>Choose file…</button>
      </form>
      <div>
        <b>Configure</b>
        <span>{links?.configure || 'Optional: a settings program or setup file, opened with its own button'}</span>
        <button type="button" className="gp-options-button" aria-label="Choose the Configure file" disabled={busy} onClick={() => void run('pickConfigure')}>Browse…</button>
        {links?.configure && <button type="button" className="gp-options-button" aria-label="Remove the Configure file" disabled={busy} onClick={() => void run('clearConfigure')}>Remove</button>}
      </div>
      {!links?.configure && links?.suggestions.map((path, i) => <div key={path}>
        <span>{path}</span>
        <button type="button" className="gp-options-button" disabled={busy} onClick={() => void run('suggest', { suggestion: i })}>Use for Configure…</button>
      </div>)}
    </div>}
    {error && <div role="alert" className="gp-options-error">{error}</div>}
  </div>
}
