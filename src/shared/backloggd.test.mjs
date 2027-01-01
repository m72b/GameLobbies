// Run with `npm run test:web` (Node strips the TypeScript types of backloggd.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { allPickable, canAddPast, dayCheck, groupPastSessions, pastAddedText, pastStateText, pastTotals, shortDaysText, toggleDay, totalsText, checkPageInput, entryStateText, formatDay, formatMinutes, gameLine, noticeCandidates, orderEntries, pageLink, pickNotice, pruneDismissed, statusLine, durationText, formatWhen, pastDurationText, waitText } from './backloggd.ts'

const entry = (id, extra = {}) => ({ id, gameId: 'g-' + id, title: 'Game ' + id, day: '2026-12-30', minutes: 45, state: 'sent', first: false, statusNotSet: false, updatedAt: 100, ...extra })
const status = (extra = {}) => ({ state: 'connected', username: 'sam', auto: true, busy: false, entries: [], ...extra })

test('formatMinutes: minutes, then hours and minutes', () => {
  assert.equal(formatMinutes(0), 'less than a minute')
  assert.equal(formatMinutes(0.4), 'less than a minute')
  assert.equal(formatMinutes(Number.NaN), 'less than a minute')
  assert.equal(formatMinutes(45), '45 min')
  assert.equal(formatMinutes(60), '1h 0m')
  assert.equal(formatMinutes(135), '2h 15m')
})

test('formatDay: a local date, other text unchanged', () => {
  assert.equal(formatDay('2026-12-30', 'en-US'), 'Dec 30, 2026')
  assert.equal(formatDay('yesterday'), 'yesterday')
  assert.equal(formatDay('2026-13-45', 'en-US'), '2026-13-45')
  assert.equal(formatDay('2026-02-31', 'en-US'), '2026-02-31')
})

test('orderEntries: newest first, ties keep their order, capped at 50, input untouched', () => {
  const list = [entry('a', { updatedAt: 1 }), entry('b', { updatedAt: 9 }), entry('c', { updatedAt: 9 })]
  assert.deepEqual(orderEntries(list).map(item => item.id), ['b', 'c', 'a'])
  assert.deepEqual(list.map(item => item.id), ['a', 'b', 'c'])
  const many = Array.from({ length: 60 }, (_, i) => entry('e' + i, { updatedAt: i }))
  const ordered = orderEntries(many)
  assert.equal(ordered.length, 50)
  assert.equal(ordered[0].id, 'e59')
})

test('entryStateText: each state in words', () => {
  assert.equal(entryStateText(entry('a', { state: 'waiting' })).label, 'Waiting')
  assert.equal(entryStateText(entry('a', { state: 'sending' })).label, 'Saving…')
  assert.equal(entryStateText(entry('a', { state: 'sent' })).label, 'Logged')
  assert.equal(entryStateText(entry('a', { state: 'sent', first: true })).label, 'Logged · First session')
  assert.equal(entryStateText(entry('a', { state: 'failed' })).tone, 'problem')
  assert.equal(entryStateText(entry('a', { state: 'needsGame' })).tone, 'action')
  assert.equal(entryStateText(entry('a', { state: 'check' })).tone, 'action')
})

test('statusLine: each connection state', () => {
  assert.equal(statusLine(status({ state: 'disconnected' })), 'Not connected.')
  assert.equal(statusLine(status({ state: 'connecting' })), 'Finish signing in in the Backloggd window.')
  assert.equal(statusLine(status()), 'Connected as sam.')
  assert.equal(statusLine(status({ username: undefined })), 'Connected.')
  assert.equal(statusLine(status({ state: 'needsYou', message: 'Signed out.' })), 'Signed out.')
  assert.match(statusLine(status({ state: 'needsYou' })), /sign in again/)
})

test('checkPageInput: addresses and slugs', () => {
  assert.deepEqual(checkPageInput(' hollow-knight '), { ok: true, page: 'hollow-knight' })
  assert.deepEqual(checkPageInput('https://backloggd.com/games/hollow-knight/'), { ok: true, page: 'https://backloggd.com/games/hollow-knight/' })
  assert.equal(checkPageInput('www.backloggd.com/games/half-life-2').ok, true)
  assert.equal(checkPageInput('').ok, false)
  assert.equal(checkPageInput('   ').ok, false)
  assert.equal(checkPageInput('https://example.com/games/hollow-knight/').ok, false)
  assert.equal(checkPageInput('https://backloggd.com.evil.com/games/x/').ok, false)
  assert.equal(checkPageInput('https://backloggd.com/u/sam/').ok, false)
  assert.equal(checkPageInput('https://backloggd.com/games/').ok, false)
  assert.equal(checkPageInput('javascript:alert(1)').ok, false)
  assert.equal(checkPageInput('two words').ok, false)
  assert.equal(checkPageInput('x'.repeat(400)).ok, false)
})

test('gameLine: a game left out of tracking is never logged', () => {
  const line = gameLine({ page: 'https://backloggd.com/games/x/', source: 'igdb', excluded: false }, false, false)
  assert.match(line.text, /left out of playtime tracking/)
  assert.equal(line.page, null)
  assert.equal(line.canExclude, false)
})

test('checkPageInput: tidies what was pasted', () => {
  assert.deepEqual(checkPageInput('Hollow-Knight'), { ok: true, page: 'hollow-knight' })
  assert.deepEqual(checkPageInput('http://www.backloggd.com/games/Hades/?tab=1#x'), { ok: true, page: 'https://backloggd.com/games/hades/' })
})

test('entryStateText: a send that is being checked says so', () => {
  assert.equal(entryStateText(entry('a', { state: 'sending', message: 'Checking whether the last send reached Backloggd.' })).label, 'Checking')
})

test('pageLink: a link from an address or a slug', () => {
  assert.equal(pageLink('hollow-knight'), 'https://backloggd.com/games/hollow-knight/')
  assert.equal(pageLink('https://backloggd.com/games/hollow-knight/'), 'https://backloggd.com/games/hollow-knight/')
  assert.equal(pageLink('backloggd.com/games/hollow-knight/'), 'https://backloggd.com/games/hollow-knight/')
  assert.equal(pageLink('https://example.com/x'), null)
  assert.equal(pageLink(undefined), null)
})

test('gameLine: hidden, excluded, linked and not linked', () => {
  assert.match(gameLine(null, true).text, /never logged/)
  assert.equal(gameLine(null, false).text, 'Checking…')
  assert.equal(gameLine({ excluded: true, source: 'none' }, false).canExclude, false)
  const linked = gameLine({ page: 'hollow-knight', source: 'user', excluded: false }, false)
  assert.equal(linked.page, 'hollow-knight')
  assert.equal(linked.canReset, true)
  assert.equal(gameLine({ page: 'x', source: 'igdb', excluded: false }, false).canReset, false)
  const none = gameLine({ source: 'none', excluded: false }, false)
  assert.equal(none.text, 'Not linked')
  assert.equal(none.page, null)
  assert.equal(none.canExclude, true)
})

test('notices: only needsYou, needsGame and check, never successes', () => {
  assert.deepEqual(noticeCandidates(null), [])
  assert.deepEqual(noticeCandidates(status({ entries: [entry('a'), entry('b', { state: 'failed' }), entry('c', { state: 'waiting' })] })), [])
  assert.deepEqual(noticeCandidates(status({ state: 'disconnected', entries: [entry('a', { state: 'check' })] })), [])
  const list = noticeCandidates(status({ state: 'needsYou', message: 'Sign in again', entries: [entry('a', { state: 'check', updatedAt: 1 }), entry('b', { state: 'needsGame', updatedAt: 2 })] }))
  assert.deepEqual(list.map(item => item.key), ['needsYou', 'b:needsGame', 'a:check'])
  assert.equal(list[0].detail, 'Sign in again')
})

test('pickNotice: skips dismissed ones and counts the rest', () => {
  const s = status({ entries: [entry('a', { state: 'check' }), entry('b', { state: 'needsGame', updatedAt: 200 })] })
  const first = pickNotice(s, [])
  assert.equal(first.notice.key, 'b:needsGame')
  assert.equal(first.more, 1)
  const second = pickNotice(s, ['b:needsGame'])
  assert.equal(second.notice.key, 'a:check')
  assert.equal(second.more, 0)
  assert.equal(pickNotice(s, ['b:needsGame', 'a:check']), null)
})

test('pruneDismissed: forgets what no longer applies', () => {
  const s = status({ entries: [entry('a', { state: 'check' })] })
  assert.deepEqual(pruneDismissed(s, ['a:check', 'b:needsGame', 'needsYou']), ['a:check'])
  assert.deepEqual(pruneDismissed(null, ['a:check']), [])
})

const past = (id, day, extra = {}) => ({ id, startedAt: id * 1000, endedAt: id * 1000 + 600000, seconds: 600, day, state: 'available', ...extra })

test('groupPastSessions: by day, newest first, pickable ids only for available', () => {
  const list = [past(1, '2026-12-01'), past(2, '2026-12-03'), past(3, '2026-12-03', { state: 'sent' }), past(4, '2026-12-03')]
  const days = groupPastSessions(list)
  assert.deepEqual(days.map(day => day.day), ['2026-12-03', '2026-12-01'])
  assert.deepEqual(days[0].sessions.map(item => item.id), [4, 3, 2])
  assert.deepEqual(days[0].pickable, [4, 2])
  assert.deepEqual(allPickable(days), [4, 2, 1])
  assert.deepEqual(list.map(item => item.id), [1, 2, 3, 4], 'the input is not reordered')
  assert.deepEqual(groupPastSessions([]), [])
})

test('pastStateText: words for what cannot be picked', () => {
  assert.equal(pastStateText('available'), null)
  assert.equal(pastStateText('sent'), 'On Backloggd')
  assert.equal(pastStateText('waiting'), 'Waiting to be sent')
  assert.equal(pastStateText('tooOld'), 'Too long ago')
  assert.equal(pastStateText('tooShort'), 'Too short')
})

test('dayCheck and toggleDay: a day picks and clears its available sessions', () => {
  const [day] = groupPastSessions([past(1, '2026-12-03'), past(2, '2026-12-03'), past(3, '2026-12-03', { state: 'tooOld' })])
  assert.equal(dayCheck(day, new Set()), 'none')
  assert.equal(dayCheck(day, new Set([1])), 'some')
  assert.equal(dayCheck(day, new Set([1, 2])), 'all')
  const all = toggleDay(day, new Set([1]))
  assert.deepEqual([...all].sort(), [1, 2])
  assert.equal(all.has(3), false)
  assert.deepEqual([...toggleDay(day, all)], [])
  const none = groupPastSessions([past(9, '2026-12-04', { state: 'sent' })])[0]
  assert.equal(dayCheck(none, new Set()), 'none')
  assert.deepEqual([...toggleDay(none, new Set())], [])
})

test('pastTotals and wording: sessions, days, time and short days', () => {
  const list = [past(1, '2026-12-01'), past(2, '2026-12-01', { seconds: 3600 }), past(3, '2026-12-02', { seconds: 30 }), past(4, '2026-12-03', { state: 'sent' })]
  assert.equal(totalsText(pastTotals(list, new Set())), 'Nothing picked')
  const totals = pastTotals(list, new Set([1, 2, 3, 4]))
  assert.deepEqual(totals, { sessions: 3, days: 2, seconds: 4230, shortDays: ['2026-12-02'] })
  assert.equal(totalsText(totals), '3 sessions on 2 days · 1h 10m')
  assert.match(shortDaysText(totals), /under a minute picked/)
  assert.equal(canAddPast(totals), true, 'a short day is left out, the others are added')
  assert.equal(canAddPast(pastTotals(list, new Set([3]))), false, 'only a short day')
  const fine = pastTotals(list, new Set([1, 2]))
  assert.equal(totalsText(fine), '2 sessions on 1 day · 1h 10m')
  assert.equal(shortDaysText(fine), null)
  assert.equal(canAddPast(fine), true)
  assert.equal(canAddPast(pastTotals(list, new Set())), false)
})

test('pastAddedText: singular and plural', () => {
  assert.equal(pastAddedText(3), '3 days will be added to Backloggd')
  assert.equal(pastAddedText(1), '1 day will be added to Backloggd')
})

test('waitText: a limit or a stop with its time, nothing when it is over', () => {
  const now = new Date(2026, 6, 1, 10, 0).getTime()
  const at = new Date(2026, 6, 1, 11, 30).getTime()
  assert.equal(waitText(status(), now), null)
  assert.equal(waitText(status({ waitUntil: at, waitReason: 'hour' }), now, 'en-GB'), 'Waiting until 11:30: GameLobbies visits Backloggd at most 6 times an hour.')
  assert.match(waitText(status({ waitUntil: at, waitReason: 'rateLimited' }), now, 'en-GB'), /fewer visits\. All sending waits until 11:30\./)
  assert.match(waitText(status({ waitUntil: at, waitReason: 'check' }), now, 'en-GB'), /Even after you answer it/)
  for (const reason of ['day', 'refused', 'page']) assert.match(waitText(status({ waitUntil: at, waitReason: reason }), now, 'en-GB'), /11:30/)
  assert.equal(waitText(status({ waitUntil: now, waitReason: 'day' }), now), null)
  assert.equal(waitText(status({ waitUntil: at, waitReason: 'nonsense' }), now), null)
  assert.match(formatWhen(new Date(2026, 6, 2, 9, 5).getTime(), now, 'en-GB'), /2 Jul.*09:05/)
})

test('pastDurationText: visits of up to a batch of days each, after the queue', () => {
  const now = 1_000_000
  const ends = [now + 2 * 60_000, now + 5 * 60_000, now + 3 * 3_600_000, now + 3 * 86_400_000]
  assert.equal(pastDurationText(0, 20, ends, now), null)
  assert.equal(pastDurationText(5, 20, [], now), null)
  assert.equal(pastDurationText(20, 20, ends, now), 'They are sent within a few minutes.')
  assert.equal(pastDurationText(41, 20, ends, now), 'Sending them takes about 3 hours, because GameLobbies spaces out its visits to Backloggd.')
  assert.match(pastDurationText(1000, 20, ends, now), /about 3 days/)
  assert.equal(durationText(45 * 60_000), '45 min')
  assert.equal(durationText(3_600_000), '1 hour')
})