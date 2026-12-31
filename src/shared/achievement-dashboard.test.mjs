import { test } from 'node:test'
import assert from 'node:assert/strict'
import { dashboardTotals, emptyText, filterGames, gameBarPercent, gameProgressText, openTarget, providerNote, recentUnlocks, sortGames, unlockTarget, visibleProviders, needsFirstLoad, retroSignature } from './achievements.ts'

const game = (title, extra = {}) => ({ provider: 'steam', externalId: title, gameId: null, title, consoleName: null, icon: null, cover: null, unlocked: 0, hardcore: null, total: 10, percent: 0, points: null, lastUnlockAt: null, state: 'notStarted', url: null, ...extra })
const unlock = (id, at, extra = {}) => ({ provider: 'steam', externalId: '1', gameId: null, gameTitle: 'Game', id, name: 'Name ' + id, description: null, icon: null, points: null, hardcore: false, unlockedAt: at, ...extra })

test('games sort by last unlock, then title', () => {
  const list = [game('Zed'), game('Alpha'), game('Old', { lastUnlockAt: 100 }), game('New', { lastUnlockAt: 300 }), game('Beta', { lastUnlockAt: 300 })]
  assert.deepEqual(sortGames(list).map(item => item.title), ['Beta', 'New', 'Old', 'Alpha', 'Zed'])
})

test('provider and state filters', () => {
  const list = [
    game('A', { state: 'inProgress', unlocked: 2, percent: 20 }),
    game('B', { provider: 'retroachievements', externalId: '7', state: 'completed', unlocked: 10, percent: 100 }),
    game('C', { provider: 'retroachievements', externalId: '8', state: 'inProgress', unlocked: 1, percent: 10 }),
    game('D', { state: 'unknown' })
  ]
  assert.equal(filterGames(list, 'all', 'all').length, 4)
  assert.deepEqual(filterGames(list, 'steam', 'all').map(item => item.title), ['A', 'D'])
  assert.deepEqual(filterGames(list, 'retroachievements', 'all').map(item => item.title), ['B', 'C'])
  assert.deepEqual(filterGames(list, 'all', 'inProgress').map(item => item.title), ['A', 'C'])
  assert.deepEqual(filterGames(list, 'all', 'completed').map(item => item.title), ['B'])
  assert.deepEqual(filterGames(list, 'retroachievements', 'inProgress').map(item => item.title), ['C'])
})

test('the same provider and id is listed once; the same id under two providers is kept', () => {
  const list = [game('A', { externalId: '5' }), game('A again', { externalId: '5' }), game('A', { provider: 'retroachievements', externalId: '5' })]
  assert.equal(filterGames(list, 'all', 'all').length, 2)
})

test('recent unlocks are newest first, filtered by provider, without repeats', () => {
  const list = [unlock('a', 100), unlock('b', 300), unlock('c', 200, { provider: 'retroachievements', externalId: '9' }), unlock('a', 100, { hardcore: true }), unlock('b', 300)]
  assert.deepEqual(recentUnlocks(list, 'all').map(item => item.id), ['b', 'c', 'a'])
  assert.equal(recentUnlocks(list, 'all').find(item => item.id === 'a').hardcore, true)
  assert.deepEqual(recentUnlocks(list, 'retroachievements').map(item => item.id), ['c'])
  assert.deepEqual(recentUnlocks(list, 'steam').map(item => item.id), ['b', 'a'])
  assert.deepEqual(recentUnlocks([], 'all'), [])
})

test('totals leave games with unknown progress out of every figure', () => {
  const list = [
    game('A', { state: 'inProgress', unlocked: 5, total: 10, points: { earned: 50, total: 200 } }),
    game('B', { state: 'completed', unlocked: 10, total: 10, points: { earned: 100, total: 100 } }),
    game('C', { state: 'notStarted', unlocked: 0, total: 20 }),
    game('D', { state: 'unknown', unlocked: 0, total: 99 })
  ]
  assert.deepEqual(dashboardTotals(list), { games: 3, completed: 1, inProgress: 1, unknown: 1, unlocked: 15, total: 40, percent: 38, points: 150 })
  assert.deepEqual(dashboardTotals([game('D', { state: 'unknown' })]), { games: 0, completed: 0, inProgress: 0, unknown: 1, unlocked: 0, total: 0, percent: null, points: null })
  assert.equal(dashboardTotals([]).percent, null)
})

test('unknown progress reads as not loaded and has no bar', () => {
  assert.equal(gameProgressText(game('A', { state: 'unknown' })), 'Progress not loaded')
  assert.equal(gameBarPercent(game('A', { state: 'unknown', percent: 0 })), null)
  assert.equal(gameProgressText(game('A', { state: 'notStarted', unlocked: 0, total: 12 })), '0 of 12 unlocked')
  assert.equal(gameProgressText(game('A', { state: 'inProgress', unlocked: 12, total: 40, hardcore: 8 })), '12 of 40 unlocked, 8 hardcore')
  assert.equal(gameProgressText(game('A', { state: 'inProgress', unlocked: 0, total: 40, hardcore: 0 })), '0 of 40 unlocked')
  assert.equal(gameBarPercent(game('A', { state: 'inProgress', percent: 133 })), 100)
})

test('a row opens the library game, else the official page, else nothing', () => {
  assert.deepEqual(openTarget(game('A', { gameId: 'g1', url: 'https://x' })), { kind: 'library', gameId: 'g1' })
  assert.deepEqual(openTarget(game('A', { url: 'https://retroachievements.org/game/1' })), { kind: 'external', url: 'https://retroachievements.org/game/1' })
  assert.equal(openTarget(game('A')), null)
})

test('a problem in one provider never hides the other', () => {
  const dashboard = { providers: [
    { provider: 'retroachievements', ready: false, problem: { kind: 'rejected', message: 'The key was refused.' }, updatedAt: null },
    { provider: 'steam', ready: true, problem: null, updatedAt: 5 }
  ] }
  assert.deepEqual(visibleProviders(dashboard, 'all').map(item => item.provider), ['steam', 'retroachievements'])
  assert.deepEqual(visibleProviders(dashboard, 'steam').map(item => item.provider), ['steam'])
  assert.equal(providerNote(dashboard.providers[1]), null)
  assert.equal(providerNote(dashboard.providers[0]).message, 'The key was refused.')
  assert.equal(providerNote(dashboard.providers[0]).kind, 'problem')
  const idle = providerNote({ provider: 'retroachievements', ready: false, problem: null, updatedAt: null })
  assert.equal(idle.kind, 'notReady')
  assert.match(idle.message, /username and Web API key/)
  assert.match(providerNote({ provider: 'steam', ready: false, problem: null, updatedAt: null }).message, /Steam achievements/)
})

test('empty texts follow the filters', () => {
  const ready = [{ provider: 'steam', ready: true, problem: null, updatedAt: 1 }]
  assert.equal(emptyText('all', 'all', []), 'No achievements to show yet.')
  assert.equal(emptyText('all', 'recent', ready), 'Nothing unlocked recently.')
  assert.equal(emptyText('all', 'inProgress', ready), 'No games in progress.')
  assert.equal(emptyText('all', 'completed', ready), 'No completed games yet.')
  assert.equal(emptyText('retroachievements', 'all', ready), 'No RetroAchievements games with achievements yet.')
  assert.equal(emptyText('all', 'all', ready), 'No games with achievements yet.')
})

test('an unlock opens the library game, else the RetroAchievements page', () => {
  assert.deepEqual(unlockTarget(unlock('a', 1, { gameId: 'g1' })), { kind: 'library', gameId: 'g1' })
  assert.deepEqual(unlockTarget(unlock('a', 1, { provider: 'retroachievements', externalId: '77' })), { kind: 'external', url: 'https://retroachievements.org/game/77' })
  assert.equal(unlockTarget(unlock('a', 1)), null)
  assert.equal(unlockTarget(unlock('a', 1, { provider: 'retroachievements', externalId: 'x/../y' })), null)
})

test('progress from another Steam account is never counted as yours', () => {
  const row = { provider: 'steam', externalId: '1', gameId: null, title: 'A', consoleName: null, icon: null, cover: null, unlocked: 5, hardcore: null, total: 10, percent: 50, points: null, lastUnlockAt: null, state: 'inProgress', url: null, otherAccount: false }
  const totals = dashboardTotals([row, { ...row, externalId: '2', unlocked: 10, state: 'completed', otherAccount: true }])
  assert.deepEqual([totals.games, totals.unlocked, totals.total, totals.completed], [1, 5, 10, 0])
})

test('a freshly matched game loads its progress once and only then', () => {
  const view = { provider: 'retroachievements', source: { provider: 'retroachievements', externalId: '1', manual: false }, checked: false, problem: null, match: { status: 'matched', by: 'hash', reason: null, candidates: [] } }
  assert.equal(needsFirstLoad(view), true)
  assert.equal(needsFirstLoad({ ...view, checked: true }), false)
  assert.equal(needsFirstLoad({ ...view, problem: { kind: 'network', message: '' } }), false)
  assert.equal(needsFirstLoad({ ...view, source: null, match: { ...view.match, status: 'pending' } }), false)
  assert.equal(needsFirstLoad({ ...view, provider: 'steam', match: null }), false)
})

test('matching progress alone does not reload an open page', () => {
  const status = { keySet: true, username: 'player', enabled: true, last: null, matching: { done: 1, total: 9 } }
  assert.equal(retroSignature(status), retroSignature({ ...status, matching: { done: 5, total: 9 } }))
  assert.notEqual(retroSignature(status), retroSignature({ ...status, matching: null }))
  assert.notEqual(retroSignature(status), retroSignature({ ...status, enabled: false }))
})
