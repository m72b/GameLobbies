// App entry. Fonts are bundled (SIL Open Font License), never loaded from the network.
// `/freeze-prototype.js` runs first (index.html); if it did not, only a console warning is logged.

import './lobby-api'
import React from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { applyLanguage, rememberedLanguage } from './language'
import '@fontsource/quantico/400.css'
import '@fontsource/quantico/700.css'
import './styles.css'
import './rtl.css'

if (!Object.isFrozen(Object.prototype)) console.warn('GameLobbies: Object.prototype is not frozen; /freeze-prototype.js did not run.')

window.addEventListener('keydown', event => {
  const typing = event.target instanceof Element && event.target.closest('input, textarea')
  if (event.ctrlKey && !event.altKey && event.code === 'KeyA' && !typing) event.preventDefault()
})

void applyLanguage(rememberedLanguage()).catch(() => undefined).then(() => createRoot(document.getElementById('root')!).render(<React.StrictMode><App/></React.StrictMode>))
