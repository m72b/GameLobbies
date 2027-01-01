// Collections: the state hook, the "Add to collection" dialog, the labels on the game page and the
// management card in Settings. The backend returns the whole list after every change.

import { useCallback, useState, type FormEvent } from 'react'
import { Pencil, Plus, Trash2, X } from 'lucide-react'
import type { Collection, Game } from '../shared/types'
import { collectionsOfGame, maxCollectionName, nameProblem, sameIds, toggleId } from '../shared/collections'
import { t } from '../shared/i18n'
import { T } from './language'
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

const messageOf = (error: unknown) => error instanceof Error ? error.message : t('app.somethingWrong')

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
      <input value={name} onChange={event => { setName(event.target.value); setError('') }} placeholder={t('app.newCollectionName')} aria-label={t('app.newCollectionName')} maxLength={maxCollectionName * 2} autoFocus={autoFocus} spellCheck={false} />
      <button className="secondary-button" disabled={busy || !name.trim()}><Plus size={16} /> {t('app.create')}</button>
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
      say(t('app.collectionsUpdated', { title: game.title }))
      onClose()
    } catch (caught) { setError(messageOf(caught)); setBusy(false) }
  }
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal coll-modal" role="dialog" aria-modal="true" aria-label={game ? t('app.addToACollection', { title: game.title }) : t('app.newCollection')} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2>{game ? t('app.addToCollection') : t('app.newCollection')}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      {game && <p className="muted-text coll-game">{game.title}</p>}
      {game && (collections.list.length > 0
        ? <div className="coll-list" role="group" aria-label={t('app.collections')}>
          {collections.list.map(item => <label className="coll-row" key={item.id}>
            <input type="checkbox" checked={picked.includes(item.id)} onChange={() => setPicked(current => toggleId(current, item.id))} />
            <span className="coll-name">{item.name}</span>
            <span className="coll-count">{item.gameIds.length}</span>
          </label>)}
        </div>
        : <div className="empty-inline">{t('app.noCollectionsYet')}</div>)}
      <CreateRow collections={collections} autoFocus={!game || collections.list.length === 0} onCreated={created => { if (game) setPicked(current => current.includes(created.id) ? current : [...current, created.id]) }} />
      {error && <div className="form-error" role="alert">{error}</div>}
      <div className="modal-actions">
        <button type="button" className="secondary-button" onClick={onClose}>{game ? t('common.cancel') : t('common.done')}</button>
        {game && <button type="button" className="primary-button" disabled={busy || sameIds(picked, initial)} onClick={() => void save()}>{t('common.save')}</button>}
      </div>
    </div>
  </div>
}

export function GameCollections({ game, collections, onEdit }: { game: Game; collections: Collection[]; onEdit(): void }) {
  const mine = collectionsOfGame(collections, game.id)
  return <div className="gp-side-block"><div className="detail-label">{t('app.collections')}</div>
    {mine.length === 0 && <div className="muted-text">{t('app.notInCollection')}</div>}
    <div className="coll-game-row">
      {mine.length > 0 && <div className="coll-labels" role="group" aria-label={t('app.collectionsOfGame')}>{mine.map(item => <span className="chip static coll-label" key={item.id} title={item.name}>{item.name}</span>)}</div>}
      <button type="button" className="secondary-button" onClick={onEdit}><Pencil size={14} /> {mine.length > 0 ? t('common.edit') : t('app.addToCollectionMenu')}</button>
    </div>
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
    if (!window.confirm(t('app.deleteCollectionConfirm', { name: item.name }))) return
    try { await collections.remove(item.id); say(t('app.collectionDeleted', { name: item.name })) }
    catch (caught) { say(messageOf(caught)) }
  }
  return <div className="settings-card">
    <h3>{t('app.yourCollections')}</h3>
    <p><T id="app.collectionsHelp" tags={{ b: text => <b>{text}</b> }} /></p>
    {collections.list.length === 0 && <div className="empty-inline">{t('app.noCollections')}</div>}
    {collections.list.map(item => <div className="coll-manage-row" key={item.id}>
      {editing?.id === item.id
        ? <form className="coll-edit" onSubmit={event => { event.preventDefault(); void rename() }}>
          <input value={editing.name} autoFocus aria-label={t('app.newNameFor', { name: item.name })} maxLength={maxCollectionName * 2} onChange={event => { setEditing({ id: item.id, name: event.target.value }); setError('') }} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); setEditing(null); setError('') } }} />
          <button className="primary-button" disabled={!editing.name.trim()}>{t('common.save')}</button>
          <button type="button" className="secondary-button" onClick={() => { setEditing(null); setError('') }}>{t('common.cancel')}</button>
        </form>
        : <>
          <div className="coll-manage-main"><b title={item.name}>{item.name}</b><small>{t('common.games', { count: item.gameIds.length })}</small></div>
          <button className="icon-button" title={t('app.rename')} aria-label={t('app.renameName', { name: item.name })} onClick={() => { setEditing({ id: item.id, name: item.name }); setError('') }}><Pencil size={16} /></button>
          <button className="icon-button" title={t('common.delete')} aria-label={t('app.deleteName', { name: item.name })} onClick={() => void remove(item)}><Trash2 size={16} /></button>
        </>}
    </div>)}
    {error && <div className="form-error" role="alert">{error}</div>}
    <h4 className="settings-subtitle">{t('app.newCollection')}</h4>
    <CreateRow collections={collections} onCreated={created => say(t('app.collectionCreated', { name: created.name }))} />
  </div>
}
