import test from 'node:test'
import assert from 'node:assert/strict'
import { withNotes } from './reviews.ts'

test('notes are added below the review and never replace or repeat it', () => {
  assert.equal(withNotes('', ' Nice game \n'), 'Nice game')
  assert.equal(withNotes('Loved it.\n', 'Nice game'), 'Loved it.\n\nNice game')
  assert.equal(withNotes('Loved it.\n\nNice game', 'Nice game'), 'Loved it.\n\nNice game')
  assert.equal(withNotes('Loved it.', '  '), 'Loved it.')
})
