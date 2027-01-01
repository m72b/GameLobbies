// Settings → Appearance → Controller: which button icons to show, and a test area that shows what each
// connected controller does. Controllers act on nothing else in the app yet.

import { useCallback, useEffect, useRef, useState } from 'react'
import { type PadAction, type PadKind } from '../shared/gamepad'
import { t, type TextKey } from '../shared/i18n'
import type { ControllerButtons, Settings } from '../shared/types'
import { ActionIcon, StickIcon } from './button-icons'
import { useGamepad, type PadInfo } from './use-gamepad'
import './controller-card.css'

const ACTIONS: PadAction[] = ['up', 'down', 'left', 'right', 'select', 'back', 'favorite', 'search', 'prevTab', 'nextTab', 'prevLetter', 'nextLetter', 'options', 'openConsole']
const RECENT = 6
const LAYOUT: Record<PadKind, string> = { xbox: 'Xbox', playstation: 'PlayStation', nintendo: 'Nintendo' }

interface Live { held: PadAction[]; stick: { x: number; y: number }; waiting: boolean; kind: PadKind }
interface Recent { id: number; action: PadAction; pad: string; kind: PadKind }

const actionLabel = (action: PadAction) => t(('controller.action.' + action) as TextKey)

export function ControllerCard({ settings, onSave, say }: { settings: Settings; onSave(patch: Partial<Settings>): void; say(text: string): void }) {
  const [live, setLive] = useState<Record<number, Live>>({})
  const [recent, setRecent] = useState<Recent[]>([])
  const [full, setFull] = useState(false)
  const fullRef = useRef(false)
  const keys = useRef<Record<number, string>>({})
  const counter = useRef(0)
  const latest = useRef({ say })
  latest.current = { say }

  const setFullscreen = useCallback(async (on: boolean) => {
    try {
      await window.lobby.window.setFullscreen(on)
      fullRef.current = on
      setFull(on)
    } catch (error) {
      latest.current.say(error instanceof Error ? error.message : t('controller.fullScreenFailed'))
    }
  }, [])

  const { pads } = useGamepad({
    swap: settings.controllerSwapConfirm,
    kind: settings.controllerButtons === 'auto' ? null : settings.controllerButtons,
    onAction: (action, pad) => {
      setRecent(list => [{ id: ++counter.current, action, pad: pad.name, kind: pad.kind }, ...list].slice(0, RECENT))
      if (action === 'back' && fullRef.current) void setFullscreen(false)
    },
    onFrame: (pad, frame) => {
      const key = frame.held.join() + '|' + frame.waiting + '|' + frame.kind + '|' + Math.round(frame.stick.x * 20) + ',' + Math.round(frame.stick.y * 20)
      if (keys.current[pad.index] === key) return
      keys.current[pad.index] = key
      setLive(all => ({ ...all, [pad.index]: { held: frame.held, stick: frame.stick, waiting: frame.waiting, kind: frame.kind } }))
    },
    onDisconnect: pad => {
      delete keys.current[pad.index]
      setLive(all => { const { [pad.index]: _gone, ...rest } = all; return rest })
      latest.current.say(t('controller.disconnected', { name: pad.name }))
    }
  })

  // While the window is full screen, Esc only leaves full screen; nothing else in the app sees it.
  useEffect(() => {
    if (!full) return
    const key = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      event.stopImmediatePropagation()
      void setFullscreen(false)
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  }, [full, setFullscreen])

  // Leaving Settings while full screen must not leave the window full screen.
  useEffect(() => () => { if (fullRef.current) void window.lobby.window.setFullscreen(false).catch(() => undefined) }, [])

  const override: PadKind | null = settings.controllerButtons === 'auto' ? null : settings.controllerButtons

  return <div className="settings-card controller-card">
    <h3>{t('controller.title')}</h3>
    <p className="setting-note" role="note">{t('controller.onlyTest')}</p>
    <label className="setting-row"><span><b>{t('controller.buttonIcons')}</b><small className="setting-help">{t('controller.buttonIconsHelp')}</small></span>
      <select value={settings.controllerButtons} aria-label={t('controller.buttonIcons')} onChange={event => onSave({ controllerButtons: event.target.value as ControllerButtons })}>
        <option value="auto">{t('controller.iconsAuto')}</option><option value="xbox">Xbox</option><option value="playstation">PlayStation</option><option value="nintendo">Nintendo</option>
      </select>
    </label>
    <div className="toggle-row"><div><b>{t('controller.swap')}</b><small>{t('controller.swapHelp')}</small></div><input type="checkbox" aria-label={t('controller.swap')} checked={settings.controllerSwapConfirm} onChange={event => onSave({ controllerSwapConfirm: event.target.checked })} /></div>

    <h4 className="settings-subtitle">{t('controller.testTitle')}</h4>
    <p className="muted-text">{t('controller.testHelp')}</p>
    {pads.length === 0 && <p className="setting-note" role="status">{t('controller.none')}</p>}
    {pads.map(pad => <PadTest key={pad.index} pad={pad} live={live[pad.index]} swap={settings.controllerSwapConfirm} override={override} />)}
    {pads.some(pad => pad.supported) && <div className="controller-recent">
      <b>{t('controller.recent')}</b>
      {recent.length === 0 ? <p className="muted-text">{t('controller.recentNone')}</p>
        : <ul>{recent.map(item => <li key={item.id}><ActionIcon kind={override ?? item.kind} action={item.action} swap={settings.controllerSwapConfirm} decorative /><span>{actionLabel(item.action)}</span>{pads.length > 1 && <small>{item.pad}</small>}</li>)}</ul>}
    </div>}

    <div className="settings-actions">
      <button type="button" className="secondary-button" aria-pressed={full} onClick={() => void setFullscreen(!full)}>{full ? t('controller.leaveFullScreen') : t('controller.tryFullScreen')}</button>
    </div>
    <p className="muted-text">{t('controller.fullScreenHelp')}</p>
  </div>
}

function PadTest({ pad, live, swap, override }: { pad: PadInfo; live: Live | undefined; swap: boolean; override: PadKind | null }) {
  const kind = live?.kind ?? override ?? pad.kind
  const x = live?.stick.x ?? 0
  const y = live?.stick.y ?? 0
  return <div className="controller-pad">
    <div className="controller-pad-head">
      <b>{pad.name}</b>
      <span className="muted-text">{t('controller.layout', { kind: LAYOUT[pad.kind] })} · {pad.supported ? t('controller.supported') : t('controller.unsupported')}</span>
      <small className="muted-text controller-id" dir="ltr">{pad.id}</small>
    </div>
    {pad.supported && <>
      {live?.waiting !== false && <p className="setting-note" role="status">{t('controller.letGo')}</p>}
      <div className="controller-actions">
        {ACTIONS.map(action => {
          const lit = !!live?.held.includes(action)
          return <div key={action} className={'controller-action' + (lit ? ' lit' : '')} data-lit={lit}>
            <ActionIcon kind={kind} action={action} swap={swap} lit={lit} />
            <span>{actionLabel(action)}</span>
          </div>
        })}
      </div>
      <div className="controller-stick">
        <StickIcon decorative />
        <span className="controller-stick-box" aria-hidden="true"><i style={{ transform: 'translate(' + x * 22 + 'px, ' + y * 22 + 'px)' }} /></span>
        <span>{t('controller.button.stick')}</span>
      </div>
    </>}
  </div>
}
