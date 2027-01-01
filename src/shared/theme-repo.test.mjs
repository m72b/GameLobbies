// Run with `npm run test:web` (Node strips the TypeScript types of theme-repo.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { defaultThemeIndexUrl, indexUrlOrDefault, indexUrlToSend, isApplied, isHexColor, swatchColors } from './theme-repo.ts'

test('swatchColors: five colours in order, and nothing that is not a hex colour', () => {
  const theme = { bg: '#101010', surface: '#181818', surface2: '#202020', accent: '#75d18a', text: '#eee' }
  assert.deepEqual(swatchColors(theme), ['#101010', '#181818', '#202020', '#75d18a', '#eee'])
  assert.deepEqual(swatchColors({ ...theme, bg: 'red', accent: 'url(javascript:x)' }), ['#181818', '#202020', '#eee'])
  assert.deepEqual(swatchColors(undefined), [])
  assert.deepEqual(swatchColors({}), [])
})

test('isHexColor: short, long and alpha forms only', () => {
  for (const ok of ['#fff', '#ffff', '#ffffff', '#ffffffff', '#ABCDEF']) assert.ok(isHexColor(ok), ok)
  for (const bad of ['fff', '#ff', '#fffff', '#gggggg', 'red', '#fff;x', '', null, 5]) assert.ok(!isHexColor(bad), String(bad))
})

test('indexUrlOrDefault: keeps an https address, otherwise the default', () => {
  assert.equal(indexUrlOrDefault(' https://themes.example.org/index.json '), 'https://themes.example.org/index.json')
  for (const bad of [null, undefined, '', 'http://themes.example.org/index.json', 'javascript:alert(1)', 'https://' + 'a'.repeat(3000)]) {
    assert.equal(indexUrlOrDefault(bad), defaultThemeIndexUrl)
  }
})

test('indexUrlToSend: the default and an empty box send nothing', () => {
  assert.equal(indexUrlToSend(defaultThemeIndexUrl), null)
  assert.equal(indexUrlToSend('  '), null)
  assert.equal(indexUrlToSend(' https://themes.example.org/i.json '), 'https://themes.example.org/i.json')
})

test('isApplied: matches on the theme file name', () => {
  assert.ok(isApplied('https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/ember.json', 'ember.json'))
  assert.ok(!isApplied('https://raw.githubusercontent.com/m72b/GameLobbies/main/themes/ember.json', 'orchid.json'))
  assert.ok(!isApplied(undefined, 'ember.json'))
  assert.ok(!isApplied('not a url', 'ember.json'))
})

test('the default index address is the one the Rust side ships with', () => {
  const rust = readFileSync(new URL('../../src-tauri/src/theme_repo.rs', import.meta.url), 'utf8')
  assert.ok(rust.includes('\"' + defaultThemeIndexUrl + '\"'))
  const index = JSON.parse(readFileSync(new URL('../../themes/index.json', import.meta.url), 'utf8'))
  assert.equal(index.version, 1)
  assert.ok(index.themes.length >= 5)
  for (const entry of index.themes) {
    assert.ok(entry.name && entry.author && entry.description && /^[A-Za-z0-9][A-Za-z0-9._-]*\.json$/.test(entry.file), entry.file)
    const theme = JSON.parse(readFileSync(new URL('../../themes/' + entry.file, import.meta.url), 'utf8'))
    assert.equal(theme.name, entry.name)
  }
})
