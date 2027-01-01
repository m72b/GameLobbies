// Run with `npm run test:web` (Node strips the TypeScript types of rom-watch.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { watchLabel } from './rom-watch.ts'

const status = {
  enabled: true,
  folders: [
    { rootId: 'a', state: 'watching' },
    { rootId: 'b', state: 'copying' },
    { rootId: 'c', state: 'game' },
    { rootId: 'd', state: 'off', reason: 'Folders on network drives can’t be watched.' }
  ]
}

test('each folder state has a plain label', () => {
  assert.deepEqual(watchLabel(status, 'a'), { label: 'Watching', tone: 'ok', reason: undefined })
  assert.equal(watchLabel(status, 'b').label, 'Waiting for a copy to finish')
  assert.equal(watchLabel(status, 'c').label, 'Waiting until your game ends')
  assert.deepEqual(watchLabel(status, 'd'), { label: 'Not watched', tone: '', reason: 'Folders on network drives can’t be watched.' })
})

test('nothing is shown when watching is off or the folder is unknown', () => {
  assert.equal(watchLabel({ ...status, enabled: false }, 'a'), null)
  assert.equal(watchLabel(null, 'a'), null)
  assert.equal(watchLabel(status, 'emulators'), null)
})
