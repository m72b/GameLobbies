// Run with `npm run test:web` (Node strips the TypeScript types of achievements.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { HIDDEN_DESCRIPTION, HIDDEN_NAME, PROVIDERS, barPercents, clampPercent, filterAchievements, fixedInSettings, formatPercent, gameLine, matchText, matchingText, mayHaveNewCredentials, orderAchievements, parseRetroGameId, parseSourceId, parseSteamAppId, pickProvider, pointsLabel, pointsSummary, providerName, retroGameUrl, retroStage, showProviderSwitch, summaryText, toRow, uniqueById, viewSummary, visibleAchievements, originNote, noProgressNote, settingsPage } from './achievements.ts'

const make = (id, extra = {}) => ({ id, name: 'Name ' + id, description: 'About ' + id, hidden: false, icon: 'https://x/' + id + '.jpg', iconLocked: 'https://x/' + id + '_gray.jpg', unlocked: false, unlockedAt: null, globalPercent: null, points: null, hardcore: false, hardcoreAt: null, ...extra })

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

test('the provider lookup names both providers and keeps Steam as it was', () => {
  assert.equal(PROVIDERS.steam.name, 'Steam')
  assert.equal(PROVIDERS.steam.idLabel, 'Steam App ID')
  assert.equal(PROVIDERS.retroachievements.name, 'RetroAchievements')
  assert.match(PROVIDERS.retroachievements.idHelp, /retroachievements\.org\/game\/1/)
  assert.equal(PROVIDERS.retroachievements.icon, 'retroachievements')
  assert.equal(providerName('retroachievements'), 'RetroAchievements')
  assert.equal(providerName('other'), 'the store')
  assert.equal(retroGameUrl(1234), 'https://retroachievements.org/game/1234')
})

test('RetroAchievements game ids are read from digits and from game addresses', () => {
  assert.equal(parseRetroGameId('1234'), '1234')
  assert.equal(parseRetroGameId('  1234 '), '1234')
  assert.equal(parseRetroGameId('https://retroachievements.org/game/1234'), '1234')
  assert.equal(parseRetroGameId('retroachievements.org/game/1234/'), '1234')
  assert.equal(parseRetroGameId('https://www.retroachievements.org/game/1234?x=1'), '1234')
  assert.equal(parseRetroGameId('007'), '7')
  assert.equal(parseRetroGameId(''), null)
  assert.equal(parseRetroGameId('0'), null)
  assert.equal(parseRetroGameId('sonic'), null)
  assert.equal(parseRetroGameId('1234567890'), null)
  assert.equal(parseRetroGameId('https://example.com/game/1234'), null)
  assert.equal(parseRetroGameId('https://evil.com/?u=retroachievements.org/game/1234'), null)
  assert.equal(parseRetroGameId('https://store.steampowered.com/app/620'), null)
  assert.equal(parseSourceId('retroachievements', 'retroachievements.org/game/9'), '9')
  assert.equal(parseSourceId('steam', 'store.steampowered.com/app/620'), '620')
  assert.equal(parseSourceId('steam', 'retroachievements.org/game/9'), null)
})

test('the provider switch appears only with two providers and falls back to the first', () => {
  assert.equal(showProviderSwitch(['steam']), false)
  assert.equal(showProviderSwitch(['retroachievements', 'steam']), true)
  assert.equal(pickProvider(null, ['retroachievements', 'steam']), 'retroachievements')
  assert.equal(pickProvider('steam', ['retroachievements', 'steam']), 'steam')
  assert.equal(pickProvider('steam', ['retroachievements']), 'retroachievements')
  assert.equal(pickProvider('steam', []), null)
})

test('the RetroAchievements summary shows softcore and hardcore and never invents progress', () => {
  const view = { provider: 'retroachievements', total: 40, unlocked: 12, progress: 'recorded', hardcore: { unlocked: 8, percent: 20 } }
  assert.equal(viewSummary(view), '12 of 40 unlocked, 8 hardcore')
  assert.equal(viewSummary({ ...view, hardcore: { unlocked: 0, percent: 0 } }), '12 of 40 unlocked, 0 hardcore')
  assert.equal(viewSummary({ ...view, unlocked: 0, hardcore: { unlocked: 0, percent: 0 }, progress: 'none' }), '0 of 40 unlocked')
  assert.equal(viewSummary({ ...view, progress: 'unknown' }), '40 achievements')
  assert.equal(viewSummary({ ...view, hardcore: null }), '12 of 40 unlocked')
  assert.equal(viewSummary({ ...view, provider: 'steam', hardcore: null }), '12 of 40 unlocked')
})

test('points read plainly', () => {
  assert.equal(pointsLabel(1), '1 point')
  assert.equal(pointsLabel(25), '25 points')
  assert.equal(pointsSummary({ earned: 120, earnedHardcore: 80, total: 400 }), '120 of 400 points, 80 from hardcore')
  assert.equal(pointsSummary({ earned: 0, earnedHardcore: 0, total: 400 }), '0 of 400 points')
  assert.equal(pointsSummary(null), '')
})

test('the hardcore bar never passes the overall bar', () => {
  assert.deepEqual(barPercents({ percent: 30, hardcore: { unlocked: 4, percent: 20 } }), { all: 30, hardcore: 20 })
  assert.deepEqual(barPercents({ percent: 30, hardcore: { unlocked: 4, percent: 45 } }), { all: 30, hardcore: 30 })
  assert.deepEqual(barPercents({ percent: 30, hardcore: null }), { all: 30, hardcore: null })
})

test('rows carry points and a hardcore marker only for unlocked achievements', () => {
  const hard = toRow(make('a', { unlocked: true, unlockedAt: 5, points: 10, hardcore: true, hardcoreAt: 5 }), false)
  assert.equal(hard.points, 10)
  assert.equal(hard.hardcore, true)
  assert.equal(toRow(make('a', { hardcore: true }), false).hardcore, false)
  assert.equal(toRow(make('a', { unlocked: true, unlockedAt: null, hardcoreAt: 9 }), false).unlockedAt, 9)
  const steam = toRow({ id: 'x', name: 'X', description: null, hidden: false, icon: null, iconLocked: null, unlocked: true, unlockedAt: 3, globalPercent: 4 }, false)
  assert.equal(steam.points, null)
  assert.equal(steam.hardcore, false)
})

test('the stage tells apart credentials, matching and a matched game', () => {
  const ready = { keySet: true, steamIdSet: true, checked: false, achievements: [], problem: null, match: { status: 'matched', by: 'hash', reason: null, candidates: [] } }
  assert.equal(retroStage({ ...ready, keySet: false }), 'credentials')
  assert.equal(retroStage({ ...ready, steamIdSet: false }), 'credentials')
  assert.equal(retroStage({ ...ready, problem: { kind: 'disabled', message: '' } }), 'disabled')
  assert.equal(retroStage({ ...ready, match: null }), 'pending')
  for (const status of ['pending', 'ambiguous', 'unmatched', 'unsupported', 'removed', 'matched']) assert.equal(retroStage({ ...ready, match: { ...ready.match, status } }), status)
  assert.equal(retroStage({ ...ready, keySet: false, checked: true, achievements: [make('a')] }), 'matched')
  assert.equal(retroStage({ ...ready, checked: true, achievements: [make('a')], match: { ...ready.match, status: 'removed' } }), 'removed')
})

test('match texts explain each outcome', () => {
  const match = (status, extra = {}) => ({ status, by: null, reason: null, candidates: [], ...extra })
  assert.match(matchText(match('unmatched')), /could not tell which/)
  assert.equal(matchText(match('unmatched', { reason: 'No game uses this file.' })), 'No game uses this file.')
  assert.match(matchText(match('unsupported')), /cannot be identified automatically/)
  assert.match(matchText(match('ambiguous')), /More than one game/)
  assert.match(matchText(match('removed')), /removed the match/)
  assert.match(matchText(match('pending')), /Checking/)
  assert.equal(matchText(match('matched', { by: 'user' })), 'Chosen by you')
  assert.equal(matchText(match('matched', { by: 'hash' })), 'Identified from the file')
  assert.equal(matchText(null), '')
})

test('matching progress and the game line', () => {
  assert.equal(matchingText({ done: 3, total: 40 }), 'Checking ROMs 3 of 40')
  assert.equal(matchingText({ done: 50, total: 40 }), 'Checking ROMs 40 of 40')
  assert.equal(matchingText(null), '')
  assert.equal(matchingText({ done: 0, total: 0 }), '')
  assert.equal(gameLine({ title: 'Sonic', consoleName: 'Mega Drive' }), 'Sonic \u00b7 Mega Drive')
  assert.equal(gameLine({ title: 'Sonic', consoleName: null }), 'Sonic')
})

test('the new RetroAchievements problems send a person to settings', () => {
  for (const kind of ['missingUser', 'unknownUser', 'disabled']) assert.equal(fixedInSettings(kind), true)
  assert.equal(mayHaveNewCredentials({ problem: { kind: 'unknownUser', message: '' } }), true)
  assert.equal(fixedInSettings('network'), false)
})