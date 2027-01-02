// Run with `npm run test:web` (Node strips the TypeScript types of stats.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { barWidth, busiest, calendarYears, countryGames, dayTotals, daysInMonth, decadeGames, defaultDirection, finishedMoreThanOnce, formatPercent, formatRating, gamesRated, genreLabel, highestRated, initials, lastMonths, mapShare, playedIn, playtimeBreakdown, ratingStep, seriesGames, shade, sortTop, storeHint, tasteByYear } from './stats.ts'

test('formatPercent: whole numbers, one decimal, tiny shares and bad input', () => {
  assert.equal(formatPercent(50), '50%')
  assert.equal(formatPercent(66.7), '66.7%')
  assert.equal(formatPercent(100), '100%')
  assert.equal(formatPercent(0.04), '<0.1%')
  assert.equal(formatPercent(0), '0%')
  assert.equal(formatPercent(100.04), '100%')
  for (const bad of [undefined, null, -5, Number.NaN, Number.POSITIVE_INFINITY]) assert.equal(formatPercent(bad), '0%')
})

test('barWidth: clamped, with a sliver for a tiny share and nothing for none', () => {
  assert.equal(barWidth(1, 4), 25)
  assert.equal(barWidth(5, 4), 100)
  assert.equal(barWidth(0, 4), 0)
  assert.equal(barWidth(1, 0), 0)
  assert.equal(barWidth(1, 100000), 1)
  assert.equal(barWidth(Number.NaN, 4), 0)
})

const row = (title, seconds) => ({ gameId: title, title, seconds, trackedSeconds: seconds, percent: 0, store: 'Steam' })

test('sortTop: time biggest first with title ties, title ignoring case, input untouched', () => {
  const list = [row('b', 10), row('A', 10), row('c', 50)]
  assert.deepEqual(sortTop(list, 'seconds', 'desc').map(r => r.title), ['c', 'A', 'b'])
  assert.deepEqual(sortTop(list, 'seconds', 'asc').map(r => r.title), ['A', 'b', 'c'])
  assert.deepEqual(sortTop(list, 'title', 'asc').map(r => r.title), ['A', 'b', 'c'])
  assert.deepEqual(sortTop(list, 'title', 'desc').map(r => r.title), ['c', 'b', 'A'])
  assert.equal(list[0].title, 'b')
  assert.equal(defaultDirection('title'), 'asc')
  assert.equal(defaultDirection('seconds'), 'desc')
})

test('storeHint: none, one store, several', () => {
  assert.equal(storeHint([]), '')
  assert.equal(storeHint(['Steam']), 'includes Steam playtime')
  assert.equal(storeHint(['Steam', 'GOG']), 'includes Steam and GOG playtime')
  assert.equal(storeHint(['Steam', 'GOG', 'Epic']), 'includes Steam, GOG and Epic playtime')
})

test('playtimeBreakdown: tracked only, or tracked against the store with the larger counted', () => {
  const fmt = s => s + 's'
  assert.equal(playtimeBreakdown({ seconds: 60, trackedSeconds: 60 }, fmt), 'GameLobbies tracked: 60s')
  assert.equal(
    playtimeBreakdown({ seconds: 900, trackedSeconds: 60, storeSeconds: 900, storeSource: 'Steam' }, fmt),
    'GameLobbies tracked: 60s\nSteam reports: 900s\nCounted: 900s (the larger of the two, never added)'
  )
})

const g = (id, extra = {}) => ({ id, title: id, seconds: 0, genres: [], developers: [], publishers: [], finished: 0, ...extra })
const at = (y, m, d, h = 12) => new Date(y, m - 1, d, h).getTime()

test('highestRated and gamesRated: best first, then most played, then title; unrated left out', () => {
  const games = [g('b', { rating: 4, seconds: 10 }), g('a', { rating: 4, seconds: 10 }), g('c', { rating: 5 }), g('d', { rating: 4, seconds: 99 }), g('e')]
  assert.deepEqual(highestRated(games).map(x => x.id), ['c', 'd', 'a', 'b'])
  assert.deepEqual(gamesRated(games, 4).map(x => x.id), ['d', 'a', 'b'])
  assert.deepEqual(gamesRated(games, 0.5), [])
  assert.equal(ratingStep(0), 0.5)
  assert.equal(ratingStep(9), 5)
})

test('formatRating: one decimal, a dash for nothing', () => {
  assert.equal(formatRating(4), '4.0')
  assert.equal(formatRating(3.46), '3.5')
  assert.equal(formatRating(undefined), '–')
  assert.equal(formatRating(Number.NaN), '–')
})

test('decadeGames and finishedMoreThanOnce', () => {
  const games = [g('x', { year: 1999 }), g('y', { year: 1990, rating: 3 }), g('z', { year: 2000, rating: 5 }), g('w', { finished: 3 }), g('v', { finished: 2, seconds: 5 }), g('u', { finished: 1 })]
  assert.deepEqual(decadeGames(games, 1990).map(x => x.id), ['y', 'x'])
  assert.deepEqual(decadeGames(games, 2000).map(x => x.id), ['z'])
  assert.deepEqual(finishedMoreThanOnce(games).map(x => x.id), ['w', 'v'])
})

test('lastMonths: twelve local months up to now, oldest first, sessions counted in the month they started', () => {
  const now = at(2026, 3, 15)
  const bars = lastMonths([[0, at(2026, 3, 1, 0), 60], [0, at(2025, 4, 30, 23), 30], [0, at(2025, 3, 31, 23), 999], [0, at(2026, 4, 1), 5], [0, at(2026, 3, 2), -10]], now)
  assert.equal(bars.length, 12)
  assert.deepEqual([bars[0].year, bars[0].month], [2025, 3])
  assert.deepEqual([bars[11].year, bars[11].month], [2026, 2])
  assert.equal(bars[0].seconds, 30)
  assert.equal(bars[11].seconds, 60)
  assert.equal(bars.reduce((s, b) => s + b.seconds, 0), 90)
  assert.equal(busiest(bars.map(b => b.seconds)), 11)
  assert.equal(busiest([0, 0]), -1)
  assert.equal(busiest([3, 5, 5]), 1)
})

test('tasteByYear: genres of the games played or finished each year, newest first, top three', () => {
  const games = [g('a', { genres: ['Puzzle', 'Adventure'] }), g('b', { genres: ['Adventure'] }), g('c', { genres: ['Shooter', 'Indie', 'Racing', 'Sport'] }), g('d')]
  const sessions = [[0, at(2024, 6, 1), 60], [1, at(2024, 7, 1), 60], [1, at(2024, 8, 1), 60], [3, at(2024, 8, 1), 60]]
  const finished = [{ id: 1, gameId: 'c', title: 'c', date: '2023-02-02', finishSeconds: null, full: false }, { id: 2, gameId: 'a', title: 'a', date: null, finishSeconds: null, full: false }, { id: 3, gameId: 'gone', title: 'x', date: '2023-01-01', finishSeconds: null, full: false }]
  const taste = tasteByYear(games, sessions, finished)
  assert.deepEqual(taste.map(y => y.year), ['2024', '2023'])
  assert.deepEqual(taste[0], { year: '2024', games: 2, top: [{ name: 'Adventure', count: 2 }, { name: 'Puzzle', count: 1 }] })
  assert.deepEqual(taste[1].top.map(x => x.name), ['Indie', 'Racing', 'Shooter'])
  assert.equal(taste[1].games, 1)
})

test('calendar: years newest first, local day totals, shades and the games of a day or month', () => {
  const sessions = [[0, at(2026, 3, 5, 23), 600], [1, at(2026, 3, 5, 1), 1200], [0, at(2026, 3, 6), 60], [1, at(2025, 12, 31, 23), 30], [2, at(2024, 1, 1), 0]]
  assert.deepEqual(calendarYears(sessions), [2026, 2025])
  assert.deepEqual([...dayTotals(sessions, 2026)], [['2026-03-05', 1800], ['2026-03-06', 60]])
  assert.equal(shade(0, 1800), 0)
  assert.equal(shade(60, 1800), 1)
  assert.equal(shade(1800, 1800), 4)
  assert.equal(shade(5, 0), 0)
  assert.deepEqual(playedIn(sessions, '2026-03-05'), [{ index: 1, seconds: 1200 }, { index: 0, seconds: 600 }])
  assert.deepEqual(playedIn(sessions, '2026-03'), [{ index: 1, seconds: 1200 }, { index: 0, seconds: 660 }])
  assert.equal(daysInMonth(2024, 1), 29)
  assert.equal(daysInMonth(2026, 1), 28)
})

test('initials and genre names', () => {
  assert.equal(initials('Ryu Ga Gotoku Studio'), 'RG')
  assert.equal(initials('Treyarch'), 'T')
  assert.equal(initials('id Software'), 'IS')
  assert.equal(initials('  '), '?')
  assert.equal(initials('Naughty-Dog'), 'ND')
  assert.equal(genreLabel('Role-playing (RPG)'), 'Role-playing (RPG)')
  assert.equal(genreLabel('first-person shooter'), 'first-person shooter')
})
test('mapShare: none, a floor for one game, full for the busiest, a square-root scale in between', () => {
  assert.equal(mapShare(0, 10), 0)
  assert.equal(mapShare(-1, 10), 0)
  assert.equal(mapShare(1, 1), 100, 'a single country')
  assert.equal(mapShare(3, 3), 100, 'all equal')
  assert.equal(mapShare(1, 100), 20)
  assert.equal(mapShare(100, 100), 100)
  assert.equal(mapShare(25, 100), 56, 'square root, not linear (44)')
  let last = 0
  for (let n = 1; n <= 100; n++) { const s = mapShare(n, 100); assert.ok(s >= last && s >= 20 && s <= 100); last = s }
  assert.ok(mapShare(2, 200) > mapShare(1, 200), 'one dominant country leaves the others apart')
})

test('seriesGames and countryGames pick and order the games', () => {
  const g = (id, extra) => ({ id, title: id, seconds: 0, genres: [], developers: [], publishers: [], finished: 0, series: [], countries: [], ...extra })
  const games = [g('B', { series: ['Yakuza'], year: 2020, countries: [392], seconds: 5 }), g('A', { series: ['yakuza'], year: 2015, countries: [392, 826], seconds: 9 }), g('C', { series: ['Other'], countries: [826], seconds: 1 }), g('D', { series: ['Yakuza'] })]
  assert.deepEqual(seriesGames(games, 'Yakuza').map(x => x.id), ['A', 'B', 'D'])
  assert.deepEqual(countryGames(games, 392).map(x => x.id), ['A', 'B'])
  assert.deepEqual(countryGames(games, 826).map(x => x.id), ['A', 'C'])
  assert.deepEqual(countryGames(games, 4), [])
})
