// Run with `npm run test:web` (Node strips the TypeScript types of achievements.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HIDDEN_DESCRIPTION, HIDDEN_NAME, clampPercent, filterAchievements, formatPercent, mayHaveNewCredentials, orderAchievements, parseSteamAppId, summaryText, toRow, uniqueById, visibleAchievements, originNote, noProgressNote, settingsPage } from './achievements.ts'

const make = (id, extra = {}) => ({ id, name: 'Name ' + id, description: 'About ' + id, hidden: false, icon: 'https://x/' + id + '.jpg', iconLocked: 'https://x/' + id + '_gray.jpg', unlocked: false, unlockedAt: null, globalPercent: null, ...extra })

test('App IDs are read from digits and from store addresses', () => {
  assert.equal(parseSteamAppId('620'), '620')
  assert.equal(parseSteamAppId('  620 '), '620')
  assert.equal(parseSteamAppId('https://store.steampowered.com/app/620/Portal_2/'), '620')
  assert.equal(parseSteamAppId('store.steampowered.com/app/620'), '620')
  assert.equal(parseSteamAppId('https://store.steampowered.com/app/1245620?l=german'), '1245620')
  assert.equal(parseSteamAppId('https://steamcommunity.com/app/440/'), '440')
  assert.equal(parseSteamAppId(''), null)
  assert.equal(parseSteamAppId('0'), null)
  assert.equal(parseSteamAppId('portal 2'), null)
  assert.equal(parseSteamAppId('https://example.com/app/620'), null)
  assert.equal(parseSteamAppId('https://evil.com/?u=store.steampowered.com/app/620'), null)
  assert.equal(parseSteamAppId('12345678901'), null)
})

test('unlocked come first (newest first), locked keep the game order', () => {
  const list = [make('a'), make('b', { unlocked: true, unlockedAt: 100 }), make('c'), make('d', { unlocked: true, unlockedAt: 300 }), make('e', { unlocked: true, unlockedAt: 200 })]
  assert.deepEqual(orderAchievements(list).map(item => item.id), ['d', 'e', 'b', 'a', 'c'])
  // unlocked without a date stay stable after the dated ones
  const same = [make('x', { unlocked: true }), make('y', { unlocked: true }), make('z', { unlocked: true, unlockedAt: 5 })]
  assert.deepEqual(orderAchievements(same).map(item => item.id), ['z', 'x', 'y'])
})

test('a duplicate id is rendered once, and an unlocked copy wins', () => {
  const list = [make('a'), make('b'), make('a', { unlocked: true, unlockedAt: 9 }), make('b')]
  const out = uniqueById(list)
  assert.deepEqual(out.map(item => item.id), ['a', 'b'])
  assert.equal(out[0].unlocked, true)
  assert.equal(orderAchievements(list).length, 2)
})

test('filters and the collapsed list', () => {
  const list = Array.from({ length: 12 }, (_, i) => make('a' + i, i < 3 ? { unlocked: true, unlockedAt: i + 1 } : {}))
  assert.equal(filterAchievements(list, 'unlocked').length, 3)
  assert.equal(filterAchievements(list, 'locked').length, 9)
  assert.equal(filterAchievements(list, 'all').length, 12)
  const collapsed = visibleAchievements(list, 'all', false)
  assert.equal(collapsed.rows.length, 8)
  assert.equal(collapsed.matching, 12)
  assert.equal(visibleAchievements(list, 'all', true).rows.length, 12)
  assert.equal(visibleAchievements(list, 'locked', false).matching, 9)
})

test('a hidden locked achievement carries nothing real', () => {
  const secret = make('s', { hidden: true, name: 'The Cake', description: 'The cake is a lie', icon: 'https://x/real.jpg', iconLocked: 'https://x/real_gray.jpg', globalPercent: 3.2 })
  const row = toRow(secret, false)
  assert.equal(row.masked, true)
  assert.equal(row.name, HIDDEN_NAME)
  assert.equal(row.description, HIDDEN_DESCRIPTION)
  assert.equal(row.icon, null)
  assert.equal(row.globalPercent, 3.2)
  const text = JSON.stringify(row)
  assert.ok(!/Cake|lie|real/.test(text), 'no real text in ' + text)
})

test('revealing or unlocking shows a hidden achievement normally', () => {
  const secret = make('s', { hidden: true, name: 'The Cake', description: 'The cake is a lie' })
  const revealed = toRow(secret, true)
  assert.equal(revealed.masked, false)
  assert.equal(revealed.name, 'The Cake')
  assert.equal(revealed.icon, 'https://x/s_gray.jpg')
  const unlocked = toRow({ ...secret, unlocked: true, unlockedAt: 1 }, false)
  assert.equal(unlocked.masked, false)
  assert.equal(unlocked.name, 'The Cake')
  assert.equal(unlocked.icon, 'https://x/s.jpg')
})

test('plain rows use the locked icon only while locked and fall back to the id', () => {
  assert.equal(toRow(make('a'), false).icon, 'https://x/a_gray.jpg')
  assert.equal(toRow(make('a', { iconLocked: null }), false).icon, 'https://x/a.jpg')
  assert.equal(toRow(make('a', { icon: null, iconLocked: null }), false).icon, null)
  assert.equal(toRow(make('a', { name: '' }), false).name, 'a')
  assert.equal(toRow(make('a', { description: '  ' }), false).description, null)
})

test('global percentages read well', () => {
  assert.equal(formatPercent(73.94), '73.9%')
  assert.equal(formatPercent(12.3), '12.3%')
  assert.equal(formatPercent(0.04), '<0.1%')
  assert.equal(formatPercent(0.1), '0.1%')
  assert.equal(formatPercent(100), '100%')
  assert.equal(formatPercent(99.99), '100%')
  assert.equal(formatPercent(50), '50%')
  assert.equal(formatPercent(0), '0%')
  assert.equal(formatPercent(null), '')
  assert.equal(formatPercent(Number.NaN), '')
})

test('the summary does not claim progress when it is unknown', () => {
  assert.equal(summaryText({ total: 50, unlocked: 12, progress: 'recorded' }), '12 of 50 unlocked')
  assert.equal(summaryText({ total: 50, unlocked: 0, progress: 'none' }), '0 of 50 unlocked')
  assert.equal(summaryText({ total: 50, unlocked: 0, progress: 'unknown' }), '50 achievements')
  assert.equal(summaryText({ total: 1, unlocked: 0, progress: 'unknown' }), '1 achievement')
})

test('bar values stay in range', () => {
  assert.equal(clampPercent(24), 24)
  assert.equal(clampPercent(-5), 0)
  assert.equal(clampPercent(140), 100)
  assert.equal(clampPercent(Number.NaN), 0)
})

test('only credential problems send a person to settings', () => {
  assert.equal(mayHaveNewCredentials({ problem: { kind: 'missingKey', message: '' } }), true)
  assert.equal(mayHaveNewCredentials({ problem: { kind: 'rejected', message: '' } }), true)
  assert.equal(mayHaveNewCredentials({ problem: { kind: 'private', message: '' } }), false)
  assert.equal(mayHaveNewCredentials({ problem: null }), false)
})

test('each store sends a person to its own settings page and names itself', () => {
  assert.equal(settingsPage('steam').section, 'api-keys')
  assert.equal(settingsPage('gog').section, 'accounts')
  assert.equal(mayHaveNewCredentials({ problem: { kind: 'missingSignIn', message: '' } }), true)
  assert.match(noProgressNote({ provider: 'gog', manual: false }), /GOG Galaxy/)
  assert.doesNotMatch(noProgressNote({ provider: 'gog', manual: false }), /Steam/)
  assert.match(noProgressNote({ provider: 'steam', manual: true }), /outside Steam/)
  assert.doesNotMatch(noProgressNote({ provider: 'steam', manual: false }), /outside Steam/)
})

test('progress that is not the account\'s online record says where it is from', () => {
  assert.equal(originNote({ progress: 'recorded', progressOrigin: 'account' }), '')
  assert.match(originNote({ progress: 'recorded', progressOrigin: 'thisPc' }), /Steam app on this PC/)
  assert.match(originNote({ progress: 'recorded', progressOrigin: 'otherAccount' }), /another Steam account/)
  assert.equal(originNote({ progress: 'none', progressOrigin: 'thisPc' }), '')
  assert.equal(originNote({ progress: 'unknown', progressOrigin: null }), '')
})
