import test from 'node:test'
import assert from 'node:assert/strict'
import { accentPresets, appearanceColors, contrast, isHexColor, MIN_CONTRAST, OK_GREEN, onColor, readableAccent, readableBackground } from './appearance.ts'

const dark = { name: 'Game Lobby Dark', bg: '#141415', surface: '#19191b', surface2: '#232325', accent: '#75d18a', text: '#ededed', muted: '#85858b', radius: '12px', gap: '16px', font: 'x', hover: 'lift' }
const light = { ...dark, bg: '#f6f6f6', surface: '#ffffff', surface2: '#e9e9ec', text: '#161616', accent: '#136b2b' }
const plain = { kind: 'theme', color: '#1b2030', color2: '#2a1b30', angle: 135, image: '', dim: 85 }

test('contrast follows the WCAG formula', () => {
  assert.equal(Math.round(contrast('#000000', '#ffffff')), 21)
  assert.equal(contrast('#123456', '#123456'), 1)
  assert.equal(contrast('#fff', '#000'), contrast('#ffffff', '#000000'))
})

test('there are eight presets and each one is readable without a change', () => {
  assert.equal(accentPresets.length, 8)
  assert.equal(accentPresets[0].color, dark.accent)
  for (const { name, color } of accentPresets) {
    assert.ok(isHexColor(color))
    assert.equal(readableAccent(color, dark).adjusted, false, name)
    assert.ok(contrast(color, onColor(color)) >= MIN_CONTRAST, name)
  }
})

test('any accent ends up readable as a link and under its own text', () => {
  for (const theme of [dark, light]) for (const color of ['#000000', '#ffffff', '#ff0000', '#00008b', '#777777', '#FFFF00']) {
    const shown = readableAccent(color, theme).color
    assert.ok(contrast(shown, theme.surface2) >= MIN_CONTRAST, color + ' on ' + theme.surface2)
    assert.ok(contrast(shown, onColor(shown)) >= MIN_CONTRAST, color)
  }
  assert.equal(readableAccent('#000000', dark).adjusted, true)
  assert.equal(readableAccent('#75D18A', dark).adjusted, false)
})

test('a background moves away from the text color', () => {
  for (const color of ['#ffffff', '#ff0000', '#808080', '#000000']) {
    assert.ok(contrast(readableBackground(color, dark.text).color, dark.text) >= MIN_CONTRAST, color)
    assert.ok(contrast(readableBackground(color, dark.text).color, '#a1a1a6') >= MIN_CONTRAST, color)
    assert.ok(contrast(readableBackground(color, light.text).color, light.text) >= MIN_CONTRAST, color)
  }
  assert.deepEqual(readableBackground('#101820', dark.text), { color: '#101820', adjusted: false })
})

test('with everything on theme nothing changes', () => {
  const shown = appearanceColors(dark, 'theme', plain, null)
  assert.deepEqual(shown, { accent: dark.accent, onAccent: '#0f1410', ok: dark.accent, accentAdjusted: false, backgroundAdjusted: false, backdrop: null })
  assert.equal(appearanceColors({ ...dark, accent: '#7c3aed' }, 'theme', plain, null).onAccent, '#0f1410')
  assert.equal(appearanceColors(dark, '#7c3aed', plain, null).onAccent === '#0f1410', onColor(readableAccent('#7c3aed', dark).color) === '#0f1410')
})

test('a red accent does not make OK red', () => {
  const shown = appearanceColors(dark, '#ff5555', plain, null)
  assert.equal(shown.ok, OK_GREEN)
  assert.notEqual(shown.accent, shown.ok)
})

test('each background type gives its own backdrop', () => {
  const of = (patch, url = null) => appearanceColors(dark, 'theme', { ...plain, ...patch }, url)
  assert.equal(of({ kind: 'solid' }).backdrop, '#1b2030')
  assert.equal(of({ kind: 'gradient', angle: 90 }).backdrop, 'linear-gradient(90deg,#1b2030,#2a1b30)')
  assert.match(of({ kind: 'image', dim: 70 }, 'http://x/a.jpg').backdrop, /#141415 70%.*url\("http:\/\/x\/a\.jpg"\)/)
  assert.equal(of({ kind: 'image' }).backdrop, null, 'a missing picture shows the theme')
  assert.equal(of({ kind: 'gradient', color2: '#ffffff' }).backgroundAdjusted, true)
  assert.equal(of({ kind: 'theme', color: '#ffffff' }).backgroundAdjusted, false)
})
