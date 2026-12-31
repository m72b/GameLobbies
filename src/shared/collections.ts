// Pure helpers for collections (named groups of games that also work as tags).
// Tested by collections.test.mjs (`npm run test:web`; Node strips the TypeScript types).

export interface CollectionLike { id: string; name: string; gameIds: string[] }

export const maxCollections = 100
export const maxCollectionName = 40
export const COLLECTION_FILTER_PREFIX = 'collection-view:'

const HIDDEN = /[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/

/** The library filter that shows one collection. */
export const collectionFilter = (id: string) => COLLECTION_FILTER_PREFIX + id

export function filterCollectionId(filter: string): string | undefined {
  return filter.startsWith(COLLECTION_FILTER_PREFIX) ? filter.slice(COLLECTION_FILTER_PREFIX.length) || undefined : undefined
}

/** Why a name cannot be used, or an empty string. `except` is the collection being renamed. */
export function nameProblem(raw: string, collections: readonly CollectionLike[], except?: string): string {
  const name = raw.trim()
  const length = Array.from(name).length
  if (length === 0) return 'Give the collection a name.'
  if (length > maxCollectionName) return 'A name can have at most ' + maxCollectionName + ' characters.'
  if (HIDDEN.test(name)) return 'A name cannot have line breaks or hidden characters.'
  const key = name.toLowerCase()
  if (collections.some(item => item.id !== except && item.name.toLowerCase() === key)) return 'There is already a collection called “' + name + '”.'
  if (except === undefined && collections.length >= maxCollections) return 'You can have at most ' + maxCollections + ' collections.'
  return ''
}

export function collectionsOfGame<T extends CollectionLike>(collections: readonly T[], gameId: string): T[] {
  return collections.filter(item => item.gameIds.includes(gameId))
}

/** Games of a collection that are shown right now (not hidden, and installed when only those are shown). */
export function countShown(collection: CollectionLike, shownIds: ReadonlySet<string>): number {
  return collection.gameIds.reduce((total, id) => total + (shownIds.has(id) ? 1 : 0), 0)
}

export function toggleId(ids: readonly string[], id: string): string[] {
  return ids.includes(id) ? ids.filter(other => other !== id) : [...ids, id]
}

/** The letter shown for a collection in the side menu, which also works when the menu is folded. */
export function collectionInitial(name: string): string {
  const first = Array.from(name.trim())[0]
  return first ? first.toUpperCase() : '#'
}

export function sameIds(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every(id => b.includes(id))
}
