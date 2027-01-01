// Collections: the state hook, the "Add to collection" dialog, the labels on the game page and the
// management card in Settings. The backend returns the whole list after every change.

import { useCallback, useState, type FormEvent } from 'react'
import { Pencil, Plus, Trash2, X } from 'lucide-react'
import type { Collection, Game } from '../shared/types'
import { collectionsOfGame, maxCollectionName, nameProblem, sameIds, toggleId } from '../shared/collections'
import './collections.css'

export function useCollections() {
  const [list, setList] = useState<Collection[]>([])
  const reload = useCallback(async () => {
    try { setList(await window.lobby.collections.list()) } catch { /* the side menu simply shows none */ }
  }, [])
  const run = async (change: () => Promise<Collection[]>) => {
    const next = await change()
    setList(next)
    return next
  }
  return {
    list,
    reload,
    create: (name: string) => run(() => window.lobby.collections.create(name)),
    rename: (id: string, name: string) => run(() => window.lobby.collections.rename(id, name)),
    remove: (id: string) => run(() => window.lobby.collections.remove(id)),
    setForGame: (gameId: string, ids: string[]) => run(() => window.lobby.collections.setForGame(gameId, ids))
  }
}
export type Collections = ReturnType<typeof useCollections>

const messageOf = (error: unknown) => error instanceof Error ? error.message : 'Something went wrong'

function CreateRow({ collections, onCreated, autoFocus }: { collections: Collections; onCreated(created: Collection): void; autoFocus?: boolean }) {
  const [name, setName] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    const problem = nameProblem(name, collections.list)
    if (problem) { setError(problem); return }
    setBusy(true)
    try {
      const wanted = name.trim().toLowerCase()
      const next = await collections.create(name)
      const created = next.find(item => item.name.toLowerCase() === wanted)
      setName(''); setError('')
      if (created) onCreated(created)
    } catch (caught) { setError(messageOf(caught)) }
    finally { setBusy(false) }
  }
  return <>
    <form className="coll-create" onSubmit={event => void submit(event)}>
      <input value={name} onChange={event => { setName(event.target.value); setError('') }} placeholder="New collection name" aria-label="New collection name" maxLength={maxCollectionName * 2} autoFocus={autoFocus} spellCheck={false} />
      <button className="secondary-button" disabled={busy || !name.trim()}><Plus size={16} /> Create</button>
    </form>
    {error && <div className="form-error" role="alert">{error}</div>}
  </>
}

export function CollectionsDialog({ game, collections, onClose, say }: { game: Game | null; collections: Collections; onClose(): void; say(text: string): void }) {
  const initial = game ? collectionsOfGame(collections.list, game.id).map(item => item.id) : []
  const [picked, setPicked] = useState<string[]>(initial)
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const save = async () => {
    if (!game) return
    setBusy(true); setError('')
    try {
      await collections.setForGame(game.id, picked)
      say('Collections updated for ' + game.title)
      onClose()
    } catch (caught) { setError(messageOf(caught)); setBusy(false) }
  }
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal coll-modal" role="dialog" aria-modal="true" aria-label={game ? 'Add ' + game.title + ' to a collection' : 'New collection'} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>{game ? 'Add to collection' : 'New collection'}</h2><button type="button" aria-label="Close" onClick={onClose}><X size={16} /></button></div>
      {game && <p className="muted-text coll-game">{game.title}</p>}
      {game && (collections.list.length > 0
        ? <div className="coll-list" role="group" aria-label="Collections">
          {collections.list.map(item => <label className="coll-row" key={item.id}>
            <input type="checkbox" checked={picked.includes(item.id)} onChange={() => setPicked(current => toggleId(current, item.id))} />
            <span className="coll-name">{item.name}</span>
            <span className="coll-count">{item.gameIds.length}</span>
          </label>)}
        </div>
        : <div className="empty-inline">No collections yet. Make the first one below.</div>)}
      <CreateRow collections={collections} autoFocus={!game || collections.list.length === 0} onCreated={created => { if (game) setPicked(current => current.includes(created.id) ? current : [...current, created.id]) }} />
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="modal-actions">
        <button type="button" className="secondary-button" onClick={onClose}>{game ? 'Cancel' : 'Done'}</button>
        {game && <button type="button" className="primary-button" disabled={busy || sameIds(picked, initial)} onClick={() => void save()}>Save</button>}
      </div>
    </div>
  </div>
}

export function GameCollections({ game, collections, onEdit }: { game: Game; collections: Collection[]; onEdit(): void }) {
  const mine = collectionsOfGame(collections, game.id)
  return <div className="gp-side-block"><div className="detail-label">Collections</div>
    {mine.length > 0
      ? <div className="chip-group compact coll-labels" aria-label="Collections of this game">{mine.map(item => <span className="chip static coll-label" key={item.id} title={item.name}>{item.name}</span>)}</div>
      : <div className="muted-text">Not in a collection</div>}
    <button className="secondary-button gp-folder" onClick={onEdit}><Pencil size={16} /> {mine.length > 0 ? 'Edit' : 'Add to collection…'}</button>
  </div>
}

export function CollectionsSettings({ collections, say }: { collections: Collections; say(text: string): void }) {
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null)
  const [error, setError] = useState('')
  const rename = async () => {
    if (!editing) return
    const problem = nameProblem(editing.name, collections.list, editing.id)
    if (problem) { setError(problem); return }
    try { await collections.rename(editing.id, editing.name); setEditing(null); setError('') }
    catch (caught) { setError(messageOf(caught)) }
  }
  const remove = async (item: Collection) => {
    if (!window.confirm('Delete the collection “' + item.name + '”? The games stay in your library.')) return
    try { await collections.remove(item.id); say('Deleted the collection ' + item.name) }
    catch (caught) { say(messageOf(caught)) }
  }
  return <div className="settings-card">
    <h3>Your collections</h3>
    <p>Group games the way you like, for example “Co-op nights” or “Finish this year”. A game can be in several collections, and each one is listed in the side menu. Add a game from its menu or its game page: <b>Add to collection…</b></p>
    {collections.list.length === 0 && <div className="empty-inline">You have no collections yet.</div>}
    {collections.list.map(item => <div className="coll-manage-row" key={item.id}>
      {editing?.id === item.id
        ? <form className="coll-edit" onSubmit={event => { event.preventDefault(); void rename() }}>
          <input value={editing.name} autoFocus aria-label={'New name for ' + item.name} maxLength={maxCollectionName * 2} onChange={event => { setEditing({ id: item.id, name: event.target.value }); setError('') }} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); setEditing(null); setError('') } }} />
          <button className="primary-button" disabled={!editing.name.trim()}>Save</button>
          <button type="button" className="secondary-button" onClick={() => { setEditing(null); setError('') }}>Cancel</button>
        </form>
        : <>
          <div className="coll-manage-main"><b title={item.name}>{item.name}</b><small>{item.gameIds.length} game{item.gameIds.length === 1 ? '' : 's'}</small></div>
          <button className="icon-button" title="Rename" aria-label={'Rename ' + item.name} onClick={() => { setEditing({ id: item.id, name: item.name }); setError('') }}><Pencil size={16} /></button>
          <button className="icon-button" title="Delete" aria-label={'Delete ' + item.name} onClick={() => void remove(item)}><Trash2 size={16} /></button>
        </>}
    </div>)}
    {error && <div className="form-error" role="alert">{error}</div>}
    <h4 className="settings-subtitle">New collection</h4>
    <CreateRow collections={collections} onCreated={created => say('Created the collection ' + created.name)} />
  </div>
}
