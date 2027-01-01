import { isTauri } from '@tauri-apps/api/core'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app'
import { applyAppearance, loadAppearance } from './app/appearance'
import { tauriApi } from './app/tauriApi'
import { fakeApi } from './fakeApi'
import './tokens.css'

// Before React renders, so that the default look never flashes by.
applyAppearance(loadAppearance())

const container = document.getElementById('root')
if (container) {
  // Outside the app, such as in a plain browser, sample data stands in.
  const api = isTauri() ? tauriApi() : fakeApi()
  createRoot(container).render(
    <StrictMode>
      <App api={api} />
    </StrictMode>,
  )
}
