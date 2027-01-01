import test from 'node:test'
import assert from 'node:assert/strict'
import { canBlock, isBlockableRoute } from './blocked.ts'

const route = (sourceId, appId, launchTarget = 'x://1') => ({ sourceId, appId, launchTarget })

test('store entries can be blocked, your own folders, launchers and links added by hand cannot', () => {
  for (const source of ['steam', 'epic', 'gog-galaxy', 'gog-account', 'playstation-account', 'xbox-appx', 'ea-registry', 'Steam']) {
    assert.equal(isBlockableRoute(route(source, '1')), true, source)
  }
  for (const source of ['local', 'rom', 'custom', 'Custom', 'launcher:abc', 'custom:x', '']) {
    assert.equal(isBlockableRoute(route(source, '1')), false, source)
  }
  assert.equal(isBlockableRoute(route('epic', undefined, 'com.epicgames.launcher://apps/x')), true)
  assert.equal(isBlockableRoute(route('steam', undefined, '')), false)
})

test('a game can be blocked when at least one of its entries can', () => {
  assert.equal(canBlock({ routes: [] }), false)
  assert.equal(canBlock({ routes: [route('local', undefined, 'C:\\Games\\a.exe')] }), false)
  assert.equal(canBlock({ routes: [route('local', undefined, 'C:\\Games\\a.exe'), route('playstation-account', 'yt')] }), true)
})
