// Run with `npm run test:web` (Node strips the TypeScript types of collections.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { collectionFilter, collectionInitial, collectionsOfGame, countShown, filterCollectionId, maxCollectionName, maxCollections, nameProblem, sameIds, toggleId } from './collections.ts'

const list = [{ id: 'c1', name: 'Co-op', gameIds: ['a', 'b'] }, { id: 'c2', name: 'École', gameIds: ['b'] }]

test('nameProblem: accepts a fine name and trims it', () => {
  assert.equal(nameProblem('  Short games ', list), '')
  assert.equal(nameProblem('x'.repeat(maxCollectionName), list), '')
})

test('nameProblem: empty, too long and hidden characters', () => {
  assert.notEqual(nameProblem('', list), '')
  assert.notEqual(nameProblem('   ', list), '')
  assert.notEqual(nameProblem('x'.repeat(maxCollectionName + 1), list), '')
  for (const bad of ['two\nlines', 'tab\there', 'flip\u202etext', 'zero\u200ewidth', 'bom\ufeffx', 'nul\u0000']) assert.notEqual(nameProblem(bad, list), '', JSON.stringify(bad))
})

test('nameProblem: the same name in another case is a duplicate, also beyond ASCII', () => {
  assert.match(nameProblem('co-op', list), /already/)
  assert.match(nameProblem('CO-OP ', list), /already/)
  assert.match(nameProblem('école', list), /already/)
})

test('nameProblem: renaming may change the case of its own name', () => {
  assert.equal(nameProblem('CO-OP', list, 'c1'), '')
  assert.match(nameProblem('école', list, 'c1'), /already/)
})

test('nameProblem: the limit applies to new collections only', () => {
  const full = Array.from({ length: maxCollections }, (_, i) => ({ id: 'c' + i, name: 'C' + i, gameIds: [] }))
  assert.match(nameProblem('One more', full), /at most/)
  assert.equal(nameProblem('Renamed', full, 'c3'), '')
})

test('names are counted in characters, not code units', () => {
  assert.equal(nameProblem('🎮'.repeat(maxCollectionName), []), '')
  assert.notEqual(nameProblem('🎮'.repeat(maxCollectionName + 1), []), '')
})

test('collection filters round-trip and are not confused with other filters', () => {
  assert.equal(filterCollectionId(collectionFilter('collection:abc')), 'collection:abc')
  assert.equal(filterCollectionId('All Games'), undefined)
  assert.equal(filterCollectionId('launcher:x'), undefined)
  assert.equal(filterCollectionId('Steam'), undefined)
  assert.equal(filterCollectionId(collectionFilter('')), undefined)
})

test('collectionsOfGame, countShown and toggleId', () => {
  assert.deepEqual(collectionsOfGame(list, 'b').map(item => item.id), ['c1', 'c2'])
  assert.deepEqual(collectionsOfGame(list, 'z'), [])
  assert.equal(countShown(list[0], new Set(['a'])), 1)
  assert.equal(countShown(list[0], new Set()), 0)
  assert.deepEqual(toggleId(['a'], 'b'), ['a', 'b'])
  assert.deepEqual(toggleId(['a', 'b'], 'a'), ['b'])
})

test('collectionInitial: first letter in capitals, whole characters', () => {
  assert.equal(collectionInitial('co-op'), 'C')
  assert.equal(collectionInitial('  école'), 'É')
  assert.equal(collectionInitial('🎮 games'), '🎮')
  assert.equal(collectionInitial(''), '#')
})

test('sameIds ignores order', () => {
  assert.ok(sameIds(['a', 'b'], ['b', 'a']))
  assert.ok(!sameIds(['a'], ['a', 'b']))
  assert.ok(!sameIds(['a', 'c'], ['a', 'b']))
})
