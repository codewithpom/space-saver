import { useState } from 'react'
import type { Api } from '../contracts'
import { HiddenFolders } from './HiddenFolders'
import { SafeCleanups } from './SafeCleanups'
import { PanelHeader, messageOf, useLoad } from './shared'

export interface ConnectClaudeProps {
  api: Api
  onClose: () => void
}

export function ConnectClaude({ api, onClose }: ConnectClaudeProps) {
  const command = useLoad(() => api.connectClaude(), [api])
  const apps = useLoad(() => api.claudeApps(), [api])
  const [adding, setAdding] = useState(false)
  const [added, setAdded] = useState(false)
  const [desktopError, setDesktopError] = useState<string | null>(null)
  const [connecting, setConnecting] = useState(false)
  const [connected, setConnected] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [copy, setCopy] = useState<'done' | 'failed' | null>(null)

  const copyConfig = async (config: string) => {
    try {
      await navigator.clipboard.writeText(config)
      setCopy('done')
    } catch {
      setCopy('failed')
    }
  }

  const connect = async () => {
    setConnecting(true)
    setError(null)
    try {
      await api.confirmConnectClaude()
      setConnected(true)
    } catch (e) {
      setError(messageOf(e))
    } finally {
      setConnecting(false)
    }
  }

  const addToDesktop = async () => {
    setAdding(true)
    setDesktopError(null)
    try {
      await api.connectClaudeDesktop()
      setAdded(true)
    } catch (e) {
      setDesktopError(messageOf(e))
    } finally {
      setAdding(false)
    }
  }

  const code = apps.data?.code
  const desktop = apps.data?.desktop
  const codeDone = connected || code?.connected === true
  const desktopDone = added || desktop?.connected === true
  const state = (app: { found: boolean } | undefined, done: boolean) =>
    !app ? 'Checking…' : done ? 'Connected' : app.found ? 'Not connected' : 'Not installed'

  return (
    <section className="panel connect" aria-label="Connect Claude">
      <PanelHeader title="Connect Claude" back={{ label: 'Back to findings', onClick: onClose }} />
      <p>Claude can see what is using the disk and suggest cleanups. It can never approve a removal. You approve in this app.</p>
      <p className="muted">
        The file and folder names that Claude asks for go to Claude and its provider. Nothing else leaves this computer. You can list folders to hide from Claude.
      </p>
      {apps.failed && <p role="alert" className="alert">{messageOf(apps.error)}</p>}

      <div className="setting">
        <h3>Claude Code</h3>
        <p className={codeDone ? 'connected' : 'muted'}>{`Claude Code: ${state(code, codeDone)}`}</p>
        {!codeDone && code?.found !== false && (
          <button type="button" className="filled" disabled={connecting} onClick={() => void connect()}>
            {connecting ? 'Connecting…' : 'Connect Claude Code'}
          </button>
        )}
        {connected && <p role="status" className="muted">Claude Code can now use space-saver.</p>}
        {error && <p role="alert" className="alert">{error}</p>}
        {!codeDone && (
          <>
            <p className="muted">Or run this yourself:</p>
            {command.data ? <code className="command">{command.data.command}</code> : <p className="muted">Loading the command…</p>}
          </>
        )}
      </div>

      <div className="setting">
        <h3>Claude desktop app</h3>
        <p className={desktopDone ? 'connected' : 'muted'}>{`Claude desktop app: ${state(desktop, desktopDone)}`}</p>
        {!desktopDone && desktop?.found !== false && (
          <button type="button" className="filled" disabled={adding} onClick={() => void addToDesktop()}>
            {adding ? 'Connecting…' : 'Connect Claude desktop app'}
          </button>
        )}
        {added && <p role="status" className="muted">Added. Restart Claude to use it.</p>}
        {desktopError && <p role="alert" className="alert">{desktopError}</p>}
      </div>

      {command.failed && <p role="alert" className="alert">{messageOf(command.error)}</p>}
      {command.data && (
        <button type="button" onClick={() => void copyConfig(command.data!.config)}>Copy config for other apps</button>
      )}
      {copy === 'done' && <p role="status" className="muted">Copied.</p>}
      {copy === 'failed' && command.data && (
        <>
          <p role="alert" className="alert">Could not copy. Select the text below instead.</p>
          <code className="command">{command.data.config}</code>
        </>
      )}
      <SafeCleanups api={api} note="Claude may run these without asking." />
      <HiddenFolders api={api} />
    </section>
  )
}
