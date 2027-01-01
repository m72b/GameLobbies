// Run with `npm run test:web` (Node strips the TypeScript types of density.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { estimateRowHeight, gridColumns, gridMetrics, isGridDensity, themeGapPx } from './density.ts'

test('themeGapPx: reads pixel values and falls back for anything else', () => {
  assert.equal(themeGapPx('9px'), 9)
  assert.equal(themeGapPx('16px'), 16)
  assert.equal(themeGapPx(undefined), 16)
  assert.equal(themeGapPx('1rem'), 16)
  assert.equal(themeGapPx('-4px'), 16)
})

test('gridMetrics: Default keeps the theme gap and today\'s spacing', () => {
  assert.deepEqual(gridMetrics('16px', 'default'), { gap: 16, rowGap: 24, titleGap: 8, subtitleGap: 4 })
  assert.deepEqual(gridMetrics('16px', undefined), gridMetrics('16px', 'default'))
  assert.equal(gridMetrics('9px', 'default').gap, 9)
})

test('gridMetrics: Comfortable is looser and Compact is tighter than Default', () => {
  for (const gap of ['4px', '9px', '16px', '30px']) {
    const comfortable = gridMetrics(gap, 'comfortable')
    const normal = gridMetrics(gap, 'default')
    const compact = gridMetrics(gap, 'compact')
    assert.ok(comfortable.gap >= normal.gap && normal.gap >= compact.gap, gap)
    assert.ok(comfortable.rowGap > normal.rowGap && normal.rowGap > compact.rowGap, gap)
    assert.ok(comfortable.titleGap > normal.titleGap && normal.titleGap > compact.titleGap, gap)
    assert.ok(compact.gap >= Math.min(6, themeGapPx(gap)), gap)
  }
})

test('gridMetrics: the gap never grows past 64px', () => {
  assert.equal(gridMetrics('99px', 'comfortable').gap, 64)
  assert.equal(gridMetrics('99px', 'default').gap, 64)
})

test('gridColumns and estimateRowHeight follow the density', () => {
  const comfortable = gridMetrics('16px', 'comfortable')
  const compact = gridMetrics('16px', 'compact')
  assert.ok(gridColumns(1200, 172, compact.gap) >= gridColumns(1200, 172, comfortable.gap))
  assert.equal(gridColumns(100, 250, 16), 2)
  assert.equal(estimateRowHeight(172, gridMetrics('16px', 'default')), 172 * 1.5 + 72)
  assert.ok(estimateRowHeight(172, comfortable) > estimateRowHeight(172, compact))
})

test('isGridDensity: only the three names', () => {
  assert.ok(isGridDensity('compact'))
  assert.ok(!isGridDensity('tiny'))
  assert.ok(!isGridDensity(undefined))
})
