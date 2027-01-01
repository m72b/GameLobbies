// Run with `npm run test:web` (Node strips the TypeScript types of backloggd-fields.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { activityList, buildSend, canCancelSend, canDismissSend, canEditRow, canRetrySend, canTick, completionFor, fieldRow, gameSends, isEmptyValue, nothingReason, notYetKey, offeredStatus, oursValues, parseUsual, platformChoices, platformKey, ratingFromBackloggd, ratingToBackloggd, resultGroups, reviewOnItsWay, reviewState, reviewSync, sameValue, sendLabel, sendNeedsAction, setAll, setTick, statusBlocked, statusMayReplace, tickedCount, ticksOf, usualTicks, waitingSend, windowRows, FIELDS } from './backloggd-fields.ts'

const state = (field, extra = {}) => ({ field, known: true, canSet: true, ...extra })
const view = (current = {}, extra = {}) => ({
  read: 'read',
  logs: 1,
  logId: '77',
  current: { status: 'playing', rating: 0, startedOn: '2026-11-03', finishedOn: '', platform: 0, mastered: false, timePlayed: 2520, timeToFinish: 0, review: { text: '', spoilers: false }, ...current },
  fields: FIELDS.map(f => state(f)),
  platforms: [6, 48],
  page: 'https://backloggd.com/games/hades/',
  ...extra
})
const unknown = () => ({ read: 'unknown', message: 'GameLobbies waits before it visits Backloggd again.', waitUntil: 5, current: {}, fields: FIELDS.map(f => state(f, { known: false })), platforms: [], page: 'x' })

test('fieldRow: same, added, replaced, unknown and grey', () => {
  const v = view()
  assert.equal(fieldRow('status', 'playing', v).kind, 'same')
  assert.equal(fieldRow('status', 'playing', v).ticked, false)
  assert.deepEqual([fieldRow('rating', 9, v).kind, fieldRow('rating', 9, v).ticked], ['add', true])
  assert.deepEqual([fieldRow('timePlayed', 3000, v).kind, fieldRow('timePlayed', 3000, v).ticked], ['replace', false])
  assert.deepEqual([fieldRow('status', 'completed', v).kind, fieldRow('status', 'completed', v).ticked], ['replace', false])
  assert.equal(fieldRow('status', 'completed', v, { finishing: true }).ticked, true)
  assert.deepEqual([fieldRow('rating', undefined, v).kind, fieldRow('rating', undefined, v).reasonKey], ['grey', 'nothing'])
  assert.equal(fieldRow('rating', 9, v, { usual: false }).ticked, false)
  assert.equal(fieldRow('review', { text: 'Mine.', spoilers: false }, v).ticked, false, 'the review is never ticked by itself')
  assert.equal(fieldRow('review', { text: 'Mine.', spoilers: false }, v).kind, 'add')
})

test('fieldRow: the backend reason, a finished status and platforms Backloggd lacks', () => {
  const synced = view({}, { fields: FIELDS.map(f => f === 'timePlayed' ? state(f, { canSet: false, reason: 'Backloggd counts your journal days.' }) : state(f)) })
  const row = fieldRow('timePlayed', 3000, synced)
  assert.deepEqual([row.kind, row.reason, canTick(row)], ['grey', 'Backloggd counts your journal days.', false])
  const done = view({ status: 'completed' })
  assert.equal(fieldRow('status', 'playing', done).reasonKey, 'finishedThere')
  assert.equal(fieldRow('status', 'backlog', done).reasonKey, 'finishedThere')
  assert.equal(fieldRow('status', 'abandoned', done).kind, 'replace')
  assert.equal(fieldRow('platform', 130, view()).reasonKey, 'notOffered')
  assert.equal(fieldRow('platform', 6, view()).kind, 'add')
})

test('fieldRow: when Backloggd could not be read nothing is ticked but the finish status', () => {
  const u = unknown()
  assert.deepEqual([fieldRow('rating', 9, u).kind, fieldRow('rating', 9, u).ticked], ['unknown', false])
  assert.equal(fieldRow('status', 'completed', u, { finishing: true }).ticked, true)
  assert.equal(fieldRow('platform', 130, u).kind, 'unknown', 'the offered platforms are unknown too')
})

test('buildSend: only ticked fields that can be sent, with what the window showed', () => {
  const v = view()
  let rows = [fieldRow('status', 'playing', v), fieldRow('rating', 9, v), fieldRow('timePlayed', 3000, v), fieldRow('review', { text: 'x', spoilers: true }, v), fieldRow('finishedOn', undefined, v)]
  assert.equal(tickedCount(rows), 1)
  rows = setTick(rows, 'timePlayed', true)
  rows = setTick(rows, 'status', true)
  const send = buildSend(rows, v)
  assert.deepEqual(send.values, { rating: 9, timePlayed: 3000 })
  assert.equal(send.shown, v.current)
  assert.equal(send.logId, '77')
  const all = setAll(rows, true)
  assert.equal(all.find(r => r.field === 'review').ticked, false, 'Tick all leaves the review')
  assert.equal(tickedCount(setAll(setTick(all, 'review', true), false)), 0)
  assert.deepEqual(usualTicks(rows), { rating: true })
})

test('values: empty, same, ratings and platforms', () => {
  assert.ok(isEmptyValue('status', 'none') && isEmptyValue('rating', 0) && isEmptyValue('finishedOn', '') && isEmptyValue('mastered', false))
  assert.ok(isEmptyValue('review', { text: ' \n', spoilers: false }))
  assert.ok(!isEmptyValue('review', { text: '', spoilers: true }))
  assert.ok(sameValue('review', { text: 'A\r\nB  ', spoilers: false }, { text: 'A\nB', spoilers: false }))
  assert.ok(!sameValue('review', { text: 'A', spoilers: true }, { text: 'A', spoilers: false }))
  assert.ok(!sameValue('rating', undefined, 0))
  assert.equal(ratingToBackloggd(4.5), 9)
  assert.equal(ratingToBackloggd(0.5), 1)
  assert.equal(ratingToBackloggd(0), undefined)
  assert.equal(ratingToBackloggd(null), undefined)
  assert.equal(ratingFromBackloggd(7), 3.5)
  assert.equal(platformKey(6), 'windowsPc')
  assert.equal(platformKey(999), undefined)
  assert.equal(statusBlocked('played', 'playing'), 'finishedThere')
  assert.equal(statusBlocked('wishlist', 'playing'), null)
})

test('reviewSync: not sent, the same, or changed on Backloggd', () => {
  const local = (text, updatedAt = 10, spoilers = false) => ({ text, updatedAt, spoilers })
  const seen = (text, seenAt, source = 'read', spoilers = false) => ({ text, spoilers, source, seenAt })
  assert.equal(reviewSync(local(''), null), 'none')
  assert.equal(reviewSync(local('Hi'), null), 'notOnBackloggd')
  assert.equal(reviewSync(local('Hi\r\n'), seen('Hi', 5)), 'same')
  assert.equal(reviewSync(local('Hi', 10, true), seen('Hi', 5)), 'notOnBackloggd')
  assert.equal(reviewSync(local('Hi', 20), seen('Old', 5)), 'notOnBackloggd')
  assert.equal(reviewSync(local('Hi', 5), seen('Theirs', 20)), 'differs')
  assert.equal(reviewSync(local('Hi', 5), seen('Sent before', 20, 'sent')), 'notOnBackloggd')
})

test('sends: what can be retried or cancelled, and the results', () => {
  const send = state => ({ id: 'f1', gameId: 'g', title: 'G', state, fields: ['rating'], results: [], page: 'x', createdAt: 1, updatedAt: 1 })
  assert.ok(!canCancelSend(send('sending')) && canCancelSend(send('waiting')))
  assert.ok(canRetrySend(send('failed')) && !canRetrySend(send('check')))
  assert.ok(sendNeedsAction(send('check')) && sendNeedsAction(send('needsYou')) && !sendNeedsAction(send('sent')))
  const groups = resultGroups([{ field: 'rating', outcome: 'sent' }, { field: 'status', outcome: 'same' }, { field: 'review', outcome: 'skipped', reason: 'x' }])
  assert.deepEqual(groups.done, ['rating'])
  assert.deepEqual(groups.same, ['status'])
  assert.deepEqual(groups.open.map(r => r.field), ['review'])
})

const at = (day, hour = 20) => new Date(2026, 10, day, hour).getTime()
const session = (id, day, seconds) => ({ id, startedAt: at(day), endedAt: at(day) + seconds * 1000, seconds })
const info = (storeSeconds = {}) => ({ sessions: [session(3, 9, 3600), session(2, 5, 7200), session(1, 3, 3600)], trackedSeconds: 14400, storeSeconds })
const finish = (extra = {}) => ({ id: 7, outcome: 'completed', date: '2026-11-05', sessionId: 2, finishSeconds: 10800, full: true, note: '', ...extra })
const ours = (extra = {}) => ({ status: 'completed', completion: finish(), rating: 4.5, info: info(), seconds: 14400, hoursChanged: false, review: { text: 'Great. \n', updatedAt: 1, spoilers: true }, platform: 6, ...extra })

test('oursValues: everything known about a completed game', () => {
  assert.deepEqual(oursValues(ours()), { status: 'completed', rating: 9, startedOn: '2026-11-03', finishedOn: '2026-11-05', platform: 6, mastered: true, timePlayed: 240, timeToFinish: 180, review: { text: 'Great.', spoilers: true } })
})

test('oursValues: time to finish follows hours chosen in the window', () => {
  const values = oursValues(ours({ seconds: 180000, hoursChanged: true }))
  assert.equal(values.timePlayed, 3000)
  assert.equal(values.timeToFinish, 2940, 'the hour played after the finish is taken off')
  assert.equal(oursValues(ours({ seconds: null, hoursChanged: true })).timeToFinish, undefined)
})

test('oursValues: finish fields only for completed games, and nothing that is not certain', () => {
  const shelved = oursValues(ours({ status: 'shelved', completion: finish({ outcome: 'shelved' }) }))
  assert.deepEqual([shelved.status, shelved.finishedOn, shelved.timeToFinish, shelved.mastered], ['shelved', undefined, undefined, undefined])
  assert.equal(shelved.timePlayed, 240)
  const older = ours({ info: info({ steam: 99999 }) })
  assert.equal(oursValues(older).startedOn, undefined)
  assert.equal(nothingReason('startedOn', older), 'olderPlay')
  assert.equal(oursValues(ours({ info: info({ steam: 14500 }) })).startedOn, '2026-11-03', 'a few minutes of difference are not older play')
  const bare = ours({ status: null, completion: undefined, rating: null, info: { sessions: [], trackedSeconds: 0, storeSeconds: {} }, seconds: 0, review: { text: ' ', updatedAt: null, spoilers: false }, platform: undefined })
  assert.ok(Object.values(oursValues(bare)).every(value => value === undefined))
  assert.deepEqual(FIELDS.map(field => nothingReason(field, bare)), ['noStatus', 'noRating', 'noSessions', 'notCompleted', 'noPlatform', 'notCompleted', 'noHours', 'notCompleted', 'noReview'])
})

test('completionFor: the latest finish of the current status', () => {
  const list = [finish({ id: 2 }), finish({ id: 9, outcome: 'shelved' })]
  assert.equal(completionFor({ status: 'completed', completions: list }).id, 2)
  assert.equal(completionFor({ status: 'playing', completions: list }), undefined)
})

test('windowRows: own ticks win, usual ticks start empty fields, and the review needs its own tick', () => {
  const values = oursValues(ours())
  const v = view({ status: 'playing', startedOn: '' })
  const ticked = rows => rows.filter(row => row.ticked).map(row => row.field)
  assert.deepEqual(ticked(windowRows(values, v, {}, {})), ['rating', 'startedOn', 'finishedOn', 'platform', 'mastered', 'timeToFinish'])
  assert.ok(ticked(windowRows(values, v, {}, {}, true)).includes('status'), 'the finish panel ticks the status')
  assert.ok(!ticked(windowRows(values, v, {}, { rating: false })).includes('rating'))
  assert.ok(!ticked(windowRows(values, v, {}, { review: true })).includes('review'))
  const rows = setTick(windowRows(values, v, {}, {}), 'review', true)
  assert.ok(ticked(windowRows({ ...values, rating: 8 }, v, ticksOf(rows), {})).includes('review'), 'ticks stay when a value is edited')
  assert.ok(!ticked(windowRows({ ...values, rating: undefined }, v, { rating: true }, {})).includes('rating'), 'an emptied value is never sent')
  assert.deepEqual(ticked(windowRows(values, unknown(), {}, {})), [])
})

test('parseUsual keeps only known ticks and never the review', () => {
  assert.deepEqual(parseUsual('{"rating":false,"status":true,"review":true,"other":true,"platform":1}'), { status: true, rating: false })
  assert.deepEqual(parseUsual('not json'), {})
  assert.deepEqual(parseUsual('null'), {})
  assert.deepEqual(parseUsual(null), {})
})

test('editing: rating, dates and platform, but not what Backloggd locks', () => {
  const v = view()
  assert.ok(canEditRow(fieldRow('rating', undefined, v), null))
  assert.ok(canEditRow(fieldRow('platform', 130, v), null), 'another platform can be picked')
  assert.ok(!canEditRow(fieldRow('finishedOn', undefined, v), 'playing') && canEditRow(fieldRow('finishedOn', undefined, v), 'completed'))
  assert.ok(!canEditRow(fieldRow('status', 'playing', v), 'playing'))
  const locked = view({}, { fields: FIELDS.map(f => state(f, { canSet: false, reason: 'x' })) })
  assert.ok(!canEditRow(fieldRow('rating', 9, locked), null))
  assert.deepEqual(platformChoices({ ...v, platforms: [6, 999, 48, 6] }), [6, 48])
  assert.deepEqual(platformChoices({ ...unknown(), oursPlatform: 6 }), [6])
  assert.deepEqual(platformChoices(unknown()), [])
})

const made = (id, state, extra = {}) => ({ id, gameId: 'g', title: 'G', state, fields: ['rating'], results: [], page: 'x', createdAt: 1, updatedAt: 1, ...extra })
const result = (field, outcome) => ({ field, outcome })

test('sendLabel: sent only when every field is confirmed', () => {
  const label = (state, results, fields = results.map(r => r.field)) => sendLabel({ state, results, fields })
  assert.equal(label('sent', [result('rating', 'sent'), result('status', 'same')]), 'sent')
  assert.equal(label('sent', [result('rating', 'same')]), 'same')
  assert.equal(label('sent', [result('rating', 'sent'), result('status', 'notConfirmed')]), 'partly')
  assert.equal(label('sent', [result('rating', 'sent')], ['rating', 'status']), 'partly', 'a field without a result is not confirmed')
  assert.equal(label('sent', [], ['rating']), 'check')
  assert.equal(label('failed', [result('status', 'sent'), result('rating', 'notSent')]), 'partly')
  assert.equal(label('failed', [result('rating', 'notSent')]), 'failed')
  assert.equal(label('check', [result('rating', 'sent')]), 'check')
  assert.equal(label('sending', []), 'sending')
})

test('a send can be cancelled only before it starts, and dismissed when it is over', () => {
  const states = ['waiting', 'sending', 'sent', 'failed', 'check', 'needsYou']
  assert.deepEqual(states.filter(s => canCancelSend(made('f1', s))), ['waiting'])
  assert.deepEqual(states.filter(s => canDismissSend(made('f1', s))), ['sent', 'failed', 'check', 'needsYou'])
})

test('the lists of sends: newest first, one game, what is open stays', () => {
  const list = activityList([{ id: '4', updatedAt: 5 }], [made('f2', 'sent', { updatedAt: 9 }), made('f1', 'sent', { updatedAt: 2 })], 2)
  assert.deepEqual(list.map(item => item.id), ['f2', '4'])
  const done = { results: [result('rating', 'sent')] }
  const sends = [made('f9', 'sent', { gameId: 'other' }), made('f5', 'sent', done), made('f4', 'check'), made('f3', 'sent', done), made('f2', 'sent', { results: [result('rating', 'skipped')] })]
  assert.deepEqual(gameSends(sends, 'g').map(s => s.id), ['f5', 'f4', 'f2'])
  assert.equal(waitingSend([made('f1', 'sending')], 'g'), undefined)
  assert.equal(waitingSend([made('f1', 'waiting')], 'g').id, 'f1')
  assert.ok(reviewOnItsWay([made('f1', 'sending', { fields: ['review'] })], 'g'))
  assert.ok(!reviewOnItsWay([made('f1', 'sent', { fields: ['review'] }), made('f2', 'waiting')], 'g'))
})

test('offeredStatus: only a different status GameLobbies has too, and only while it is current', () => {
  const seen = (status, seenAt = 10) => ({ status, at: seenAt })
  assert.equal(offeredStatus(seen('completed'), 'playing', [], 'g'), 'completed')
  assert.equal(offeredStatus(seen('completed'), null, [], 'g'), 'completed')
  assert.equal(offeredStatus(seen('playing'), 'playing', [], 'g'), null)
  for (const other of ['played', 'retired', 'wishlist', 'none']) assert.equal(offeredStatus(seen(other), 'playing', [], 'g'), null)
  assert.equal(offeredStatus(undefined, 'playing', [], 'g'), null)
  const sent = made('f1', 'sent', { fields: ['status'], updatedAt: 20 })
  assert.equal(offeredStatus(seen('playing'), 'completed', [sent], 'g'), null, 'a send has changed it since')
  assert.equal(offeredStatus(seen('playing', 30), 'completed', [sent], 'g'), 'playing')
})

test('reviewState: both texts stay with the choice while typing, and an empty one there is no conflict', () => {
  const local = { text: 'Mine', updatedAt: 5, spoilers: false }
  const seen = { text: 'Theirs', spoilers: false, source: 'read', seenAt: 20 }
  assert.deepEqual(reviewState(local, seen, null), { sync: 'differs', choose: true, replaces: true })
  const typing = { ...local, text: 'Mine, longer', updatedAt: 30 }
  assert.deepEqual(reviewState(typing, seen, 20), { sync: 'notOnBackloggd', choose: true, replaces: true })
  assert.equal(reviewState(typing, seen, null).choose, false)
  assert.deepEqual(reviewState({ ...typing, text: 'Theirs' }, seen, 20), { sync: 'same', choose: false, replaces: false })
  assert.deepEqual(reviewState(local, { ...seen, text: '' }, null), { sync: 'notOnBackloggd', choose: false, replaces: false })
  assert.equal(reviewSync({ text: '', updatedAt: null, spoilers: false }, seen), 'differs')
  assert.equal(reviewState(local, null, null).replaces, false)
})

test('a ticked status replaces Playing, Backlog or no status even unread, a finished one only if shown', () => {
  for (const open of ['playing', 'backlog', 'none']) assert.equal(statusMayReplace(open, undefined), true, open)
  for (const done of ['completed', 'shelved', 'abandoned', 'retired', 'played']) {
    assert.equal(statusMayReplace(done, undefined), false, done)
    assert.equal(statusMayReplace(done, 'playing'), false, done)
    assert.equal(statusMayReplace(done, done), true, done)
  }
  const row = fieldRow('status', 'completed', unknown(), { finishing: true })
  assert.deepEqual([row.kind, row.ticked, row.reasonKey], ['unknown', true, 'openStatusOnly'])
  assert.equal(fieldRow('rating', 8, unknown()).reasonKey, undefined)
  const sent = buildSend([row], unknown())
  assert.equal(sent.values.status, 'completed')
  assert.equal(sent.shown.status, undefined, 'the read at sending decides')
})

test('results: a change Backloggd made by itself is reported, not a failure', () => {
  const results = [{ field: 'status', outcome: 'sent' }, { field: 'finishedOn', outcome: 'byItself', seen: { finishedOn: '2026-07-20' } }]
  const groups = resultGroups(results)
  assert.deepEqual(groups.open, [])
  assert.deepEqual(groups.changed.map(r => r.field), ['finishedOn'])
  assert.equal(sendLabel({ state: 'sent', fields: ['status'], results }), 'sent')
  assert.equal(sendLabel({ state: 'check', fields: ['rating'], results: [{ field: 'rating', outcome: 'check', seen: { rating: 4 } }] }), 'check')
})

test('a review differing from one already on Backloggd says only the latest changes are missing', () => {
  assert.equal(notYetKey(null), 'accounts.blNotYet')
  assert.equal(notYetKey({ text: '  ' }), 'accounts.blNotYet')
  assert.equal(notYetKey({ text: 'Great game' }), 'accounts.blNotYetChanged')
})
