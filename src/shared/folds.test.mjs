import test from 'node:test'
import assert from 'node:assert/strict'
import { firstLine, parseFolds, toggleFold } from './folds.ts'

test('open sections are read safely', () => {
  assert.deepEqual(parseFolds(null), [])
  assert.deepEqual(parseFolds('not json'), [])
  assert.deepEqual(parseFolds('{"notes":true}'), [])
  assert.deepEqual(parseFolds('["notes",3,"memories"]'), ['notes', 'memories'])
})

test('opening and folding a section keeps the others', () => {
  assert.deepEqual(toggleFold(['notes'], 'memories', true), ['notes', 'memories'])
  assert.deepEqual(toggleFold(['notes'], 'notes', true), ['notes'])
  assert.deepEqual(toggleFold(['notes', 'memories'], 'notes', false), ['memories'])
})

test('the notes summary is the first written line', () => {
  assert.equal(firstLine('\n  \r\n  Use the bow \nmore'), 'Use the bow')
  assert.equal(firstLine(''), '')
})
