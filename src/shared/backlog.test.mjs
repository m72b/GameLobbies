import test from 'node:test'
import assert from 'node:assert/strict'
import { byYear, filterStatus, finishSeconds, hoursOptions, hoursText, isFinished, parseHours, parseHoursMemory, rememberChoice, secondsAfter, sessionDay, startingChoice, statusCounts, statusFilter } from './backlog.ts'

const H = 3600
const at = (d, h = 20) => new Date(2026, 10, d, h).getTime()
const session = (id, d, hours, h = 20) => ({ id, startedAt: at(d, h), endedAt: at(d, h) + hours * H * 1000, seconds: hours * H })
const sessions = [session(3, 7, 3), session(2, 5, 1), session(1, 3, 2)]

test('50 hours with 4 tracked hours after the picked session gives 46 to finish', () => {
  assert.equal(finishSeconds(50 * H, sessions, { kind: 'session', id: 1 }), 46 * H)
  assert.equal(finishSeconds(50 * H, sessions, { kind: 'session', id: 3 }), 50 * H)
  assert.equal(finishSeconds(2 * H, sessions, { kind: 'session', id: 1 }), 0, 'never below zero')
  assert.equal(finishSeconds(null, sessions, { kind: 'session', id: 1 }), null)
})

test('a chosen day counts that whole day as before the finish', () => {
  assert.equal(secondsAfter(sessions, { kind: 'day', day: '2026-11-05' }), 3 * H)
  assert.equal(secondsAfter(sessions, { kind: 'day', day: '2026-11-04' }), 4 * H)
  assert.equal(secondsAfter(sessions, { kind: 'day', day: '' }), 0)
  assert.equal(secondsAfter(sessions, { kind: 'unknown' }), 0)
  assert.equal(secondsAfter(sessions, { kind: 'session', id: 99 }), 0)
})

test('a session that ends after midnight finishes on the next day', () => {
  assert.equal(sessionDay(session(1, 3, 3, 23)), '2026-11-04')
  assert.equal(sessionDay({ id: 1, startedAt: at(3), endedAt: null, seconds: 5 }), '2026-11-03')
})

test('only sources with hours are offered and stores are never added to GameLobbies', () => {
  const ids = (tracked, stores) => hoursOptions({ trackedSeconds: tracked, storeSeconds: stores }).map(item => [item.id, item.seconds])
  assert.deepEqual(ids(0, {}), [['page', 0], ['own', null]])
  assert.deepEqual(ids(10, { steam: 50 }), [['page', 50], ['gamelobbies', 10], ['steam', 50], ['own', null]])
  assert.deepEqual(ids(60, { steam: 50, gog: 12 }), [['page', 60], ['gamelobbies', 60], ['steam', 50], ['gog', 12], ['steam+gog', 62], ['own', null]])
})

test('hours can be typed with a dot or a comma', () => {
  assert.equal(parseHours('46'), 46 * H)
  assert.equal(parseHours(' 1,5 '), 5400)
  assert.equal(parseHours('0.25'), 900)
  for (const bad of ['', '-1', '1e5', 'ten', '1.234', '1234567', '1:30']) assert.equal(parseHours(bad), null, bad)
  assert.equal(hoursText(5400), '1.5')
  assert.equal(parseHours(hoursText(46 * H)), 46 * H)
})

test('the choice of hours is remembered for a game and for all games', () => {
  const both = hoursOptions({ trackedSeconds: 10, storeSeconds: { steam: 50 } })
  const none = hoursOptions({ trackedSeconds: 10, storeSeconds: {} })
  let memory = parseHoursMemory(null)
  assert.equal(startingChoice(memory, 'a', both), 'page')
  memory = rememberChoice(memory, 'a', 'gamelobbies', false)
  memory = rememberChoice(memory, 'b', 'steam', true)
  memory = parseHoursMemory(JSON.stringify(memory))
  assert.equal(startingChoice(memory, 'a', both), 'gamelobbies')
  assert.equal(startingChoice(memory, 'c', both), 'steam')
  assert.equal(startingChoice(memory, 'c', none), 'page', 'a game without that source uses the default')
  assert.equal(rememberChoice(memory, 'c', 'own', true).all, 'steam', 'a typed number is never the usual choice')
  for (const bad of ['nope', '{"all":"own","games":{"a":"x"}}', '[]', 'null', '5']) assert.deepEqual(parseHoursMemory(bad), { all: 'page', games: {} }, bad)
})

test('statuses have their own view and only used ones are listed', () => {
  assert.equal(filterStatus(statusFilter('shelved')), 'shelved')
  assert.equal(filterStatus('status-view:nope'), undefined)
  assert.equal(filterStatus('Steam'), undefined)
  const entries = [{ gameId: 'a', status: 'backlog' }, { gameId: 'b', status: 'backlog' }, { gameId: 'c', status: 'playing' }, { gameId: 'hidden', status: 'shelved' }]
  assert.deepEqual(statusCounts(entries, new Set(['a', 'b', 'c'])), [{ status: 'playing', count: 1 }, { status: 'backlog', count: 2 }])
  assert.equal(isFinished('completed') && isFinished('abandoned') && !isFinished('playing') && !isFinished(null), true)
})

test('completions are grouped by year with unknown dates last', () => {
  const game = (id, date) => ({ id, gameId: 'g' + id, title: 'G', date, finishSeconds: null, full: false })
  const years = byYear([game(1, null), game(2, '2026-11-03'), game(3, '2024-01-01'), game(4, '2026-01-01')])
  assert.deepEqual(years.map(item => [item.year, item.games.map(g => g.id)]), [['2026', [2, 4]], ['2024', [3]], ['', [1]]])
})
