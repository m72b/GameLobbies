// Controller input as plain functions: a snapshot of one controller (the browser's Gamepad API) goes in,
// actions for the app come out. Nothing here touches the browser, so every rule is tested in gamepad.test.mjs.
// Only controllers with the "standard" layout are used; buttons are named by position (south is the bottom one).

export type PadAction =
  | 'up' | 'down' | 'left' | 'right'
  | 'select' | 'back' | 'favorite' | 'search'
  | 'prevTab' | 'nextTab' | 'prevLetter' | 'nextLetter'
  | 'options' | 'openConsole'
export type PadKind = 'xbox' | 'playstation' | 'nintendo'
export type ButtonId =
  | 'south' | 'east' | 'west' | 'north'
  | 'lb' | 'rb' | 'lt' | 'rt' | 'view' | 'menu'
  | 'up' | 'down' | 'left' | 'right'

/** The part of a browser Gamepad that is read. Anything may be missing or odd; it is cleaned up first. */
export interface PadSnapshot {
  id?: unknown
  mapping?: unknown
  buttons?: unknown
  axes?: unknown
}

export interface PadOptions {
  /** A kind chosen in Settings; without it the kind comes from the controller's id. */
  kind?: PadKind | null
  /** Swap select and back, relative to the controller's normal order. */
  swap?: boolean
}

export interface PadState {
  /** Raw pressed state of each standard button at the last step. */
  prev: readonly boolean[]
  /** After a start, a return or a change of controller, nothing counts until every button is released. */
  waiting: boolean
  /** The stick's latched direction (with hysteresis). */
  stick: Direction | null
  /** The direction being held and when it repeats next. */
  repeat: { dir: Direction; next: number; count: number } | null
  /** View and Menu were pressed together and are not all released yet. */
  chord: boolean
  id: string
}

export type Direction = 'up' | 'down' | 'left' | 'right'

export interface PadFrame {
  state: PadState
  /** What to do now, in order. */
  actions: PadAction[]
  /** Actions whose button is held right now (for showing them lit). */
  held: PadAction[]
  kind: PadKind
  supported: boolean
  /** The left stick, cleaned up, for drawing. */
  stick: { x: number; y: number }
  /** True while waiting for every button to be released. */
  waiting: boolean
}

export const BUTTON_INDEX: Record<ButtonId, number> = {
  south: 0, east: 1, west: 2, north: 3, lb: 4, rb: 5, lt: 6, rt: 7, view: 8, menu: 9,
  up: 12, down: 13, left: 14, right: 15
}
const BUTTON_COUNT = 17

/** The stick turns into a direction above ENTER and lets go below EXIT (distance from the middle, 0 to 1). */
export const STICK_ENTER = 0.6
export const STICK_EXIT = 0.4
/** While held, the other axis takes over only when it is this much stronger. */
const STICK_SWITCH = 0.15
const TRIGGER_AT = 0.5
export const REPEAT_FIRST_MS = 400
export const REPEAT_START_MS = 160
export const REPEAT_FASTEST_MS = 60
const REPEAT_STEP_MS = 12

const DIRECTIONS: readonly Direction[] = ['up', 'down', 'left', 'right']

export function kindFromId(id: unknown): PadKind {
  if (typeof id !== 'string') return 'xbox'
  const vendor = /vendor:\s*([0-9a-f]{4})/i.exec(id)?.[1] ?? /^([0-9a-f]{4})-[0-9a-f]{4}/i.exec(id)?.[1]
  switch (vendor?.toLowerCase()) {
    case '054c': return 'playstation'
    case '057e': return 'nintendo'
    default: return 'xbox'
  }
}

/** A controller's name without the browser's technical tail, for showing. */
export function padName(id: unknown): string {
  if (typeof id !== 'string') return ''
  return id.replace(/\s*\((?:STANDARD GAMEPAD\s*)?(?:Vendor|Product)[^)]*\)\s*$/i, '').replace(/^[0-9a-f]{4}-[0-9a-f]{4}-/i, '').trim()
}

/** The button that does an action, by position. Directions use the D-pad. */
export function actionButton(action: PadAction, kind: PadKind, swap = false): ButtonId {
  const confirmOnEast = (kind === 'nintendo') !== swap
  switch (action) {
    case 'select': return confirmOnEast ? 'east' : 'south'
    case 'back': return confirmOnEast ? 'south' : 'east'
    case 'favorite': return 'west'
    case 'search': return 'north'
    case 'prevTab': return 'lb'
    case 'nextTab': return 'rb'
    case 'prevLetter': return 'lt'
    case 'nextLetter': return 'rt'
    case 'options': return 'menu'
    case 'openConsole': return 'menu'
    default: return action
  }
}

/** The name of a button on a kind of controller, for example "zl" or "cross". Used for the spoken name. */
export function buttonLabel(kind: PadKind, button: ButtonId): string {
  const faces: Record<PadKind, Record<'south' | 'east' | 'west' | 'north', string>> = {
    xbox: { south: 'a', east: 'b', west: 'x', north: 'y' },
    playstation: { south: 'cross', east: 'circle', west: 'square', north: 'triangle' },
    nintendo: { south: 'b', east: 'a', west: 'y', north: 'x' }
  }
  const shoulders: Record<PadKind, Record<'lb' | 'rb' | 'lt' | 'rt' | 'view' | 'menu', string>> = {
    xbox: { lb: 'lb', rb: 'rb', lt: 'lt', rt: 'rt', view: 'view', menu: 'menu' },
    playstation: { lb: 'l1', rb: 'r1', lt: 'l2', rt: 'r2', view: 'create', menu: 'options' },
    nintendo: { lb: 'l', rb: 'r', lt: 'zl', rt: 'zr', view: 'minus', menu: 'plus' }
  }
  if (button === 'south' || button === 'east' || button === 'west' || button === 'north') return faces[kind][button]
  if (button === 'up' || button === 'down' || button === 'left' || button === 'right') return 'dpad'
  return shoulders[kind][button]
}

export function createPadState(id = ''): PadState {
  return { prev: Array(BUTTON_COUNT).fill(false), waiting: true, stick: null, repeat: null, chord: false, id }
}

/** Call after the window came back, or anything else that may have left a button pressed unnoticed. */
export function restartPad(state: PadState): PadState {
  return createPadState(state.id)
}

function cleanAxis(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? Math.max(-1, Math.min(1, value)) : 0
}

function buttonsDown(buttons: unknown): boolean[] {
  const list = Array.isArray(buttons) ? buttons : []
  return Array.from({ length: BUTTON_COUNT }, (_, index) => {
    const button = list[index] as { pressed?: unknown; value?: unknown } | null | undefined
    if (!button || typeof button !== 'object') return false
    const analog = index === BUTTON_INDEX.lt || index === BUTTON_INDEX.rt
    return button.pressed === true || (analog && typeof button.value === 'number' && button.value >= TRIGGER_AT)
  })
}

function stickDirection(x: number, y: number, latched: Direction | null): Direction | null {
  const size = Math.hypot(x, y)
  if (latched ? size < STICK_EXIT : size < STICK_ENTER) return null
  const horizontal = Math.abs(x) >= Math.abs(y)
  if (latched) {
    const wasHorizontal = latched === 'left' || latched === 'right'
    const [own, other] = wasHorizontal ? [Math.abs(x), Math.abs(y)] : [Math.abs(y), Math.abs(x)]
    if (other <= own + STICK_SWITCH) {
      return wasHorizontal ? (x < 0 ? 'left' : 'right') : (y < 0 ? 'up' : 'down')
    }
  }
  return horizontal ? (x < 0 ? 'left' : 'right') : (y < 0 ? 'up' : 'down')
}

function repeatInterval(count: number): number {
  return Math.max(REPEAT_FASTEST_MS, REPEAT_START_MS - count * REPEAT_STEP_MS)
}

/**
 * One reading of one controller. `now` is in milliseconds. Returns the new state and what to do.
 * A controller without the standard layout gives no actions and `supported: false`.
 */
export function stepPad(snapshot: PadSnapshot, state: PadState, now: number, options: PadOptions = {}): PadFrame {
  const id = typeof snapshot.id === 'string' ? snapshot.id : ''
  const kind = options.kind ?? kindFromId(id)
  const swap = options.swap === true
  const supported = snapshot.mapping === 'standard'
  const idle = (next: PadState): PadFrame => ({ state: next, actions: [], held: [], kind, supported, stick: { x: 0, y: 0 }, waiting: next.waiting })
  if (!supported) return idle({ ...createPadState(id), waiting: true })
  if (id !== state.id) state = createPadState(id)

  const axes = Array.isArray(snapshot.axes) ? snapshot.axes : []
  const x = cleanAxis(axes[0])
  const y = cleanAxis(axes[1])
  const down = buttonsDown(snapshot.buttons)
  const stick = stickDirection(x, y, state.stick)

  if (state.waiting) {
    const still = down.some(Boolean) || Math.hypot(x, y) >= STICK_EXIT
    return { ...idle({ ...state, prev: down, waiting: still, stick: null, repeat: null, chord: false }), stick: { x, y } }
  }

  const actions: PadAction[] = []
  const held: PadAction[] = []
  const index = (action: PadAction) => BUTTON_INDEX[actionButton(action, kind, swap)]
  const pressedNow = (action: PadAction) => down[index(action)] && !state.prev[index(action)]

  let chord = state.chord
  if (down[BUTTON_INDEX.view] && down[BUTTON_INDEX.menu] && !chord) {
    chord = true
    actions.push('openConsole')
  }
  if (chord) held.push('openConsole')

  for (const action of ['select', 'back', 'favorite', 'search', 'prevTab', 'nextTab', 'prevLetter', 'nextLetter'] as const) {
    if (down[index(action)]) held.push(action)
    if (pressedNow(action)) actions.push(action)
  }

  const menu = BUTTON_INDEX.menu
  if (!chord && down[menu]) held.push('options')
  if (state.prev[menu] && !down[menu] && !state.chord) actions.push('options')
  if (chord && !down[BUTTON_INDEX.view] && !down[menu]) chord = false

  const pad = DIRECTIONS.filter(dir => down[BUTTON_INDEX[dir]])
  const wanted = [...pad, ...(stick ? [stick] : [])]
  let repeat = state.repeat
  if (wanted.length === 0) repeat = null
  else if (!repeat || !wanted.includes(repeat.dir)) {
    repeat = { dir: wanted[0], next: now + REPEAT_FIRST_MS, count: 0 }
    actions.push(repeat.dir)
  } else if (now >= repeat.next) {
    repeat = { dir: repeat.dir, next: now + repeatInterval(repeat.count), count: repeat.count + 1 }
    actions.push(repeat.dir)
  }
  if (repeat) held.push(repeat.dir)

  return { state: { ...state, prev: down, waiting: false, stick, repeat, chord }, actions, held, kind, supported, stick: { x, y }, waiting: false }
}
