import test from 'node:test'
import assert from 'node:assert/strict'
import { accentPresets, appearanceColors, contrast, isHexColor, logoLook, MIN_CONTRAST, OK_GREEN, onColor, ORIGINAL_LOGO, ORIGINAL_MARK, readableAccent, readableBackground } from './appearance.ts'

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

const logo = { kind: 'accent', color: '#34d17a', color2: '#16a34a', angle: 90, image: '' }
const look = (theme, accent, patch, picture = null) => logoLook(theme, accent, { ...logo, ...patch }, picture)
const colorsOf = fill => fill.match(/#[0-9a-f]{6}/g)

test('the default logo is exactly the green it always was', () => {
  const original = 'linear-gradient(100deg,#86efac,#34d17a 50%,#16a34a)'
  assert.equal(ORIGINAL_LOGO, original)
  assert.deepEqual(look(dark, dark.accent, {}), { fill: original, mark: ORIGINAL_MARK, adjusted: false, pictureMissing: false })
  assert.equal(ORIGINAL_MARK, 'linear-gradient(141deg,#86efac 17%,#34d17a 51.6%,#16a34a 86.3%)')
  assert.equal(look(dark, '#75D18A', {}).fill, original, 'the green preset')
  assert.equal(look(dark, '#ff0000', { kind: 'original' }).fill, original)
  assert.equal(look(light, '#ff0000', { kind: 'original' }).adjusted, false)
})

test('another accent gives a lighter, a normal and a darker shade of itself', () => {
  const shown = look(dark, '#7c3aed', {})
  assert.notEqual(shown.fill, ORIGINAL_LOGO)
  const [first, second, third] = colorsOf(shown.fill)
  assert.match(shown.fill, /^linear-gradient\(100deg,/)
  assert.deepEqual(colorsOf(shown.mark), colorsOf(shown.fill))
  assert.ok(first !== second && second !== third)
  assert.ok(luminanceOf(first) > luminanceOf(third) || shown.adjusted)
})

function luminanceOf(hex) { return contrast(hex, '#000000') }

test('every color of the logo reads against the menu in a dark and a light theme', () => {
  for (const theme of [dark, light]) for (const color of ['#000000', '#ffffff', '#ff0000', '#0a0a0a', '#f5f5f5', '#00008b']) {
    for (const shown of [look(theme, '#888888', { kind: 'solid', color }), look(theme, '#888888', { kind: 'gradient', color, color2: color })]) {
      for (const one of colorsOf(shown.fill)) assert.ok(contrast(one, theme.bg) >= MIN_CONTRAST, `${color} on ${theme.bg}: ${one}`)
    }
    for (const one of colorsOf(look(theme, color, {}).fill)) assert.ok(contrast(one, theme.bg) >= MIN_CONTRAST, `accent ${color}: ${one}`)
  }
})

test('a color that is already readable is left alone, and a bad one is reported as changed', () => {
  assert.deepEqual(look(dark, '#888888', { kind: 'solid', color: '#7c9cff' }), { fill: '#7c9cff', mark: '#7c9cff', adjusted: false, pictureMissing: false })
  assert.equal(look(dark, '#888888', { kind: 'solid', color: '#000000' }).adjusted, true)
  assert.equal(look(dark, '#888888', { kind: 'solid', color: '#000000' }).fill !== '#000000', true)
  assert.equal(look(light, '#888888', { kind: 'solid', color: '#ffffff' }).adjusted, true)
  assert.equal(look(light, '#888888', { kind: 'gradient', color: '#136b2b', color2: '#ffffff', angle: 45 }).adjusted, true)
  assert.match(look(dark, '#888888', { kind: 'gradient', color: '#7c9cff', color2: '#ff9c7c', angle: 45 }).fill, /^linear-gradient\(45deg,#7c9cff,#ff9c7c\)$/)
})

test('a picture sits under a light layer toward the text color, and a missing one shows the accent', () => {
  const shown = look(dark, dark.accent, { kind: 'image', image: 'logo-x.png' }, 'lobby-cover://logo-x.png')
  assert.match(shown.fill, /color-mix\(in srgb,#ededed 50%,transparent\).*url\("lobby-cover:\/\/logo-x\.png"\) center\/cover no-repeat #ededed$/)
  assert.equal(shown.pictureMissing, false)
  assert.match(look(light, light.accent, { kind: 'image' }, 'x').fill, /#161616 50%/)
  for (const [theme, worst] of [[dark, 0], [light, 255]]) {
    const half = [1, 3, 5].map(at => Math.round((parseInt(theme.text.slice(at, at + 2), 16) + worst) / 2).toString(16).padStart(2, '0')).join('')
    assert.ok(contrast('#' + half, theme.bg) >= 3, 'the large letters stay readable on the worst picture')
  }
  const missing = look(dark, dark.accent, { kind: 'image' }, null)
  assert.deepEqual(missing, { fill: ORIGINAL_LOGO, mark: ORIGINAL_MARK, adjusted: false, pictureMissing: true })
  assert.equal(look(dark, '#7c3aed', { kind: 'image' }, null).pictureMissing, true)
  assert.doesNotMatch(look(dark, dark.accent, { kind: 'image' }, 'a"b\\c\nd').fill, /["\\\n]c/)
})