import { useState } from 'react'
import type { Api } from '../contracts'
import { messageOf, useLoad } from './shared'

/** The Safe recipes, each with a switch. A choice that cannot be saved goes back. */
export function SafeCleanups({ api, note }: { api: Api; note: string }) {
  const settings = useLoad(() => api.settings(), [api])
  const [chosen, setChosen] = useState<string[] | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const off = chosen ?? settings.data?.disabled_recipes ?? []

  const toggle = async (id: string) => {
    const next = off.includes(id) ? off.filter((x) => x !== id) : [...off, id]
    setChosen(next)
    setSaving(true)
    setError(null)
    try {
      await api.setDisabledRecipes(next)
    } catch (e) {
      setChosen(off)
      setError(messageOf(e))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="setting">
      <h3>Safe cleanups</h3>
      <p className="muted">{note}</p>
      {settings.failed && <p role="alert" className="alert">{messageOf(settings.error)}</p>}
      {settings.data?.safe_recipes.map((r) => (
        <label key={r.id} className="check">
          <input type="checkbox" checked={!off.includes(r.id)} disabled={saving} onChange={() => void toggle(r.id)} />
          <span>
            {r.name}
            <small>{r.summary}</small>
          </span>
        </label>
      ))}
      {error && <p role="alert" className="alert">{error}</p>}
    </div>
  )
}
