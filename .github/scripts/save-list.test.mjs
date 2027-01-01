// Tests for save-list.mjs: reading the manifest, rewriting paths and the bundled file itself.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { gunzipSync } from 'node:zlib'
import { BASES, build, entryOf, guardShared, ownNumbers, parseManifest, relation, template } from './save-list.mjs'

const manifest = `---
"Quoted: Game":
  files:
    "<base>/saves":
      tags:
        - save
    <winDocuments>/Quoted/settings.ini:
      tags:
        - config
    <home>/Library/Quoted:
      tags:
        - save
      when:
        - os: mac
  gog:
    id: 77
  id:
    gogExtra:
      - 78
    steamExtra:
      - 11
  registry:
    HKEY_CURRENT_USER/Software/Quoted:
      tags:
        - save
  steam:
    id: 10
Two Stores:
  files:
    <winAppData>/Two/gog:
      tags:
        - save
      when:
        - os: windows
          store: gog
    <winAppData>/Two/steam:
      tags:
        - save
      when:
        - os: windows
          store: steam
    <winLocalAppData>/Packages/Two/wgs:
      tags:
        - save
      when:
        - os: windows
          store: microsoft
  gog:
    id: 2
  steam:
    id: 1
No Number:
  files:
    <winAppData>/None:
      tags:
        - save
Alias Only:
  alias: Two Stores
`

test('games are read with their numbers, store limits and registry mark', () => {
  const [quoted, two, ...rest] = parseManifest(manifest).map(entryOf)
  assert.deepEqual(quoted, { t: 'Quoted: Game', s: ['10', '11'], g: ['77', '78'], p: ['<install>/saves'], r: true })
  assert.deepEqual(two, { t: 'Two Stores', s: ['1'], g: ['2'], ps: ['<roamingAppData>/Two/steam'], pg: ['<roamingAppData>/Two/gog'] })
  assert.deepEqual(rest, [{ t: 'No Number', p: ['<roamingAppData>/None'] }, null])
})

test('paths become a known base with checked segments', () => {
  const cases = {
    '<home>/AppData/LocalLow/Dev/Game': '<localLow>/Dev/Game',
    '<winLocalAppData>Low/Dev/Game/': '<localLow>/Dev/Game',
    'C:/Users/<osUserName>/Documents/My Games/X': '<documents>/My Games/X',
    '<home>/Saved Games/X/<storeUserId>/*.sav': '<savedGames>/X/*/*.sav',
    '<base>/save/profile[0,1].dat': '<install>/save/profile*.dat',
    '<winAppData>/X/**/slot': '<roamingAppData>/X',
    '<root>/userdata/<storeUserId>/5/local/a.sav': '<steamUserdata>/*/5/local/a.sav'
  }
  for (const [from, to] of Object.entries(cases)) assert.equal(template(from), to, from)
})

test('broad, foreign and malformed paths are dropped', () => {
  for (const path of ['<home>', '<winDocuments>', '<winDocuments>/My Games', '<winDocuments>/*/saves', '<winDocuments>/My Games/*', '<winLocalAppData>/Packages/*/wgs', '<winAppData>/a*/x', '<winAppData>/* - */Saves', '<base>/*', '<base>/*/*',
    '<base>', '<base>/save.dat', '<base>/*.sav', '<root>/userdata/<storeUserId>/5/remote', '<root>/userdata/<storeUserId>/*/local', '<winDir>/x/y', 'C:/hegames/a', '<winAppData>/../x/y', '<winAppData>/Game/..',
    'HKEY_CURRENT_USER/Software/X', 'Unknown.', '<winAppData>/X/<game>', '/AppData/Local/X']) assert.equal(template(path), null, path)
})

test('a file in an asset folder or in a folder of other games never stands for that folder', () => {
  const save = path => ({ path, tags: ['save'], when: [] })
  const game = (title, id, ...paths) => ({ title, files: paths.map(save), registry: [], steam: [id], gog: [] })
  const games = [
    game('Inside', '1', '<base>/INSIDE_Data/Game2.sav'), game('Loose', '2', '<base>/Saves/a.sav', '<base>/save*'),
    game('Avgn', '3', '<winAppData>/MMFApplications/avgn.ini'), game('Asterix', '4', '<winAppData>/Microids/slots.000', '<winAppData>/Microids/Asterix'), game('Syberia', '5', '<winAppData>/Microids/Syberia3'),
    game('Anno 1404', '6', '<winDocuments>/Anno 1404/a.sav'), game('Anno 1404: History', '7', '<winDocuments>/Anno 1404/Savegames'),
    game('Vendor', '8', '<winDocuments>/Vendor'), ...['One', 'Two', 'Three'].map((t, i) => game(t, '1' + i, '<winDocuments>/Vendor/' + t))
  ]
  const out = Object.fromEntries(guardShared(games.map(entryOf), games).map(entry => [entry.t, entry.p]))
  assert.equal(out.Inside, undefined)
  assert.deepEqual(out.Loose, ['<install>/Saves/a.sav', '<install>/save*/'])
  assert.equal(out.Avgn, undefined)
  assert.deepEqual(out.Asterix, ['<roamingAppData>/Microids/Asterix/'])
  assert.deepEqual(out['Anno 1404'], ['<documents>/Anno 1404/a.sav'])
  assert.equal(out.Vendor, undefined)
  assert.deepEqual(out.One, ['<documents>/Vendor/One/'])
})

test('install folders with game files are dropped, dedicated ones stay', () => {
  const save = path => ({ path, tags: ['save'], when: [] })
  const list = (...paths) => { const games = [{ title: 'Solo', files: paths.map(save), registry: [], steam: ['1'], gog: [] }]; return guardShared(games.map(entryOf), games)[0]?.p }
  for (const path of ['System', 'Data', 'Solo_Data', 'SaveMeSolo_Data', 'exe/GameData*.bin', 'Solo_Data/StreamingAssets', 'Content/Music/00.xna', 'Binaries/Win32', 'media']) assert.equal(list('<base>/' + path), undefined, path)
  for (const path of ['Saves', 'save_data', 'Data/Save', 'profiles/a.sav']) assert.equal(list('<base>/' + path)?.length, 1, path)
})

test('titles are compared by words: editions, series and strangers', () => {
  const games = (...list) => list.map(([title, path], i) => ({ title, files: [{ path, tags: ['save'], when: [] }], registry: [], steam: [String(i + 1)], gog: [] }))
  const run = (...list) => { const all = games(...list); return guardShared(all.map(entryOf), all) }
  assert.equal(relation('anno 1404', 'anno 1404'), 'same')
  assert.equal(relation('rad', 'rad rodgers'), 'other')
  assert.equal(relation('samorost 2', 'samorost 3'), 'series')
  assert.deepEqual(run(['Metro', '<winAppData>/Metro'], ['Metro Redux', '<winAppData>/Metro']).map(entry => entry.o), [undefined, undefined])
  assert.deepEqual(run(['Samorost 2', '<winAppData>/Samo'], ['Samorost 3', '<winAppData>/Samo']).map(entry => entry.o), [true, true])
  assert.equal(run(['Rad', '<winAppData>/RAD/x'], ['Rad Rodgers', '<winAppData>/RAD/x']).length, 0)
  assert.equal(run(['Back', '<winAppData>/Tell/Episode */a.sav'], ['Strong Bad', '<winAppData>/Tell/Episode 1/b.sav']).map(entry => entry.t).join(), 'Strong Bad')
})

test('a main number wins over the same number listed as an extra', () => {
  const [a, b, c] = ownNumbers([{ steam: [], gog: ['1', '9'], gogMain: '1' }, { steam: [], gog: ['2', '1', '9'], gogMain: '2' }, { steam: ['9'], gog: [] }])
  assert.deepEqual([a.gog, b.gog, c.steam], [['1', '9'], ['2', '9'], ['9']])
})

test('the second list only adds numbered games the first one lacks', () => {
  const game = (title, id) => title + ':\n  files:\n    <winAppData>/' + title + '/Saves:\n      tags:\n        - save\n  steam:\n    id: ' + id + '\n'
  const { entries } = build(manifest, 'MIT License', '---\n' + game('Copy', 1) + game('Newcomer', 500) + game('Hocus', 358290), 'MIT License')
  assert.deepEqual(entries.filter(entry => entry.x).map(entry => entry.t), ['Newcomer'])
  assert.equal(entries.filter(entry => entry.s?.includes('1')).length, 1)
})

test('the bundled list is what the generator writes: valid, licensed and unique', () => {
  const [head, ...entries] = gunzipSync(readFileSync(new URL('../../src-tauri/src/save_community.jsonl.gz', import.meta.url))).toString().trim().split('\n').map(line => JSON.parse(line))
  assert.match(head.licence, /^MIT License[\s\S]*Matthew T\. Kennerly/)
  assert.match(head.extraLicence, /^MIT License[\s\S]*BloodShed/)
  assert.ok(entries.length > 9000 && entries.some(entry => entry.x) && entries.some(entry => entry.t === 'Alan Wake II' && !entry.s))
  for (const entry of entries) {
    assert.ok(entry.t && (entry.p?.length || entry.ps?.length || entry.pg?.length), entry.t)
    if (!entry.s && !entry.g) assert.ok(entry.p && !entry.ps && !entry.pg && !entry.x, entry.t)
    for (const id of [...entry.s ?? [], ...entry.g ?? []]) assert.match(id, /^\d+$/)
    for (const path of [...entry.p ?? [], ...entry.ps ?? [], ...entry.pg ?? []]) {
      assert.ok(BASES.includes(path.split('/')[0]) && !/[<>:"|?\\]/.test(path.slice(path.indexOf('/'))) && !path.split('/').includes('..'), path)
    }
  }
  assert.equal(build(manifest, 'MIT License').text.split('\n').length, 5)
})
