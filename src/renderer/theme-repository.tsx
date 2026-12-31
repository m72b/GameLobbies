// Theme repository card: browse the themes an index lists and apply one. Everything shown comes from
// validated colour tokens; an index never supplies markup or styles.

import { useRef, useState } from 'react'
import { Check, RotateCcw, Search } from 'lucide-react'
import type { Settings, ThemeRepo } from '../shared/types'
import { defaultThemeIndexUrl, indexUrlOrDefault, indexUrlToSend, isApplied, swatchColors } from '../shared/theme-repo'
import './theme-repository.css'

const URL_KEY = 'gameLobby.themeIndexUrl'

function savedUrl(): string {
  try { return indexUrlOrDefault(window.localStorage.getItem(URL_KEY)) } catch { return defaultThemeIndexUrl }
}

type State = { kind: 'idle' } | { kind: 'loading' } | { kind: 'ready'; repo: ThemeRepo } | { kind: 'error'; message: string }

export function ThemeRepository({ settings, onSettings, say }: { settings: Settings; onSettings(next: Settings): void; say(text: string): void }) {
  const [url, setUrl] = useState(savedUrl)
  const [state, setState] = useState<State>({ kind: 'idle' })
  const [applying, setApplying] = useState<string | null>(null)
  const request = useRef(0)

  const browse = async () => {
    const mine = ++request.current
    setState({ kind: 'loading' })
    try {
      const repo = await window.lobby.theme.repoList(indexUrlToSend(url))
      if (mine !== request.current) return
      try { window.localStorage.setItem(URL_KEY, indexUrlToSend(url) ?? '') } catch { /* the address is just not remembered */ }
      setState({ kind: 'ready', repo })
    } catch (error) {
      if (mine === request.current) setState({ kind: 'error', message: error instanceof Error ? error.message : String(error) })
    }
  }
  const apply = async (file: string, name: string) => {
    setApplying(file)
    try {
      onSettings(await window.lobby.theme.repoApply(indexUrlToSend(url), file))
      say('Applied the theme ' + name)
    } catch (error) { say(error instanceof Error ? error.message : 'The theme could not be applied') }
    finally { setApplying(null) }
  }
  const loading = state.kind === 'loading'

  return <div className="settings-card theme-repo" id="settings-theme-repository">
    <h3>Theme repository</h3>
    <p>Browse ready-made themes from an index on the web and apply one. Themes only set colours, corners, spacing and the font. Nothing is run.</p>
    <label className="field-label">Index address
      <input value={url} onChange={event => setUrl(event.target.value)} placeholder={defaultThemeIndexUrl} spellCheck={false} aria-label="Theme index address" />
    </label>
    <div className="settings-actions">
      <button className="primary-button" disabled={loading} onClick={() => void browse()}><Search size={16} />{loading ? 'Loading…' : state.kind === 'ready' ? 'Reload themes' : 'Browse themes'}</button>
      <button className="secondary-button" disabled={loading || url === defaultThemeIndexUrl} onClick={() => setUrl(defaultThemeIndexUrl)}><RotateCcw size={16} /> Use the default index</button>
    </div>
    {state.kind === 'loading' && <div className="empty-inline" role="status">Loading themes…</div>}
    {state.kind === 'error' && <div className="form-error" role="alert">{state.message}</div>}
    {state.kind === 'ready' && state.repo.themes.length === 0 && <div className="empty-inline" role="status">This index lists no themes.</div>}
    {state.kind === 'ready' && state.repo.themes.length > 0 && <div className="theme-grid">
      {state.repo.themes.map(item => {
        const applied = isApplied(settings.themeUrl, item.file)
        return <div className="theme-card" key={item.file}>
          <div className="theme-swatches" aria-hidden="true">{swatchColors(item.theme).map((color, index) => <span key={index} style={{ background: color }} />)}</div>
          <div className="theme-meta">
            <b>{item.name}</b>
            {item.author && <small>by {item.author}</small>}
          </div>
          {item.description && <p>{item.description}</p>}
          {item.error
            ? <div className="theme-error" role="note">Not available: {item.error}</div>
            : <button className={applied ? 'secondary-button' : 'primary-button'} disabled={applied || applying !== null} aria-label={(applied ? 'Applied: ' : 'Apply ') + item.name} onClick={() => void apply(item.file, item.name)}>{applied ? <><Check size={16} /> Applied</> : applying === item.file ? 'Applying…' : 'Apply'}</button>}
        </div>
      })}
    </div>}
  </div>
}
