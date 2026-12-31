// Run with `npm run test:web` (Node strips the TypeScript types of custom-order.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { moveItem, parseOrder, placeInOrder, slotDuringDrag, sortByOrder } from './custom-order.ts'

test('parseOrder: ignores missing, broken and mixed values', () => {
  assert.deepEqual(parseOrder(null), [])
  assert.deepEqual(parseOrder('{oops'), [])
  assert.deepEqual(parseOrder('{"a":1}'), [])
  assert.deepEqual(parseOrder('["a",1,"b","a",null]'), ['a', 'b'])
})

test('sortByOrder: arranged games first, new games after them by title', () => {
  const games = [{ id: 'z', title: 'Zelda' }, { id: 'n', title: 'New' }, { id: 'a', title: 'Alan' }, { id: 'c', title: 'Cairn' }]
  assert.deepEqual(sortByOrder(games, ['z', 'gone', 'a']).map(game => game.id), ['z', 'a', 'c', 'n'])
  assert.deepEqual(sortByOrder(games, []).map(game => game.id), ['a', 'c', 'n', 'z'])
})

test('placeInOrder: moves to the start, the middle and the end', () => {
  const all = ['a', 'b', 'c', 'd']
  assert.deepEqual(placeInOrder(all, all, 2, 0), ['c', 'a', 'b', 'd'])
  assert.deepEqual(placeInOrder(all, all, 0, 2), ['b', 'c', 'a', 'd'])
  assert.deepEqual(placeInOrder(all, all, 0, 3), ['b', 'c', 'd', 'a'])
  assert.deepEqual(placeInOrder(all, all, 1, 1), all)
  assert.deepEqual(placeInOrder(all, all, 9, 0), all)
})

test('placeInOrder: every move in a filtered list shows as moved and loses no game', () => {
  const all = ['x', 'a', 'y', 'b', 'c', 'z', 'd']
  const shown = ['a', 'b', 'c', 'd']
  for (let from = 0; from < shown.length; from++) for (let to = 0; to < shown.length; to++) {
    const next = placeInOrder(all, shown, from, to)
    assert.deepEqual(next.filter(id => shown.includes(id)), moveItem(shown, from, to))
    assert.deepEqual(next.filter(id => !shown.includes(id)), ['x', 'y', 'z'])
  }
})

test('slotDuringDrag: matches the order after the drop', () => {
  const items = [0, 1, 2, 3, 4]
  for (const from of items) for (const to of items) {
    const after = moveItem(items, from, to)
    for (const index of items) assert.equal(slotDuringDrag(index, from, to), after.indexOf(index))
  }
})
