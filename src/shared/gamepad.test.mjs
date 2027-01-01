// Run with `npm run test:web` (Node strips the TypeScript types of gamepad.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { BUTTON_INDEX, REPEAT_FASTEST_MS, REPEAT_FIRST_MS, REPEAT_START_MS, actionButton, buttonLabel, createPadState, kindFromId, padName, restartPad, stepPad } from './gamepad.ts'

const XBOX = 'Xbox 360 Controller (STANDARD GAMEPAD Vendor: 045e Product: 028e)'
const PLAYSTATION = 'Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)'
const NINTENDO = 'Pro Controller (STANDARD GAMEPAD Vendor: 057e Product: 2009)'
const B = BUTTON_INDEX

const snap = (down = [], axes = [0, 0, 0, 0], extra = {}) => ({
  id: extra.id ?? XBOX,
  mapping: extra.mapping ?? 'standard',
  axes,
  buttons: Array.from({ length: 17 }, (_, index) => ({ pressed: down.includes(index), value: down.includes(index) ? 1 : 0 }))
})

// A controller that is already past the "release everything" wait.
function ready(id = XBOX, options = {}) {
  return stepPad(snap([], [0, 0], { id }), createPadState(id), 0, options).state
}

// Steps through frames [time, pressed buttons, axes] and returns the actions of each frame and the last frame.
function run(id, options, frames, state = ready(id, options)) {
  const all = []
  let frame
  for (const [time, down = [], axes = [0, 0]] of frames) {
    frame = stepPad(snap(down, axes, { id }), state, time, options)
    state = frame.state
    all.push(frame.actions)
  }
  return { all, frame, state }
}

test('the kind comes from the maker ID, and is Xbox when unknown', () => {
  assert.equal(kindFromId(XBOX), 'xbox')
  assert.equal(kindFromId(PLAYSTATION), 'playstation')
  assert.equal(kindFromId(NINTENDO), 'nintendo')
  assert.equal(kindFromId('054C-0CE6-Wireless Controller'), 'playstation')
  assert.equal(kindFromId('057e-2009-Pro Controller'), 'nintendo')
  assert.equal(kindFromId('Generic Pad (STANDARD GAMEPAD Vendor: 1234 Product: 0001)'), 'xbox')
  assert.equal(kindFromId('Some controller'), 'xbox')
  assert.equal(kindFromId(''), 'xbox')
  assert.equal(kindFromId(undefined), 'xbox')
  assert.equal(kindFromId(42), 'xbox')
})

test('the name drops the browser details', () => {
  assert.equal(padName(XBOX), 'Xbox 360 Controller')
  assert.equal(padName('054c-0ce6-Wireless Controller'), 'Wireless Controller')
  assert.equal(padName('Plain name'), 'Plain name')
  assert.equal(padName(null), '')
})

test('every action has a button on every kind of controller', () => {
  const table = {
    xbox: { select: 0, back: 1, favorite: 2, search: 3, prevTab: 4, nextTab: 5, prevLetter: 6, nextLetter: 7, options: 9 },
    playstation: { select: 0, back: 1, favorite: 2, search: 3, prevTab: 4, nextTab: 5, prevLetter: 6, nextLetter: 7, options: 9 },
    nintendo: { select: 1, back: 0, favorite: 2, search: 3, prevTab: 4, nextTab: 5, prevLetter: 6, nextLetter: 7, options: 9 }
  }
  const ids = { xbox: XBOX, playstation: PLAYSTATION, nintendo: NINTENDO }
  for (const [kind, actions] of Object.entries(table)) {
    for (const [action, index] of Object.entries(actions)) {
      assert.equal(B[actionButton(action, kind)], index, kind + ' ' + action)
      const { all } = run(ids[kind], {}, [[10, [index]], [20, []], [30, []]])
      assert.deepEqual(all.flat(), [action], kind + ' ' + action)
    }
  }
})

test('the d-pad and the left stick move in four directions', () => {
  const pad = { up: 12, down: 13, left: 14, right: 15 }
  for (const [dir, index] of Object.entries(pad)) {
    assert.deepEqual(run(XBOX, {}, [[0, [index]]]).all.flat(), [dir])
  }
  assert.deepEqual(run(XBOX, {}, [[0, [], [0, -1]]]).all.flat(), ['up'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [0, 1]]]).all.flat(), ['down'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [-1, 0]]]).all.flat(), ['left'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [1, 0]]]).all.flat(), ['right'])
})

test('Nintendo controllers select with A (right) and go back with B (bottom)', () => {
  assert.deepEqual(run(NINTENDO, {}, [[0, [B.east]]]).all.flat(), ['select'])
  assert.deepEqual(run(NINTENDO, {}, [[0, [B.south]]]).all.flat(), ['back'])
  assert.deepEqual(run(NINTENDO, {}, [[0, [B.west]]]).all.flat(), ['favorite'])
  assert.deepEqual(run(NINTENDO, {}, [[0, [B.north]]]).all.flat(), ['search'])
  assert.equal(buttonLabel('nintendo', 'east'), 'a')
  assert.equal(buttonLabel('nintendo', 'south'), 'b')
  assert.equal(buttonLabel('nintendo', 'west'), 'y')
  assert.equal(buttonLabel('nintendo', 'north'), 'x')
})

test('the swap option reverses select and back on every kind', () => {
  const swap = { swap: true }
  assert.deepEqual(run(XBOX, swap, [[0, [B.south]]]).all.flat(), ['back'])
  assert.deepEqual(run(XBOX, swap, [[0, [B.east]]]).all.flat(), ['select'])
  assert.deepEqual(run(PLAYSTATION, swap, [[0, [B.south]]]).all.flat(), ['back'])
  assert.deepEqual(run(NINTENDO, swap, [[0, [B.south]]]).all.flat(), ['select'])
  assert.deepEqual(run(NINTENDO, swap, [[0, [B.east]]]).all.flat(), ['back'])
  assert.deepEqual(run(XBOX, swap, [[0, [B.west]]]).all.flat(), ['favorite'])
})

test('a kind chosen in Settings decides the layout and the icons', () => {
  const frame = run(XBOX, { kind: 'nintendo' }, [[0, [B.east]]])
  assert.deepEqual(frame.all.flat(), ['select'])
  assert.equal(frame.frame.kind, 'nintendo')
  assert.equal(run(NINTENDO, { kind: null }, [[0, []]]).frame.kind, 'nintendo')
})

test('button names follow each controller', () => {
  assert.deepEqual(['south', 'east', 'west', 'north'].map(b => buttonLabel('xbox', b)), ['a', 'b', 'x', 'y'])
  assert.deepEqual(['south', 'east', 'west', 'north'].map(b => buttonLabel('playstation', b)), ['cross', 'circle', 'square', 'triangle'])
  assert.deepEqual(['lb', 'rb', 'lt', 'rt', 'view', 'menu'].map(b => buttonLabel('playstation', b)), ['l1', 'r1', 'l2', 'r2', 'create', 'options'])
  assert.deepEqual(['lb', 'rb', 'lt', 'rt', 'view', 'menu'].map(b => buttonLabel('nintendo', b)), ['l', 'r', 'zl', 'zr', 'minus', 'plus'])
  assert.equal(buttonLabel('xbox', 'up'), 'dpad')
})

test('the stick dead zone: enters at 0.6, stays until below 0.4', () => {
  const at = (x, y = 0) => [x, y]
  assert.deepEqual(run(XBOX, {}, [[0, [], at(0.59)]]).all.flat(), [])
  assert.deepEqual(run(XBOX, {}, [[0, [], at(0.6)]]).all.flat(), ['right'])
  assert.deepEqual(run(XBOX, {}, [[0, [], at(-0.6)]]).all.flat(), ['left'])
  // latched: it stays held between 0.4 and 0.6 (no new press), and lets go below 0.4
  const held = run(XBOX, {}, [[0, [], at(0.9)], [10, [], at(0.5)], [20, [], at(0.4)]])
  assert.deepEqual(held.all, [['right'], [], []])
  assert.deepEqual(held.frame.held, ['right'])
  const released = run(XBOX, {}, [[0, [], at(0.9)], [10, [], at(0.39)], [20, [], at(0.9)]])
  assert.deepEqual(released.all, [['right'], [], ['right']])
  // a slow drift up to 0.59 never presses
  assert.deepEqual(run(XBOX, {}, [[0, [], at(0.2)], [10, [], at(0.4)], [20, [], at(0.59)]]).all.flat(), [])
  // the dead zone is round: two axes at 0.45 are 0.636 away from the middle
  assert.deepEqual(run(XBOX, {}, [[0, [], [0.45, 0.45]]]).all.flat().length, 1)
  assert.deepEqual(run(XBOX, {}, [[0, [], [0.4, 0.4]]]).all.flat(), [])
})

test('a diagonal gives one direction, the stronger axis, and does not flicker', () => {
  assert.deepEqual(run(XBOX, {}, [[0, [], [0.7, 0.9]]]).all.flat(), ['down'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [-0.9, -0.7]]]).all.flat(), ['left'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [0.7, 0.7]]]).all.flat(), ['right'])
  // while held, the other axis must be clearly stronger before the direction changes
  const wobble = run(XBOX, {}, [[0, [], [1, 0]], [10, [], [0.8, 0.85]], [20, [], [0.7, 0.9]]])
  assert.deepEqual(wobble.all, [['right'], [], ['down']])
})

test('the d-pad held diagonally keeps the first direction and moves on when it is let go', () => {
  const run1 = run(XBOX, {}, [[0, [B.up]], [10, [B.up, B.left]], [20, [B.left]], [30, []]])
  assert.deepEqual(run1.all, [['up'], [], ['left'], []])
})

test('holding a direction repeats after a pause, then faster', () => {
  const frames = []
  for (let time = 0; time <= 2000; time += 10) frames.push([time, [B.down]])
  const { all } = run(XBOX, {}, frames)
  const times = all.flatMap((actions, index) => actions.map(() => frames[index][0]))
  assert.equal(times[0], 0)
  assert.equal(times[1], REPEAT_FIRST_MS)
  assert.ok(times[2] - times[1] >= REPEAT_START_MS - 10 && times[2] - times[1] <= REPEAT_START_MS + 10)
  const gaps = times.slice(1).map((time, index) => time - times[index]).slice(1)
  for (let i = 1; i < gaps.length; i++) assert.ok(gaps[i] <= gaps[i - 1], 'gaps never grow: ' + gaps.join())
  assert.ok(gaps.at(-1) < gaps[0])
  assert.ok(gaps.every(gap => gap >= REPEAT_FASTEST_MS))
  assert.ok(all.flat().every(action => action === 'down'))
})

test('a long pause between readings gives one repeat, not a burst', () => {
  const { all } = run(XBOX, {}, [[0, [B.up]], [5000, [B.up]], [5010, [B.up]]])
  assert.deepEqual(all, [['up'], ['up'], []])
})

test('letting go and pressing again starts over', () => {
  const { all } = run(XBOX, {}, [[0, [B.up]], [100, []], [150, [B.up]], [200, [B.up]]])
  assert.deepEqual(all, [['up'], [], ['up'], []])
})

test('other buttons do not repeat while held', () => {
  const frames = Array.from({ length: 200 }, (_, index) => [index * 10, [B.south]])
  assert.deepEqual(run(XBOX, {}, frames).all.flat(), ['select'])
})

test('after a start, nothing counts until every button is released', () => {
  const id = XBOX
  const first = stepPad(snap([B.south], [0, 0]), createPadState(id), 0)
  assert.deepEqual(first.actions, [])
  assert.equal(first.waiting, true)
  assert.deepEqual(first.held, [])
  const still = stepPad(snap([B.south, B.east], [0, 0]), first.state, 10)
  assert.deepEqual(still.actions, [])
  const other = stepPad(snap([B.east], [0, 0]), still.state, 20)
  assert.deepEqual(other.actions, [])
  assert.equal(other.waiting, true)
  const free = stepPad(snap([], [0, 0]), other.state, 30)
  assert.equal(free.waiting, false)
  assert.deepEqual(free.actions, [])
  assert.deepEqual(stepPad(snap([B.south], [0, 0]), free.state, 40).actions, ['select'])
})

test('a stick held away from the middle or an unmapped button also keeps the wait going', () => {
  const stick = stepPad(snap([], [0.9, 0]), createPadState(XBOX), 0)
  assert.deepEqual(stick.actions, [])
  assert.equal(stick.waiting, true)
  const guide = stepPad(snap([16], [0, 0]), createPadState(XBOX), 0)
  assert.equal(guide.waiting, true)
  assert.equal(stepPad(snap([], [0, 0]), guide.state, 10).waiting, false)
})

test('coming back waits again, and a press that closed a game is not used', () => {
  let state = ready()
  state = run(XBOX, {}, [[0, [B.south]]], state).state
  state = restartPad(state)
  const back = stepPad(snap([B.south], [0, 0]), state, 100)
  assert.deepEqual(back.actions, [])
  assert.equal(back.waiting, true)
  assert.deepEqual(run(XBOX, {}, [[110, []], [120, [B.south]]], back.state).all, [[], ['select']])
})

test('a held direction during the wait does not repeat afterwards', () => {
  const { all } = run(XBOX, {}, [[0, [B.up]], [500, [B.up]], [600, []], [700, []]], createPadState(XBOX))
  assert.deepEqual(all.flat(), [])
})

test('View and Menu together open the console view, and do not also fire Options', () => {
  // Menu first, then View
  let r = run(XBOX, {}, [[0, [B.menu]], [50, [B.menu, B.view]], [100, [B.menu, B.view]], [150, [B.view]], [200, []]])
  assert.deepEqual(r.all, [[], ['openConsole'], [], [], []])
  // both in the same reading
  r = run(XBOX, {}, [[0, [B.view, B.menu]], [50, []]])
  assert.deepEqual(r.all, [['openConsole'], []])
  // View first, then Menu, then Menu let go first
  r = run(XBOX, {}, [[0, [B.view]], [50, [B.view, B.menu]], [100, [B.view]], [150, []]])
  assert.deepEqual(r.all, [[], ['openConsole'], [], []])
  // held chord does not fire again, and lights up
  r = run(XBOX, {}, [[0, [B.view, B.menu]], [500, [B.view, B.menu]]])
  assert.deepEqual(r.all, [['openConsole'], []])
  assert.deepEqual(r.frame.held, ['openConsole'])
  // after everything is let go the chord works again, and Options too
  r = run(XBOX, {}, [[0, [B.view, B.menu]], [10, []], [20, [B.view, B.menu]], [30, []], [40, [B.menu]], [50, []]])
  assert.deepEqual(r.all, [['openConsole'], [], ['openConsole'], [], [], ['options']])
})

test('Menu alone gives Options when it is let go, View alone gives nothing', () => {
  const menu = run(XBOX, {}, [[0, [B.menu]], [50, [B.menu]], [100, []]])
  assert.deepEqual(menu.all, [[], [], ['options']])
  assert.deepEqual(run(XBOX, {}, [[0, [B.view]], [50, []]]).all.flat(), [])
  assert.deepEqual(run(XBOX, {}, [[0, [B.menu]]]).frame.held, ['options'])
  // Menu held while the wait ends does not give Options when let go during the wait
  const waiting = run(XBOX, {}, [[0, [B.menu]], [50, []], [60, []]], createPadState(XBOX))
  assert.deepEqual(waiting.all.flat(), [])
})

test('triggers count as pressed from half way, even if the browser says not pressed', () => {
  const pad = (value, pressed = false) => ({ ...snap([], [0, 0]), buttons: Array.from({ length: 17 }, (_, index) => index === B.rt ? { pressed, value } : { pressed: false, value: 0 }) })
  assert.deepEqual(stepPad(pad(0.49), ready(), 0).actions, [])
  assert.deepEqual(stepPad(pad(0.5), ready(), 0).actions, ['nextLetter'])
  assert.deepEqual(stepPad(pad(0, true), ready(), 0).actions, ['nextLetter'])
  // a face button with a half value but not pressed is not pressed
  const half = { ...snap([], [0, 0]), buttons: Array.from({ length: 17 }, (_, index) => index === B.south ? { pressed: false, value: 0.9 } : { pressed: false, value: 0 }) }
  assert.deepEqual(stepPad(half, ready(), 0).actions, [])
})

test('several controllers each keep their own state', () => {
  const a = ready(XBOX)
  const b = ready(PLAYSTATION)
  const a1 = stepPad(snap([B.up], [0, 0], { id: XBOX }), a, 0)
  const b1 = stepPad(snap([B.south], [0, 0], { id: PLAYSTATION }), b, 0)
  assert.deepEqual(a1.actions, ['up'])
  assert.deepEqual(b1.actions, ['select'])
  // A keeps holding and repeats on its own clock; B pressing later does not restart A
  const a2 = stepPad(snap([B.up], [0, 0], { id: XBOX }), a1.state, REPEAT_FIRST_MS)
  const b2 = stepPad(snap([B.south], [0, 0], { id: PLAYSTATION }), b1.state, REPEAT_FIRST_MS)
  assert.deepEqual(a2.actions, ['up'])
  assert.deepEqual(b2.actions, [])
  assert.equal(a2.kind, 'xbox')
  assert.equal(b2.kind, 'playstation')
})

test('a controller swapped into the same slot starts with the wait', () => {
  const state = ready(XBOX)
  const next = stepPad(snap([B.south], [0, 0], { id: NINTENDO }), state, 0)
  assert.deepEqual(next.actions, [])
  assert.equal(next.waiting, true)
  assert.equal(next.kind, 'nintendo')
})

test('disconnecting while holding leaves no action behind, and plugging it in again waits', () => {
  const held = run(XBOX, {}, [[0, [B.up]], [100, [B.up]]])
  // the browser stops delivering the pad; when it is back, the old state is thrown away
  const again = stepPad(snap([B.up], [0, 0]), restartPad(held.state), 5000)
  assert.deepEqual(again.actions, [])
  assert.equal(again.waiting, true)
})

test('controllers without the standard layout are reported and ignored', () => {
  const odd = snap([B.south, B.up], [1, 0], { mapping: '' })
  const frame = stepPad(odd, ready(), 0)
  assert.equal(frame.supported, false)
  assert.deepEqual(frame.actions, [])
  assert.deepEqual(frame.held, [])
  assert.equal(stepPad(snap([], [0, 0], { mapping: 'standard' }), ready(), 0).supported, true)
})

test('odd snapshots never throw and never act', () => {
  const odd = [
    {},
    { mapping: 'standard' },
    { mapping: 'standard', buttons: null, axes: null },
    { mapping: 'standard', buttons: 'abc', axes: 'xyz' },
    { mapping: 'standard', buttons: [], axes: [] },
    { mapping: 'standard', buttons: [null, undefined, 3, 'x', {}], axes: [NaN, Infinity, -Infinity] },
    { mapping: 'standard', buttons: Array.from({ length: 40 }, () => ({ pressed: 'yes', value: NaN })), axes: [undefined, null] },
    { id: 7, mapping: 'standard', buttons: [{ pressed: false, value: NaN }], axes: ['1', '1'] }
  ]
  for (const item of odd) {
    let state = createPadState('')
    for (let time = 0; time < 5; time++) {
      const frame = stepPad(item, state, time * 100)
      state = frame.state
      assert.deepEqual(frame.actions, [], JSON.stringify(item))
      assert.ok(Number.isFinite(frame.stick.x) && Number.isFinite(frame.stick.y))
    }
  }
})

test('missing buttons count as not pressed, extra ones are ignored', () => {
  const few = { id: XBOX, mapping: 'standard', axes: [0, 0], buttons: [{ pressed: false, value: 0 }, { pressed: true, value: 1 }] }
  const frame = stepPad(few, ready(), 0)
  assert.deepEqual(frame.actions, ['back'])
  const sixteen = { ...snap([B.view, B.menu]), buttons: snap([B.view, B.menu]).buttons.slice(0, 16) }
  assert.deepEqual(stepPad(sixteen, ready(), 0).actions, ['openConsole'])
})

test('a NaN axis next to a good one still reads the good one', () => {
  assert.deepEqual(run(XBOX, {}, [[0, [], [NaN, 1]]]).all.flat(), ['down'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [1, NaN]]]).all.flat(), ['right'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [5, 0]]]).all.flat(), ['right'])
})

test('held actions show what is pressed right now', () => {
  const frame = run(XBOX, {}, [[0, [B.south, B.lb, B.left]]]).frame
  assert.deepEqual([...frame.held].sort(), ['left', 'prevTab', 'select'])
  assert.deepEqual(run(XBOX, {}, [[0, [], [0.3, -0.2]]]).frame.stick, { x: 0.3, y: -0.2 })
})
