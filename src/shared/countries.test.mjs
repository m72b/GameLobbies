// Run with `npm run test:web`.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { alpha2, countryName } from './countries.ts'

const map = JSON.parse(readFileSync(new URL('./world-map.json', import.meta.url), 'utf8'))

test('world map: a small file without Antarctica, every country a closed path in the frame', () => {
  const size = readFileSync(new URL('./world-map.json', import.meta.url)).length
  assert.ok(size < 80 * 1024, `${size} bytes`)
  assert.equal(map.width, 1000)
  assert.ok(map.height > 300 && map.height < 600)
  assert.equal(map.countries['10'], undefined, 'no Antarctica')
  assert.ok(Object.keys(map.countries).length > 160)
  assert.ok(map.land.length > 0, 'land without an ISO number is kept')
  for (const [code, d] of [...Object.entries(map.countries), ['land', map.land]]) {
    assert.match(d, /^(M-?\d+ -?\d+l[-\d ]+z)+$/, code)
    for (const part of d.split('z').filter(Boolean)) {
      const steps = part.slice(part.indexOf('l') + 1).match(/-?\d+/g).map(Number)
      assert.ok(steps.every((step, i) => i % 2 || Math.abs(step) < 200), `${code} has no streak across the map`)
      const [x, y] = part.slice(1, part.indexOf('l')).split(' ').map(Number)
      assert.ok(x >= 0 && x <= map.width && y >= 0 && y <= map.height, code)
    }
  }
})

test('countries: every number on the map has an ISO code, and the table is complete', () => {
  for (const code of Object.keys(map.countries)) assert.match(alpha2(Number(code)) ?? '', /^[A-Z]{2}$/, code)
  const codes = readFileSync(new URL('./countries.ts', import.meta.url), 'utf8').match(/\b\d{1,3}: '[A-Z]{2}'/g)
  assert.equal(codes.length, 249)
  assert.equal(new Set(codes.map(c => c.slice(-3, -1))).size, 249, 'no repeated letters')
  assert.equal(alpha2(392), 'JP')
  assert.equal(alpha2(826), 'GB')
  assert.equal(alpha2(840), 'US')
  assert.equal(alpha2(702), 'SG')
})

test('countryName: a name for known numbers, nothing for unknown ones', () => {
  assert.equal(countryName(392), 'Japan')
  assert.equal(countryName(276), 'Germany')
  for (const bad of [0, 999, 1000, -4, 1.5, Number.NaN]) assert.equal(countryName(bad), undefined)
})