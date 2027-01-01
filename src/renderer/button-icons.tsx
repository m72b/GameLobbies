// Controller and keyboard button icons, drawn here as simple one-color shapes that follow the theme
// (currentColor). No maker artwork, logos or colors. Each has a spoken name in the chosen language.

import type { ReactNode } from 'react'
import { actionButton, buttonLabel, type ButtonId, type PadAction, type PadKind } from '../shared/gamepad'
import { t, type TextKey } from '../shared/i18n'
import './button-icons.css'

export type IconKind = PadKind | 'keyboard'

const FACE_LETTER: Record<string, string> = { a: 'A', b: 'B', x: 'X', y: 'Y' }
const SHOULDER_TEXT: Record<string, string> = { lb: 'LB', rb: 'RB', lt: 'LT', rt: 'RT', l: 'L', r: 'R', zl: 'ZL', zr: 'ZR', l1: 'L1', r1: 'R1', l2: 'L2', r2: 'R2' }
const KEYS: Partial<Record<PadAction, string>> = { select: 'Enter', back: 'Esc', favorite: 'F', search: 'Ctrl+K', prevTab: 'PgUp', nextTab: 'PgDn', prevLetter: 'Home', nextLetter: 'End', options: 'O', openConsole: 'F11' } // i18n-same

const DPAD_ARM: Record<string, string> = { up: 'M11.5 4.5h5v5h-5z', down: 'M11.5 18.5h5v5h-5z', left: 'M4.5 11.5h5v5h-5z', right: 'M18.5 11.5h5v5h-5z' }
const ARROWS: Record<'up' | 'down' | 'left' | 'right', string> = { up: '↑', down: '↓', left: '←', right: '→' }

export function buttonName(kind: PadKind, button: ButtonId): string {
  return t(('controller.button.' + buttonLabel(kind, button)) as TextKey)
}

export function keyName(action: PadAction): string {
  const key = KEYS[action]
  return key ? t('controller.key', { key }) : t('controller.arrowKeys')
}

/** The spoken name of an action's button, for example "ZL button" or "Enter key". */
export function actionName(kind: IconKind, action: PadAction, swap = false): string {
  if (kind === 'keyboard') return keyName(action)
  if (action === 'openConsole') return buttonName(kind, 'view') + ' + ' + buttonName(kind, 'menu')
  return buttonName(kind, actionButton(action, kind, swap))
}

function Svg({ name, lit, wide, children }: { name: string | null; lit?: boolean; wide?: boolean; children: ReactNode }) {
  return <svg className={'pad-icon' + (lit ? ' lit' : '')} viewBox={wide ? '0 0 40 28' : '0 0 28 28'} width={wide ? 40 : 28} height={28} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round"
    role={name ? 'img' : undefined} aria-label={name ?? undefined} aria-hidden={name ? undefined : true} focusable="false">{children}</svg>
}

function glyph({ kind, button }: { kind: PadKind; button: ButtonId }): { wide: boolean; body: ReactNode } {
  const label = buttonLabel(kind, button)
  if (label === 'dpad') return { wide: false, body: <><path className="pad-body" d="M10 3h8v7h7v8h-7v7h-8v-7H3v-8h7z" /><path d={DPAD_ARM[button]} fill="currentColor" stroke="none" /></> }
  if (FACE_LETTER[label]) return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" /><text x="14" y="19" textAnchor="middle" fontSize="14" fontWeight="600" fill="currentColor" stroke="none">{FACE_LETTER[label]}</text></> }
  if (label === 'cross') return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" /><path d="M9.5 9.5l9 9M18.5 9.5l-9 9" /></> }
  if (label === 'circle') return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" /><circle cx="14" cy="14" r="5" /></> }
  if (label === 'square') return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" /><rect x="9.5" y="9.5" width="9" height="9" /></> }
  if (label === 'triangle') return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" /><path d="M14 8.5l5.2 9H8.8z" /></> }
  if (SHOULDER_TEXT[label]) return { wide: true, body: <><rect className="pad-body" x="2" y="4" width="36" height="20" rx="8" /><text x="20" y="19" textAnchor="middle" fontSize="13" fontWeight="600" fill="currentColor" stroke="none">{SHOULDER_TEXT[label]}</text></> }
  const inner = label === 'plus' ? <path d="M14 8v12M8 14h12" />
    : label === 'minus' ? <path d="M8 14h12" />
      : label === 'view' || label === 'create' ? <><rect x="8" y="10" width="8" height="8" /><path d="M12 10V7h8v8h-4" /></>
        : <path d="M8.5 9.5h11M8.5 14h11M8.5 18.5h11" />
  return { wide: false, body: <><circle className="pad-body" cx="14" cy="14" r="11" />{inner}</> }
}

/** One controller button, by position, drawn the way the given kind of controller labels it. */
export function ButtonIcon({ kind, button, lit, decorative }: { kind: PadKind; button: ButtonId; lit?: boolean; decorative?: boolean }) {
  const { wide, body } = glyph({ kind, button })
  return <Svg name={decorative ? null : buttonName(kind, button)} lit={lit} wide={wide}>{body}</Svg>
}

export function StickIcon({ lit, decorative }: { lit?: boolean; decorative?: boolean }) {
  return <Svg name={decorative ? null : t('controller.button.stick')} lit={lit}><circle className="pad-body" cx="14" cy="14" r="11" /><circle cx="14" cy="14" r="4.5" /></Svg>
}

function KeyCap({ text, name, lit }: { text: string; name: string | null; lit?: boolean }) {
  const width = Math.max(28, 12 + text.length * 8)
  return <svg className={'pad-icon' + (lit ? ' lit' : '')} viewBox={'0 0 ' + width + ' 28'} width={width} height={28} fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinejoin="round"
    role={name ? 'img' : undefined} aria-label={name ?? undefined} aria-hidden={name ? undefined : true} focusable="false">
    <rect className="pad-body" x="2" y="3" width={width - 4} height="22" rx="5" />
    <text x={width / 2} y="18.5" textAnchor="middle" fontSize="13" fontWeight="600" fill="currentColor" stroke="none">{text}</text>
  </svg>
}

/** The icon for an action on a kind of controller, or on the keyboard. View + Menu show as two icons. */
export function ActionIcon({ kind, action, swap = false, lit, decorative }: { kind: IconKind; action: PadAction; swap?: boolean; lit?: boolean; decorative?: boolean }) {
  if (kind === 'keyboard') {
    const key = KEYS[action]
    const name = decorative ? null : keyName(action)
    return key ? <KeyCap text={key} name={name} lit={lit} /> : <KeyCap text={ARROWS[action as 'up']} name={name} lit={lit} />
  }
  if (action === 'openConsole') return <span className="pad-pair"><ButtonIcon kind={kind} button="view" lit={lit} decorative={decorative} /><ButtonIcon kind={kind} button="menu" lit={lit} decorative={decorative} /></span>
  return <ButtonIcon kind={kind} button={actionButton(action, kind, swap)} lit={lit} decorative={decorative} />
}
