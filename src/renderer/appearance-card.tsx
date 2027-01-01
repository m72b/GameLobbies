// Settings → Appearance → Colors and background. Changes show at once and are saved after a short pause,
// because every save also restarts the countdown to the next scheduled scan.

import { useEffect, useRef, useState } from 'react'
import { Check, ImagePlus, RotateCcw, Trash2 } from 'lucide-react'
import { accentPresets, appearanceColors, DIM_RANGE, isDarkTheme, isHexColor } from '../shared/appearance'
import { defaultBackground } from '../shared/defaults'
import { t } from '../shared/i18n'
import type { AppBackground, Settings } from '../shared/types'
import { applyTheme, effectiveTheme, useWallpaperMissing } from './theme'
import './appearance-card.css'

const SAVE_DELAY = 600
const kinds = (): Array<[AppBackground['kind'], string]> => [['theme', t('settings.bgTheme')], ['solid', t('settings.bgSolid')], ['gradient', t('settings.bgGradient')], ['image', t('settings.bgWallpaper')]]
const directions = (): Array<[number, string]> => [[180, t('settings.dirTopToBottom')], [90, t('settings.dirLeftToRight')], [135, t('settings.dirCorner')], [45, t('settings.dirCornerUp')], [0, t('settings.dirBottomToTop')], [270, t('settings.dirRightToLeft')]]

type Draft = Pick<Settings, 'accentColor' | 'background'>

export function AppearanceCard({ settings, onSettings, say }: { settings: Settings; onSettings(next: Settings): void; say(text: string): void }) {
  const [draft, setDraft] = useState<Draft>({ accentColor: settings.accentColor, background: settings.background })
  const [busy, setBusy] = useState(false)
  const pending = useRef<Draft | null>(null)
  const timer = useRef<number | undefined>(undefined)
  const latest = useRef({ onSettings, say })
  latest.current = { onSettings, say }
  const missing = useWallpaperMissing()

  useEffect(() => { if (!pending.current) setDraft({ accentColor: settings.accentColor, background: settings.background }) }, [settings.accentColor, settings.background])

  const flush = async () => {
    window.clearTimeout(timer.current)
    const next = pending.current
    if (!next) return
    pending.current = null
    try { latest.current.onSettings(await window.lobby.settings.save(next)) }
    catch (error) { latest.current.say(error instanceof Error ? error.message : t('settings.saveFailed')); applyTheme(settings.theme, settings); setDraft({ accentColor: settings.accentColor, background: settings.background }) }
  }
  const flushRef = useRef(flush)
  flushRef.current = flush
  useEffect(() => () => { void flushRef.current() }, [])

  const change = (patch: Partial<Draft>) => {
    const next = { ...draft, ...patch }
    setDraft(next)
    pending.current = next
    applyTheme(settings.theme, { ...settings, ...next })
    window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => void flushRef.current(), SAVE_DELAY)
  }
  const background = (patch: Partial<AppBackground>) => change({ background: { ...draft.background, ...patch } })

  const wallpaper = async (work: () => Promise<Settings | null>) => {
    setBusy(true)
    try { await flush(); const next = await work(); if (next) { const waiting = pending.current; if (waiting) pending.current = { ...waiting, background: next.background }; setDraft({ accentColor: waiting?.accentColor ?? next.accentColor, background: next.background }); latest.current.onSettings(waiting ? { ...next, accentColor: waiting.accentColor } : next) } }
    catch (error) { say(error instanceof Error ? error.message : t('settings.imageFailed')) }
    finally { setBusy(false) }
  }
  const choose = () => wallpaper(() => window.lobby.appearance.chooseWallpaper())
  const pickKind = (kind: AppBackground['kind']) => { if (kind === 'image' && !draft.background.image) void choose(); else background({ kind }) }

  const theme = effectiveTheme(settings.theme)
  const shown = appearanceColors(theme, draft.accentColor, draft.background, draft.background.image ? 'x' : null)
  const own = isHexColor(draft.accentColor)
  const preset = accentPresets.some(item => item.color === draft.accentColor.toLowerCase())
  const { kind, color, color2, angle, image, dim } = draft.background

  return <div className="settings-card">
    <h3>{t('settings.colorsBackground')}</h3>
    <p className="muted-text">{t('settings.colorsStay')}</p>

    <h4 className="settings-subtitle" id="accent-title">{t('settings.accent')}</h4>
    <div className="accent-row" role="group" aria-labelledby="accent-title">
      <button type="button" className={'chip' + (own ? '' : ' active')} aria-pressed={!own} onClick={() => change({ accentColor: 'theme' })}>{t('settings.useThemeColor')}</button>
      {accentPresets.map(item => {
        const on = draft.accentColor.toLowerCase() === item.color
        return <button key={item.color} type="button" className="accent-swatch" aria-pressed={on} aria-label={item.name} title={item.name} style={{ background: item.color }} onClick={() => change({ accentColor: item.color })}>{on && <Check size={16} />}</button>
      })}
      <label className={'accent-custom' + (own && !preset ? ' active' : '')}><input type="color" value={own ? draft.accentColor : shown.accent} onChange={event => change({ accentColor: event.target.value })} /> {t('settings.custom')}</label>
    </div>
    {shown.accentAdjusted && <p className="setting-note" role="status">{t('settings.accentAdjusted', { color: shown.accent })}</p>}

    <h4 className="settings-subtitle" id="background-title">{t('settings.background')}</h4>
    <div className="chip-group" role="group" aria-labelledby="background-title">
      {kinds().map(([id, label]) => <button key={id} type="button" className={'chip' + (kind === id ? ' active' : '')} aria-pressed={kind === id} disabled={busy} onClick={() => pickKind(id)}>{label}</button>)}
    </div>
    {(kind === 'solid' || kind === 'gradient') && <div className="background-fields">
      <label className="setting-row">{kind === 'solid' ? t('settings.color') : t('settings.firstColor')}<input type="color" value={color} onChange={event => background({ color: event.target.value })} /></label>
      {kind === 'gradient' && <>
        <label className="setting-row">{t('settings.secondColor')}<input type="color" value={color2} onChange={event => background({ color2: event.target.value })} /></label>
        <label className="setting-row">{t('settings.direction')}<select value={angle} onChange={event => background({ angle: +event.target.value })}>
          {!directions().some(([value]) => value === angle) && <option value={angle}>{angle}°</option>}
          {directions().map(([value, label]) => <option key={value} value={value}>{label}</option>)}
        </select></label>
      </>}
      {shown.backgroundAdjusted && <p className="setting-note" role="status">{isDarkTheme(theme.text) ? t('settings.backgroundDarker') : t('settings.backgroundLighter')}</p>}
    </div>}
    {kind === 'image' && <div className="background-fields">
      {missing && <p className="setting-note" role="alert">{t('settings.wallpaperMissing')}</p>}
      <label className="setting-row"><span>{t('settings.darken')}<small className="setting-help">{t('settings.darkenHelp', { percent: DIM_RANGE.readable })}</small></span><span>{dim}%</span><input type="range" aria-label={t('settings.darkenWallpaper')} min={DIM_RANGE.min} max={DIM_RANGE.max} value={dim} onChange={event => background({ dim: +event.target.value })} /></label>
    </div>}
    <div className="settings-actions">
      {(kind === 'image' || image) && <>
        <button type="button" className="secondary-button" disabled={busy} onClick={() => void choose()}><ImagePlus size={16} /> {busy ? t('settings.working') : t('settings.chooseImage')}</button>
        {image && <button type="button" className="secondary-button" disabled={busy} onClick={() => void wallpaper(() => window.lobby.appearance.removeWallpaper())}><Trash2 size={16} /> {t('settings.removeWallpaper')}</button>}
      </>}
      <button type="button" className="secondary-button" disabled={busy || (!own && kind === 'theme')} onClick={() => change({ accentColor: 'theme', background: { ...defaultBackground, image } })}><RotateCcw size={16} /> {t('common.reset')}</button>
    </div>
  </div>
}
