import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { EXCLUDED, readLiteral, userMessages } from './rust-messages.mjs'

const root = new URL('../../', import.meta.url)
const tables = Object.fromEntries(['es', 'fr', 'ar'].map(id => [id, JSON.parse(readFileSync(new URL('src/shared/locales/messages/' + id + '.json', root), 'utf8'))]))
const found = userMessages(root.pathname.replace(/^\/(\w:)/, '$1'))
const texts = new Set(found.map(message => message.text))
const marks = text => [...text.matchAll(/\{(?:\d+|[a-z]+)\}/g)].map(match => match[0]).sort().join(' ')
// single words the code hands to messages as a value (see messages.ts)
const WORDS = ['emulator', 'launcher']
// texts of native dialogs, file pickers, share text and the tray that Rust passes as plain arguments or without a letter,
// so the extractor can't find them by itself: each must be in the tables and written in the Rust code
const NATIVE = [
  'Use this location', 'Confirm launcher', 'Confirm launch options', 'Confirm emulator', 'Confirm shortcut', 'Uninstall game', 'Add game',
  'Use it', 'Save', 'Use launcher', 'Open', 'Use file', 'Library repaired', 'Library damaged',
  'Images', 'The moved file', 'Launcher program', 'Games and ROMs', 'Emulator executable', 'Save backup',
  'to start this game', 'to configure this game', '{1}: {2}', '- **{1}:** {2}', '{1}:'
]
// the only texts whose translation may leave a value out: a value that is "s" or "" to make a plural
const PLURAL_SUFFIX = /game\{3\} removed/

test('every message Rust can show has a translation in every language', () => {
  assert.ok(found.length > 900, 'the extractor found ' + found.length + ' messages')
  for (const [language, table] of Object.entries(tables)) {
    const missing = [...texts].filter(text => typeof table[text] !== 'string' || table[text] === '')
    assert.deepEqual(missing.slice(0, 10), [], language + ' misses ' + missing.length + ' messages')
  }
})

test('no table holds a message that Rust no longer has', () => {
  const words = new Set(WORDS)
  const native = new Set(NATIVE)
  for (const [language, table] of Object.entries(tables)) {
    const stale = Object.keys(table).filter(key => !texts.has(key) && !words.has(key) && !native.has(key))
    assert.deepEqual(stale.slice(0, 10), [], language + ' holds ' + stale.length + ' messages that are gone')
  }
})

test('a translation uses the same values as the English text', () => {
  for (const [language, table] of Object.entries(tables)) {
    for (const [key, value] of Object.entries(table)) {
      if (PLURAL_SUFFIX.test(key)) continue
      assert.equal(marks(value), marks(key), language + ': ' + key.slice(0, 80))
    }
  }
})

test('the three languages have the same messages', () => {
  const names = Object.keys(tables.es).sort()
  assert.deepEqual(Object.keys(tables.fr).sort(), names)
  assert.deepEqual(Object.keys(tables.ar).sort(), names)
})

test('the words and the native texts are translated and really are in the Rust code', () => {
  const rust = readRust()
  for (const word of [...WORDS, ...NATIVE]) {
    assert.ok(rust.includes('"' + word + '"'), word + ' is not in the Rust code any more')
    for (const [language, table] of Object.entries(tables)) {
      assert.ok(table[word], language + ' has no ' + word)
      // French and Spanish share words such as Images; Arabic never does
      if (language === 'ar' && /[a-z]{3}/i.test(word.replace(/\{\d\}/g, '')) && word !== 'Markdown') assert.notEqual(table[word], word, 'ar leaves ' + word + ' in English')
    }
  }
})

test('every text Rust shows itself is numbered like its entry in the tables', () => {
  const rust = readRust().replaceAll('\r\n', '\n')
  let calls = 0
  for (const call of rust.matchAll(/\bmessages::(?:tr|word)\(\s*"/g)) {
    calls++
    const text = readLiteral(rust, call.index + call[0].length - 1).value.replaceAll('{{', '{').replaceAll('}}', '}')
    assert.ok(typeof tables.es[text] === 'string', 'no entry for: ' + text.slice(0, 120))
  }
  assert.ok(calls > 40, calls + ' calls found')
})

test('every exclusion has a reason, so nothing is left out by accident', () => {
  for (const rule of EXCLUDED) {
    assert.ok(rule.reason && rule.reason.length > 10)
    assert.ok(rule.file || rule.text)
  }
})

function readRust() {
  const out = []
  const walk = dir => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const next = new URL(entry.name + (entry.isDirectory() ? '/' : ''), dir)
      if (entry.isDirectory()) walk(next)
      else if (entry.name.endsWith('.rs')) out.push(readFileSync(next, 'utf8'))
    }
  }
  walk(new URL('src-tauri/src/', root))
  return out.join('\n')
}