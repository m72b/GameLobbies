import { test } from 'node:test'
import assert from 'node:assert/strict'
import { MAX_VISIBLE, SEEN_LIMIT, dismissNotice, emptyQueue, enqueueNotices, noticeKey, noticeLabel, noticeMeta } from './achievements.ts'

const notice = (id, extra = {}) => ({ provider: 'retroachievements', gameId: 'g1', gameTitle: 'Game', id, name: 'Name ' + id, icon: null, points: 5, hardcore: false, unlockedAt: 1, ...extra })

test('the first three show, the rest wait their turn in order', () => {
  const queue = enqueueNotices(emptyQueue, ['a', 'b', 'c', 'd', 'e'].map(id => notice(id)))
  assert.equal(MAX_VISIBLE, 3)
  assert.deepEqual(queue.shown.map(card => card.id), ['a', 'b', 'c'])
  assert.deepEqual(queue.queued.map(card => card.id), ['d', 'e'])
  const next = dismissNotice(queue, queue.shown[1].key)
  assert.deepEqual(next.shown.map(card => card.id), ['a', 'c', 'd'])
  assert.deepEqual(next.queued.map(card => card.id), ['e'])
  const last = dismissNotice(dismissNotice(next, next.shown[0].key), next.shown[1].key)
  assert.deepEqual(last.shown.map(card => card.id), ['d', 'e'])
  assert.equal(last.queued.length, 0)
})

test('the same unlock is shown once per session, even after it was dismissed', () => {
  let queue = enqueueNotices(emptyQueue, [notice('a'), notice('a')])
  assert.equal(queue.shown.length, 1)
  queue = dismissNotice(queue, queue.shown[0].key)
  assert.equal(queue.shown.length, 0)
  const again = enqueueNotices(queue, [notice('a')])
  assert.equal(again.shown.length, 0)
  assert.equal(again, queue)
})

test('softcore and hardcore are separate notices; providers and games do not collide', () => {
  const queue = enqueueNotices(emptyQueue, [notice('a'), notice('a', { hardcore: true }), notice('a', { provider: 'steam' }), notice('a', { gameId: 'g2' })])
  assert.equal(queue.shown.length + queue.queued.length, 4)
  assert.notEqual(noticeKey(notice('a')), noticeKey(notice('a', { hardcore: true })))
  assert.notEqual(noticeKey(notice('a')), noticeKey(notice('a', { provider: 'steam' })))
  assert.ok(noticeKey(notice('a', { gameId: null, gameTitle: 'Other' })).includes('Other'))
})

test('dismissing something that is not shown changes nothing', () => {
  const queue = enqueueNotices(emptyQueue, [notice('a')])
  assert.equal(dismissNotice(queue, 'nope'), queue)
})

test('the list of seen unlocks stays bounded', () => {
  const many = Array.from({ length: SEEN_LIMIT + 50 }, (_, index) => notice('n' + index))
  const queue = enqueueNotices(emptyQueue, many)
  assert.equal(queue.seen.length, SEEN_LIMIT)
})

test('the text names the provider and the points', () => {
  assert.equal(noticeMeta(notice('a')), 'RetroAchievements \u00b7 5 points')
  assert.equal(noticeMeta(notice('a', { points: null, provider: 'steam' })), 'Steam')
  assert.equal(noticeMeta(notice('a', { points: 1 })), 'RetroAchievements \u00b7 1 point')
  assert.equal(noticeLabel(notice('a', { hardcore: true })), 'Achievement unlocked: Name a, Game, 5 points, hardcore, RetroAchievements')
  assert.equal(noticeLabel(notice('a', { points: null, provider: 'steam' })), 'Achievement unlocked: Name a, Game, Steam')
})
