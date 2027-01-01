import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import type { Api, ItemRow } from '../contracts'
import { baseName, size } from '../format'
import { messageOf } from '../panels/shared'

const DELAY = 120

export function Search({ api, onPick }: { api: Api; onPick: (row: ItemRow) => void }) {
  const [text, setText] = useState('')
  const [rows, setRows] = useState<ItemRow[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [active, setActive] = useState(0)
  const input = useRef<HTMLInputElement>(null)

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'f') {
        e.preventDefault()
        input.current?.focus()
        input.current?.select()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  useEffect(() => {
    setRows(null)
    setError(null)
    setActive(0)
    if (!text.trim()) return
    let live = true
    const timer = setTimeout(() => {
      api.search(text.trim()).then(
        (found) => { if (live) setRows(found) },
        (e: unknown) => { if (live) setError(messageOf(e)) },
      )
    }, DELAY)
    return () => { live = false; clearTimeout(timer) }
  }, [api, text])

  const pick = (row: ItemRow) => {
    setText('')
    input.current?.blur()
    onPick(row)
  }

  const onKeyDown = (e: KeyboardEvent) => {
    const count = rows?.length ?? 0
    if (e.key === 'Escape') setText('')
    else if (e.key === 'ArrowDown' && count) setActive((a) => (a + 1) % count)
    else if (e.key === 'ArrowUp' && count) setActive((a) => (a + count - 1) % count)
    else if (e.key === 'Enter' && rows?.[active]) pick(rows[active])
    else return
    e.preventDefault()
  }

  const open = text.trim() !== '' && (rows !== null || error !== null)

  return (
    <div className="search">
      <input
        ref={input}
        type="search"
        role="searchbox"
        aria-label="Search files and folders"
        aria-controls="search-results"
        aria-activedescendant={open && rows?.length ? `search-result-${active}` : undefined}
        placeholder="Search (Ctrl+F)"
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={onKeyDown}
      />
      {open && (
        <div className="menu glass">
          {error && <p role="alert">{error}</p>}
          {rows?.length === 0 && <p role="status">Nothing found.</p>}
          {rows !== null && rows.length > 0 && (
            <ul id="search-results" role="listbox" aria-label="Search results">
              {rows.map((row, i) => (
                <li
                  key={row.path}
                  id={`search-result-${i}`}
                  role="option"
                  aria-selected={i === active}
                  title={row.path}
                  onMouseEnter={() => setActive(i)}
                  // Keeps focus in the box, so the list does not close under the pointer.
                  onMouseDown={(e) => e.preventDefault()}
                  onClick={() => pick(row)}
                >
                  <span className="name">{baseName(row.path)}</span>
                  <span>{size(row.allocated)}</span>
                  <span className="where">{row.path}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  )
}
