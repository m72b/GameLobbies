// Run with `npm run test:web` (Node strips the TypeScript types of unknown-games.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { formatPlayed, moreText, neverAskNotice, orderUnknownGames, pickUnknownGame, unknownGameText } from './unknown-games.ts'

const entry = (id, extra = {}) => ({ id, title: id, exe: 'C:\\Games\\' + id + '.exe', kind: 'program', running: false, startedAt: 100, seconds: 600, ...extra })

test('formatPlayed: minutes, then hours and minutes', () => {
  assert.equal(formatPlayed(0), 'less than a minute')
  assert.equal(formatPlayed(59.9), 'less than a minute')
  assert.equal(formatPlayed(60), '1 min')
  assert.equal(formatPlayed(12 * 60 + 30), '12 min')
  assert.equal(formatPlayed(3600), '1h 0m')
  assert.equal(formatPlayed(4800), '1h 20m')
  assert.equal(formatPlayed(-5), 'less than a minute')
  assert.equal(formatPlayed(Number.NaN), 'less than a minute')
})

test('orderUnknownGames: running first, then longest played, then newest', () => {
  const list = [entry('a', { seconds: 9000 }), entry('b', { running: true, seconds: 10 }), entry('c', { seconds: 9000, startedAt: 500 }), entry('d', { running: true, seconds: 700 })]
  assert.deepEqual(orderUnknownGames(list).map(item => item.id), ['d', 'b', 'c', 'a'])
  assert.deepEqual(list.map(item => item.id), ['a', 'b', 'c', 'd'], 'the input is not reordered')
})

test('pickUnknownGame: first entry and how many more', () => {
  assert.equal(pickUnknownGame([]), null)
  const picked = pickUnknownGame([entry('a'), entry('b', { running: true }), entry('c')])
  assert.equal(picked.game.id, 'b')
  assert.equal(picked.more, 2)
})

test('unknownGameText: running program', () => {
  const text = unknownGameText(entry('Hades', { title: 'Hades', running: true, seconds: 12 * 60 }))
  assert.equal(text.heading, 'Are you playing Hades?')
  assert.equal(text.detail, "It isn't in your library. Add it to track its playtime; the 12 min so far count too.")
  assert.equal(text.action, 'add')
  assert.equal(text.actionLabel, 'Add to library')
})

test('unknownGameText: running program with under a minute leaves out the count', () => {
  const text = unknownGameText(entry('x', { running: true, seconds: 20 }))
  assert.equal(text.detail, "It isn't in your library. Add it to track its playtime.")
})

test('unknownGameText: finished program', () => {
  const text = unknownGameText(entry('Hades', { title: 'Hades', seconds: 4800 }))
  assert.equal(text.heading, 'You played Hades for 1h 20m')
  assert.equal(text.detail, "It isn't in your library. Add it to keep this time.")
})

test('unknownGameText: store game scans instead of adding', () => {
  const game = entry('Doom', { title: 'Doom', kind: 'store', running: true })
  const first = unknownGameText(game)
  assert.equal(first.action, 'scan')
  assert.equal(first.actionLabel, 'Scan libraries')
  assert.match(first.detail, /store game GameLobbies hasn't found yet/)
  const missed = unknownGameText(game, true)
  assert.equal(missed.action, 'scan')
  assert.match(missed.detail, /scan didn't find it/)
  assert.equal(unknownGameText({ ...game, kind: 'program' }, true).action, 'add', 'a missed scan only matters for store games')
})

test('moreText and neverAskNotice', () => {
  assert.equal(moreText(0), '')
  assert.equal(moreText(3), '3 more')
  assert.equal(neverAskNotice('Hades'), "GameLobbies won't ask about Hades again. You can undo this in Settings.")
})
