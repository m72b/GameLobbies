import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { LANGUAGES, formatNumber, localeFor, pickLanguage, pieces, setLanguage, t } from './i18n.ts'

const read = id => JSON.parse(readFileSync(new URL('./locales/' + id + '.json', import.meta.url), 'utf8'))
const english = read('en')
const forms = text => typeof text === 'string' ? [text] : Object.values(text)
const marks = text => [...text.matchAll(/\{\w+\}|<\/?\w+>/g)].map(found => found[0]).sort().join(' ')
const back = () => setLanguage('en', english)

test('the setting or the first known Windows language is used, otherwise English', () => {
  const all = ['en', 'ar', 'es', 'fr']
  assert.equal(pickLanguage('fr', ['ar-SA'], all), 'fr')
  assert.equal(pickLanguage('system', ['de-DE', 'ar-SA', 'fr'], all), 'ar')
  assert.equal(pickLanguage('system', ['de-DE'], all), 'en')
  assert.equal(pickLanguage('klingon', ['fr'], all), 'en')
  assert.equal(pickLanguage('fr', ['fr'], ['en']), 'en')
})

test('dates and numbers use the Gregorian calendar and the digits 0-9', () => {
  const locale = localeFor('ar', ['en-US', 'ar-SA'])
  assert.match(new Date(2026, 10, 3).toLocaleDateString(locale), /2026/)
  assert.match((1234).toLocaleString(locale), /^1.?234$/)
})

test('missing texts and forms fall back to English', () => {
  setLanguage('ar', { 'common.cancel': 'إلغاء' })
  assert.equal(t('common.cancel'), 'إلغاء')
  assert.equal(t('common.save'), english['common.save'])
  back()
  assert.equal(t('common.cancel'), english['common.cancel'])
})

test('values are filled in once, kept in order in right-to-left text, and never read as templates', () => {
  setLanguage('en', { x: 'Open {name} in {place}', n: { one: '{count} game', other: '{count} games' } })
  assert.equal(t('x', { name: '{place}', place: 'C:\\Games' }), 'Open {place} in C:\\Games')
  assert.equal(t('n', { count: 1 }), '1 game')
  assert.equal(t('n', { count: 1200 }), formatNumber(1200) + ' games')
  setLanguage('ar', { x: '{name}', n: { one: 'A', two: 'B', few: 'C', many: 'D', other: 'E' } })
  assert.equal(t('x', { name: 'C:\\Games' }), '\u2068C:\\Games\u2069')
  assert.deepEqual([1, 2, 3, 11, 100].map(count => t('n', { count })), ['A', 'B', 'C', 'D', 'E'])
  back()
})

test('simple tags split a text into pieces', () => {
  setLanguage('en', { x: 'Press <b>{key}</b> now' })
  assert.deepEqual(pieces('x', { key: '<b>F</b>' }), [{ tag: '', text: 'Press ' }, { tag: 'b', text: '<b>F</b>' }, { tag: '', text: ' now' }])
  back()
})

for (const { id } of LANGUAGES) test('the ' + id + ' file has every text, with the same placeholders and tags and all plural forms', () => {
  const texts = read(id)
  assert.deepEqual(Object.keys(texts).filter(key => !(key in english)), [])
  assert.deepEqual(Object.keys(english).filter(key => !(key in texts)), [])
  const needed = new Intl.PluralRules(id).resolvedOptions().pluralCategories
  for (const [key, text] of Object.entries(texts)) {
    const source = english[key]
    assert.equal(typeof text, typeof source, key)
    for (const form of forms(text)) assert.ok(form.trim(), key)
    if (typeof text === 'string') assert.equal(marks(text), marks(source), key)
    else {
      assert.deepEqual(needed.filter(name => !(name in text)), [], key)
      // A singular form may leave the number out ("one game"), but no form may bring an unknown placeholder.
      const known = new Set(forms(source).flatMap(form => marks(form).split(' ')))
      for (const form of forms(text)) for (const mark of marks(form).split(' ')) if (mark) assert.ok(known.has(mark), key + ' ' + mark)
      assert.equal(marks(text.other), marks(source.other), key)
    }
  }
})
