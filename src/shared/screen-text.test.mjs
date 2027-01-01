import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { directText, usedKeys } from './screen-text.mjs'

// A theme name, the languages' own names, a developer warning and a licence text.
const ENGLISH = new Set([
  'defaults.ts', 'i18n.ts', 'main.tsx', 'save-list-licence.ts'
])

const folders = ['../renderer/', './']
const files = folders.flatMap(folder => readdirSync(new URL(folder, import.meta.url)).filter(name => /\.tsx?$/.test(name) && !name.endsWith('.d.ts')).map(name => ({ name, source: readFileSync(new URL(folder + name, import.meta.url), 'utf8') })))

test('the finder sees direct text and leaves code alone', () => {
  assert.equal(directText('a.tsx', '<b title="Close it">Hello there</b>').length, 2)
  assert.equal(directText('a.tsx', "const a = 'Could not save'; const b = `Open ${x} now`").length, 2)
  assert.deepEqual(directText('a.tsx', "<b className=\"gp-row wide\" data-x={kind === 'Steam Deck'}>{t('common.save')}</b>"), [])
})

test('no screen has text written directly in it', () => {
  assert.deepEqual(files.filter(file => !ENGLISH.has(file.name)).flatMap(file => directText(file.name, file.source)), [])
})

test('every message name that is used exists', () => {
  const texts = JSON.parse(readFileSync(new URL('./locales/en.json', import.meta.url), 'utf8'))
  assert.deepEqual([...new Set(files.flatMap(file => usedKeys(file.source)))].filter(key => !(key in texts)), [])
})
