import test from 'node:test'
import assert from 'node:assert/strict'
import { beatTimeInput, beatTimeLabel, parseBeatTime, shownTimes } from './beat-times.ts'

const seconds = text => {
  const result = parseBeatTime(text)
  return result.ok ? result.seconds : result.reason
}

test('hours are read in every accepted way', () => {
  const h = 3600
  assert.equal(seconds('46'), 46 * h)
  assert.equal(seconds(' 46.5 '), 46.5 * h)
  assert.equal(seconds('46,5'), 46.5 * h)
  assert.equal(seconds('46½'), 46.5 * h)
  assert.equal(seconds('46 ½ h'), 46.5 * h)
  assert.equal(seconds('½'), 0.5 * h)
  assert.equal(seconds('46h'), 46 * h)
  assert.equal(seconds('46 H'), 46 * h)
  assert.equal(seconds('46h 30m'), 46.5 * h)
  assert.equal(seconds('46h30m'), 46.5 * h)
  assert.equal(seconds('30m'), 1800)
  assert.equal(seconds('90m'), 5400)
  assert.equal(seconds('٤٦'), 46 * h)
  assert.equal(seconds('٤٦٫٥'), 46.5 * h)
  assert.equal(seconds('٤٦،٥'), 46.5 * h)
  assert.equal(seconds('٤٦h ٣٠m'), 46.5 * h)
  assert.equal(seconds('۴۶'), 46 * h)
  assert.equal(seconds('1m'), 60)
  assert.equal(seconds('10000'), 36_000_000)
  assert.equal(seconds(''), null)
  assert.equal(seconds('   '), null)
})

test('anything else is refused', () => {
  for (const text of ['abc', '46 hours', '-5', '4e1', '46.555', '46h 60m', '1.5h 30m', 'h', 'm', '46m 2h', '½½', '46h 30', '0x10', '46..5', '1,000', '46 30'])
    assert.equal(seconds(text), 'format', text)
  for (const text of ['0', '0.01', '0m', '10000.5', '999999'])
    assert.equal(seconds(text), 'range', text)
})

test('times are shown like IGDB’s and come back unchanged in the form', () => {
  assert.equal(beatTimeLabel(46 * 3600), '46 h')
  assert.equal(beatTimeLabel(49.5 * 3600), '49½ h')
  assert.equal(beatTimeLabel(49.3 * 3600), '49½ h')
  assert.equal(beatTimeLabel(60), '½ h')
  assert.equal(beatTimeLabel(1800), '½ h')
  assert.equal(beatTimeInput(null), '')
  assert.equal(beatTimeInput(46 * 3600), '46')
  assert.equal(beatTimeInput(46.5 * 3600), '46.5')
  assert.equal(beatTimeInput(46 * 3600 + 20 * 60), '46h 20m')
  assert.equal(beatTimeInput(20 * 60), '20m')
  for (const value of [60, 1800, 46 * 3600 + 60, 36_000_000]) assert.deepEqual(parseBeatTime(beatTimeInput(value)), { ok: true, seconds: value })
})

test('own times replace IGDB’s completely and are never mixed with them', () => {
  const igdb = { mainStory: '10 h', mainExtras: '20 h', completionist: '30 h', count: 7 }
  assert.deepEqual(shownTimes(null, igdb), { source: 'igdb', values: ['10 h', '20 h', '30 h'], count: 7 })
  assert.deepEqual(shownTimes({ mainSeconds: null, extrasSeconds: 5 * 3600, completeSeconds: null }, igdb), { source: 'own', values: [undefined, '5 h', undefined] })
  assert.deepEqual(shownTimes({ mainSeconds: null, extrasSeconds: null, completeSeconds: null }, igdb).source, 'igdb')
  assert.deepEqual(shownTimes(null, undefined), { source: 'none' })
  assert.deepEqual(shownTimes(null, { count: 3 }), { source: 'none' })
  assert.deepEqual(shownTimes({ mainSeconds: 3600, extrasSeconds: null, completeSeconds: null }, undefined), { source: 'own', values: ['1 h', undefined, undefined] })
})
