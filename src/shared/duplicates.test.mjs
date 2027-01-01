// Run with `npm run test:web`.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { bannerText, duplicateGroups, hasNew, keepOrder, parseSeen, sourceName, sourceState, sourcesText } from './duplicates.ts'
import { defaultRoute } from './routes.ts'

const route = (store, extra = {}) => ({ sourceId: store.toLowerCase(), store, launchTarget: store.toLowerCase() + '://1', installed: false, ...extra })
const console_ = () => route('PlayStation', { sourceId: 'playstation-account', launchTarget: 'owned-only:playstation:concept-1' })
const game = (id, title, routes, extra = {}) => ({ id, title, store: routes[0].store, playtimeMinutes: 0, hidden: false, favorite: false, routes, ...extra })
const pair = (id, a, b, status = 'open') => ({ id, kind: 'health-duplicate', status, createdAt: 0, updatedAt: 0, details: { reasons: ['title'], games: [a, b].map(gameId => ({ gameId, title: '', store: '', playtimeMinutes: 0, paths: [] })) } })
const seconds = item => item.playtimeMinutes * 60

test('pairs of the same game become one group, with the copy to keep first', () => {
  const games = [game('ps', 'Hades', [console_()]), game('epic', 'Hades', [route('Epic Games')]), game('steam', 'Hades', [route('Steam', { installed: true })]), game('x', 'Celeste', [route('Steam')]), game('y', 'Celeste', [route('GOG')])]
  const groups = duplicateGroups([pair('1', 'epic', 'ps'), pair('2', 'ps', 'steam'), pair('3', 'epic', 'steam'), pair('4', 'x', 'y')], games, seconds)
  assert.deepEqual(groups.map(group => group.games.map(item => item.id)), [['x', 'y'], ['steam', 'epic', 'ps']])
  assert.deepEqual([...groups[1].itemIds].sort(), ['1', '2', '3'])
})

test('games kept apart, hidden, missing or already decided are never grouped', () => {
  const games = ['a', 'b', 'c'].map(id => game(id, 'Hades', [route('Steam')]))
  const apart = duplicateGroups([pair('1', 'a', 'c'), pair('2', 'b', 'c')], games, seconds)
  assert.deepEqual(apart.map(group => group.games.map(item => item.id)), [['a', 'c'], ['b', 'c']])
  assert.deepEqual(duplicateGroups([pair('1', 'a', 'b', 'resolved'), pair('2', 'a', 'gone')], games, seconds), [])
  assert.deepEqual(duplicateGroups([pair('1', 'a', 'b')], [{ ...games[0], hidden: true }, games[1]], seconds), [])
  assert.deepEqual(duplicateGroups([{ id: '9', kind: 'unreadable', status: 'open', details: {} }], games, seconds), [])
})

test('an installed copy is kept first, then one that runs on a PC, then the most played', () => {
  const list = [game('ps', 'A', [console_()], { playtimeMinutes: 900 }), game('less', 'A', [route('GOG')], { playtimeMinutes: 5 }), game('more', 'A', [route('Steam')], { playtimeMinutes: 50 }), game('here', 'A', [route('Epic Games', { installed: true })])]
  assert.deepEqual(keepOrder(list, seconds).map(item => item.id), ['here', 'more', 'less', 'ps'])
})

test('each copy says where it comes from', () => {
  const launchers = [{ id: 'l1', name: 'My Launcher' }]
  assert.equal(sourceName(route('Custom', { sourceId: 'launcher:l1' }), launchers), 'My Launcher')
  assert.equal(sourceName(route('Custom', { sourceId: 'local', launcherId: 'l1' }), launchers), 'My Launcher')
  assert.equal(sourceName(route('Custom', { sourceId: 'local', launchTarget: 'C:\\Games\\a.exe' }), launchers), 'File on this PC')
  assert.equal(sourceName(route('Steam'), launchers), 'Steam')
  assert.equal(sourceState(console_()), 'Console game')
  assert.equal(sourceState(route('PlayStation', { launchTarget: 'owned-only:playstation:title-CUSA00001_00' })), 'PS4 game')
  assert.equal(sourceState(route('PlayStation', { launchTarget: 'owned-only:playstation:title-PPSA00001_00' })), 'PS5 game')
  assert.equal(sourceState(route('Steam', { installed: true })), 'Installed')
  assert.equal(sourceState(route('Steam')), 'Not installed')
  assert.equal(sourcesText([game('a', 'A', [route('Steam')]), game('b', 'A', [route('GOG')]), game('c', 'A', [console_()])], launchers), 'from Steam, GOG and PlayStation')
})

test('the banner names one game or counts several, and stays away after Later until something new appears', () => {
  const games = [game('a', 'Hades', [route('Steam')]), game('b', 'Hades', [console_()]), game('c', 'Ori', [route('Steam')]), game('d', 'Ori', [route('GOG')])]
  const one = duplicateGroups([pair('1', 'a', 'b')], games, seconds)
  assert.deepEqual(bannerText(one, []), { title: 'Hades is in your library twice', detail: 'From Steam and PlayStation. Merge them into one game?' })
  const two = duplicateGroups([pair('1', 'a', 'b'), pair('2', 'c', 'd')], games, seconds)
  assert.match(bannerText(two, []).title, /^2 games are in your library more than once/)
  const same = ['p', 'q', 'r'].map(id => game(id, 'Saga', [console_()]))
  const three = duplicateGroups([pair('1', 'p', 'q'), pair('2', 'p', 'r'), pair('3', 'q', 'r')], same, seconds)
  assert.deepEqual(bannerText(three, []), { title: 'Saga is in your library 3 times', detail: 'All from PlayStation. Merge them into one game?' })
  assert.match(bannerText(duplicateGroups([pair('1', 'p', 'q')], same, seconds), []).detail, /^Both from PlayStation/)
  assert.equal(hasNew(one, ['1']), false)
  assert.equal(hasNew(two, ['1']), true)
  assert.deepEqual(parseSeen('["1",2]'), ['1'])
  assert.deepEqual(parseSeen('{'), [])
  assert.deepEqual(parseSeen(null), [])
})

test('Play uses an installed copy, and never a console one when there is another', () => {
  assert.equal(defaultRoute([console_(), route('Steam', { installed: true })]), 1)
  assert.equal(defaultRoute([console_(), route('Steam')]), 1)
  assert.equal(defaultRoute([route('Steam'), route('GOG', { installed: true })]), 1)
  assert.equal(defaultRoute([route('Steam'), route('GOG')]), 0)
  assert.equal(defaultRoute([console_()]), 0)
  assert.equal(defaultRoute([]), 0)
})
