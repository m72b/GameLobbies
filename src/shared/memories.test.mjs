// Run with `npm run test:web` (Node strips the TypeScript types of memories.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { ACHIEVEMENT_LIMIT, buildTimeline, dayKey, filterTimeline, kindsPresent, limitDays, limitItems, mergeAchievementSets, shotCaption, shotMoment, takenDay, timelineCounts, timelinePictures, unlockDetail, unlockLine } from './memories.ts'

const at = (y, m, d, h = 12, min = 0) => new Date(y, m - 1, d, h, min).getTime()
const shot = (id, extra = {}) => ({ id, gameId: 'g', src: 'lobby-shot://g/' + id + '.png', width: 1, height: 1, addedAt: at(2026, 12, 30, 9), takenAt: null, source: 'user', missing: false, ...extra })
const ach = (id, extra = {}) => ({ id, name: 'N' + id, description: null, hidden: false, icon: null, iconLocked: null, unlocked: true, unlockedAt: at(2026, 12, 29, 15), globalPercent: null, ...extra })
const memory = (id, date, extra = {}) => ({ id, gameId: 'g', date, text: 'memory ' + id, screenshotId: null, createdAt: id, ...extra })

test('day keys follow the local calendar, also around midnight', () => {
  assert.equal(dayKey(at(2026, 12, 29, 23, 59)), '2026-12-29')
  assert.equal(dayKey(at(2026, 12, 30, 0, 1)), '2026-12-30')
  assert.equal(dayKey(at(2026, 1, 5, 0, 0)), '2026-01-05')
})

test('a screenshot just before and just after midnight lands on two days', () => {
  const days = buildTimeline([], [shot('a', { takenAt: at(2026, 12, 29, 23, 59) }), shot('b', { takenAt: at(2026, 12, 30, 0, 1) })], [])
  assert.deepEqual(days.map(item => item.day), ['2026-12-30', '2026-12-29'])
  assert.equal(days[0].screenshots[0].shot.id, 'b')
})

test('an unknown taken time falls back to the added time and says so', () => {
  const one = shot('a', { takenAt: null, addedAt: at(2026, 12, 28, 10) })
  assert.deepEqual(shotMoment(one), { at: one.addedAt, taken: false })
  assert.match(shotCaption(one), /^Added /)
  assert.match(shotCaption(shot('b', { takenAt: at(2026, 12, 1, 8) })), /^Taken /)
  const days = buildTimeline([], [one], [])
  assert.equal(days[0].day, '2026-12-28')
  assert.equal(days[0].screenshots[0].taken, false)
  assert.equal(takenDay(one), null)
  assert.equal(takenDay(shot('c', { takenAt: at(2026, 3, 4, 23, 30) })), '2026-03-04')
})

test('a screenshot linked to a memory is shown with it, once', () => {
  const linked = shot('a', { takenAt: at(2026, 12, 20, 18) })
  const free = shot('b', { takenAt: at(2026, 12, 20, 19) })
  const days = buildTimeline([memory(1, '2026-12-21', { screenshotId: 'a' })], [linked, free], [])
  const written = days.find(item => item.day === '2026-12-21')
  assert.equal(written.written[0].shot.id, 'a')
  const twenty = days.find(item => item.day === '2026-12-20')
  assert.deepEqual(twenty.screenshots.map(item => item.shot.id), ['b'])
  assert.deepEqual(timelinePictures(days).map(item => item.id), ['a', 'b'])
})

test('missing files are skipped', () => {
  const gone = shot('a', { missing: true })
  const days = buildTimeline([memory(1, '2026-12-21', { screenshotId: 'a' })], [gone], [])
  assert.equal(days.length, 1)
  assert.equal(days[0].written[0].shot, null)
  assert.equal(timelinePictures(days).length, 0)
  assert.equal(buildTimeline([], [gone], []).length, 0)
})

test('only unlocked achievements with an unlock date appear, once each', () => {
  const list = [ach('a'), ach('b', { unlockedAt: null }), ach('c', { unlocked: false, unlockedAt: null }), ach('d', { unlocked: false, unlockedAt: at(2026, 12, 29) }), ach('e', { unlockedAt: 0 }), ach('a', { unlockedAt: at(2026, 12, 1) })]
  const days = buildTimeline([], [], list)
  assert.equal(days.length, 1)
  assert.deepEqual(days[0].achievements.map(item => item.achievement.id), ['a'])
  assert.equal(days[0].achievements[0].at, at(2026, 12, 29, 15))
})

test('a day holds written memories, achievements and screenshots, newest first', () => {
  const days = buildTimeline(
    [memory(1, '2026-12-29'), memory(2, '2026-12-01')],
    [shot('a', { takenAt: at(2026, 12, 29, 9) }), shot('b', { takenAt: at(2026, 12, 29, 21) })],
    [ach('x', { unlockedAt: at(2026, 12, 29, 10) }), ach('y', { unlockedAt: at(2026, 12, 29, 20) })])
  assert.deepEqual(days.map(item => item.day), ['2026-12-29', '2026-12-01'])
  assert.deepEqual(days[0].achievements.map(item => item.achievement.id), ['y', 'x'])
  assert.deepEqual(days[0].screenshots.map(item => item.shot.id), ['b', 'a'])
  assert.equal(days[0].written.length, 1)
})

test('counts, filter and the filter buttons', () => {
  const days = buildTimeline([memory(1, '2026-12-29')], [shot('a', { takenAt: at(2026, 12, 25) })], [ach('x')])
  const counts = timelineCounts(days)
  assert.deepEqual(counts, { written: 1, finished: 0, achievements: 1, screenshots: 1 })
  assert.equal(kindsPresent(counts), 3)
  assert.equal(kindsPresent({ written: 0, achievements: 4, screenshots: 0 }), 1)
  assert.equal(filterTimeline(days, 'all').length, 2)
  const onlyShots = filterTimeline(days, 'screenshots')
  assert.deepEqual(onlyShots.map(item => item.day), ['2026-12-25'])
  assert.equal(filterTimeline(days, 'achievements').length, 1)
  assert.equal(filterTimeline(days, 'written')[0].written.length, 1)
})

test('a completion with a date is on the timeline and can be shown alone', () => {
  const done = (id, date) => ({ id, outcome: 'completed', date, sessionId: null, finishSeconds: null, full: false, note: '' })
  const days = buildTimeline([memory(1, '2026-12-29')], [], [], [done(1, '2026-12-29'), done(2, null), done(3, '2026-12-30')])
  assert.deepEqual(days.map(item => [item.day, item.finished.map(entry => entry.id)]), [['2026-12-30', [3]], ['2026-12-29', [1]]])
  assert.equal(timelineCounts(days).finished, 2)
  assert.equal(kindsPresent(timelineCounts(days)), 2)
  assert.ok(filterTimeline(days, 'finished').every(item => item.written.length === 0))
})

test('limits for days and for items within a day', () => {
  const many = Array.from({ length: 9 }, (_, i) => memory(i + 1, '2026-12-' + String(i + 1).padStart(2, '0')))
  const days = buildTimeline(many, [], [])
  assert.equal(limitDays(days, false).length, 5)
  assert.equal(limitDays(days, true).length, 9)
  const items = Array.from({ length: 20 }, (_, i) => i)
  assert.deepEqual(limitItems(items, false, ACHIEVEMENT_LIMIT), { shown: items.slice(0, 6), more: 14 })
  assert.deepEqual(limitItems(items, true, ACHIEVEMENT_LIMIT), { shown: items, more: 0 })
  assert.deepEqual(limitItems([1, 2], false, 6), { shown: [1, 2], more: 0 })
})

test('large inputs stay quick', () => {
  const list = Array.from({ length: 5000 }, (_, i) => ach('a' + i, { unlockedAt: at(2026, 1, 1) + i * 3_600_000 }))
  const shots = Array.from({ length: 200 }, (_, i) => shot('s' + i, { takenAt: at(2026, 1, 1) + i * 86_400_000 }))
  const start = Date.now()
  const days = buildTimeline([], shots, list)
  assert.ok(Date.now() - start < 500)
  assert.equal(timelineCounts(days).achievements, 5000)
})

const sets = (steamList, retroList, other = false) => [{ provider: 'steam', achievements: steamList, otherAccount: other }, { provider: 'retroachievements', achievements: retroList, otherAccount: false }]

test('a game with two providers uses both sets; the same provider and id counts once', () => {
  const merged = mergeAchievementSets(sets([ach('1'), ach('2')], [ach('1', { unlockedAt: at(2026, 12, 29, 16), points: 10 }), ach('1', { unlockedAt: at(2026, 12, 29, 17) })]))
  assert.equal(merged.length, 3)
  const days = buildTimeline([], [], merged)
  assert.equal(days[0].achievements.length, 3)
  assert.deepEqual(days[0].achievements.map(item => item.achievement.provider + ':' + item.achievement.id).sort(), ['retroachievements:1', 'steam:1', 'steam:2'])
})

test('a locked copy never hides an unlocked one of the same provider and id', () => {
  const merged = mergeAchievementSets(sets([], [ach('1', { unlocked: false, unlockedAt: null }), ach('1', { points: 5 })]))
  assert.equal(merged.length, 1)
  assert.equal(merged[0].unlocked, true)
  assert.equal(merged[0].points, 5)
})

test('the provider and the points are named in the timeline text', () => {
  const retro = { provider: 'retroachievements', otherAccount: false }
  assert.equal(unlockLine(retro, '3:04 PM', true), 'Unlocked on RetroAchievements at 3:04 PM')
  assert.equal(unlockLine({ provider: 'steam', otherAccount: false }, '3:04 PM', true), 'Unlocked on Steam at 3:04 PM')
  assert.equal(unlockLine({ provider: 'steam', otherAccount: false }, '3:04 PM', false), 'Achievement unlocked at 3:04 PM')
  assert.equal(unlockLine({ provider: 'steam', otherAccount: true }, '3:04 PM', true), 'Unlocked on another Steam account at 3:04 PM')
  assert.equal(unlockLine({}, '3:04 PM', false), 'Achievement unlocked at 3:04 PM')
  assert.equal(unlockDetail({ points: 10, hardcore: true }), '10 points \u00b7 Hardcore')
  assert.equal(unlockDetail({ points: 1, hardcore: false }), '1 point')
  assert.equal(unlockDetail({ points: null, hardcore: false }), '')
  assert.equal(unlockDetail({}), '')
})