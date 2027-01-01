import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect, useState } from 'react'

export interface WindowFrame {
  minimize(): Promise<void>
  toggleMaximize(): Promise<void>
  close(): Promise<void>
  isMaximized(): Promise<boolean>
  onResized(handler: () => void): Promise<() => void>
}

/** The real window, or nothing outside the app. */
export const desktopFrame: WindowFrame | undefined = isTauri() ? getCurrentWindow() : undefined

const report = (e: unknown) => console.error('The window did not respond', e)

const Icon = ({ d }: { d: string }) => (
  <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true" fill="none" stroke="currentColor"><path d={d} /></svg>
)

export function WindowButtons({ frame }: { frame: WindowFrame }) {
  const [maximized, setMaximized] = useState(false)

  useEffect(() => {
    let live = true
    let off: (() => void) | undefined
    const check = () => { frame.isMaximized().then((m) => { if (live) setMaximized(m) }, report) }
    check()
    frame.onResized(check).then((stop) => { if (live) off = stop; else stop() }, report)
    return () => { live = false; off?.() }
  }, [frame])

  return (
    <div className="window-buttons">
      <button type="button" aria-label="Minimize" onClick={() => void frame.minimize().catch(report)}><Icon d="M0 5.5h10" /></button>
      <button type="button" aria-label={maximized ? 'Restore' : 'Maximize'} onClick={() => void frame.toggleMaximize().catch(report)}>
        <Icon d={maximized ? 'M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2' : 'M.5.5h9v9h-9z'} />
      </button>
      <button type="button" className="close" aria-label="Close" onClick={() => void frame.close().catch(report)}><Icon d="M0 0l10 10M10 0L0 10" /></button>
    </div>
  )
}
