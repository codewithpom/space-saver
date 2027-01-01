import { useState, type FormEvent } from 'react'
import type { Api } from '../contracts'
import { cutMiddle, messageOf, useLoad } from './shared'

export function HiddenFolders({ api }: { api: Api }) {
  const settings = useLoad(() => api.settings(), [api])
  const [saved, setSaved] = useState<string[] | null>(null)
  const [text, setText] = useState('')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const folders = saved ?? settings.data?.hidden_from_ai ?? []
  // Saving replaces the whole list, so it must be known first.
  const ready = settings.data !== undefined && !saving

  const save = async (next: string[]) => {
    setSaving(true)
    setError(null)
    try {
      await api.setHiddenFromAi(next)
      setSaved(next)
      return true
    } catch (e) {
      setError(messageOf(e))
      return false
    } finally {
      setSaving(false)
    }
  }

  const hide = async (e: FormEvent) => {
    e.preventDefault()
    const folder = text.trim()
    if (!folder || !ready) return
    if (await save([...folders.filter((f) => f !== folder), folder])) setText('')
  }

  return (
    <div className="setting">
      <h3>Hidden from Claude</h3>
      <p className="muted">Claude is answered as if these folders did not exist. You still see them.</p>
      {settings.failed && <p role="alert" className="alert">{messageOf(settings.error)}</p>}
      {folders.length > 0 && (
        <ul className="panel-list">
          {folders.map((folder) => (
            <li key={folder}>
              <span title={folder}>{cutMiddle(folder)}</span>
              <button type="button" aria-label={`Stop hiding ${folder}`} disabled={!ready} onClick={() => void save(folders.filter((f) => f !== folder))}>
                Stop hiding
              </button>
            </li>
          ))}
        </ul>
      )}
      <form className="actions-col" onSubmit={(e) => void hide(e)}>
        <input type="text" aria-label="Folder to hide from Claude" placeholder={'D:\\taxes'} value={text} onChange={(e) => setText(e.target.value)} />
        <button type="submit" disabled={!ready || !text.trim()}>Hide folder</button>
      </form>
      {error && <p role="alert" className="alert">{error}</p>}
    </div>
  )
}
