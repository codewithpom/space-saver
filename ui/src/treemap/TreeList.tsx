import { useEffect, useState, type KeyboardEvent } from 'react'
import type { ItemRow } from '../contracts'
import { baseName, day, size } from '../format'
import { whenShown } from '../visibility'
import { errorText } from './errors'
import type { TreemapProps } from './Treemap'

const PAGE = 100

type Folder = { rows: ItemRow[] } | { error: string }

export function TreeList({ api, root, selected, highlighted, onOpen, onUp, onToggle }: TreemapProps) {
  const [folders, setFolders] = useState<ReadonlyMap<string, Folder>>(new Map())
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set())
  const [limits, setLimits] = useState<ReadonlyMap<string, number>>(new Map())
  const [focus, setFocus] = useState<string | null>(null)
  const [version, setVersion] = useState(0)

  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined
    const later = whenShown(() => setVersion((v) => v + 1))
    const off = api.onEvent((event) => {
      if (event.type !== 'disk_changed' && event.type !== 'item_removed' && event.type !== 'scan_finished') return
      timer ??= setTimeout(() => { timer = undefined; later.run() }, 250)
    })
    return () => {
      off()
      later.stop()
      clearTimeout(timer)
    }
  }, [api])

  useEffect(() => {
    let current = true
    for (const path of [root, ...expanded]) {
      const store = (folder: Folder) => {
        if (current) setFolders((all) => new Map(all).set(path, folder))
      }
      api.children(path).then(
        (rows) => store({ rows: [...rows].sort((a, b) => b.allocated - a.allocated) }),
        (reason: unknown) => store({ error: errorText(reason) }),
      )
    }
    return () => { current = false }
  }, [api, root, expanded, version])

  const setOpen = (path: string, open: boolean) =>
    setExpanded((all) => {
      const next = new Set(all)
      if (open) next.add(path)
      else next.delete(path)
      return next
    })

  const keyDown = (e: KeyboardEvent<HTMLLIElement>, row: ItemRow) => {
    // Keys on the buttons and checkbox inside an item keep their usual meaning.
    if (e.target !== e.currentTarget || e.ctrlKey || e.altKey || e.metaKey) return
    const item = e.currentTarget
    const items = Array.from(item.closest('[role="tree"]')?.querySelectorAll<HTMLElement>('[role="treeitem"]') ?? [])
    const index = items.indexOf(item)
    const canExpand = row.is_dir && !row.is_link
    if (e.key === 'ArrowDown') items[index + 1]?.focus()
    else if (e.key === 'ArrowUp') items[index - 1]?.focus()
    else if (e.key === 'Home') items[0]?.focus()
    else if (e.key === 'End') items[items.length - 1]?.focus()
    else if (e.key === 'ArrowRight') {
      if (canExpand && !expanded.has(row.path)) setOpen(row.path, true)
      else item.querySelector<HTMLElement>('[role="treeitem"]')?.focus()
    } else if (e.key === 'ArrowLeft') {
      if (expanded.has(row.path)) setOpen(row.path, false)
      else item.parentElement?.closest<HTMLElement>('[role="treeitem"]')?.focus()
    } else if (e.key === 'Enter') {
      if (row.is_dir) onOpen(row.path)
    } else if (e.key === ' ') onToggle(row.path)
    else if (e.key === 'Backspace') onUp()
    else return
    e.preventDefault()
    e.stopPropagation()
  }

  // The focused row can vanish after a cleanup; the first row then takes its place in the tab order.
  const focusShown = [root, ...expanded].some((path) => {
    const folder = folders.get(path)
    return folder && 'rows' in folder && folder.rows.some((row) => row.path === focus)
  })

  const group = (path: string, level: number) => {
    const folder = folders.get(path)
    if (!folder) return <li role="none" className="treemap-note">Loading…</li>
    if ('error' in folder) return <li role="none" className="treemap-note">{folder.error}</li>
    if (!folder.rows.length) return <li role="none" className="treemap-note">Nothing in this folder.</li>
    const limit = limits.get(path) ?? PAGE
    const shown = folder.rows.slice(0, limit)
    // One item in the whole tree is in the tab order.
    const tabStop = focusShown ? focus : level === 1 ? shown[0]?.path : null
    return (
      <>
        {shown.map((row) => {
          const name = baseName(row.path)
          const canExpand = row.is_dir && !row.is_link
          const open = canExpand && expanded.has(row.path)
          const changed = row.last_changed === null ? '' : `last changed ${day(row.last_changed)}`
          return (
            <li
              key={row.path}
              role="treeitem"
              aria-label={[name, size(row.allocated), row.is_dir ? 'folder' : 'file', changed].filter(Boolean).join(', ')}
              aria-level={level}
              aria-expanded={canExpand ? open : undefined}
              aria-selected={selected.has(row.path)}
              tabIndex={tabStop === row.path ? 0 : -1}
              onFocus={(e) => { if (e.target === e.currentTarget) setFocus(row.path) }}
              onKeyDown={(e) => keyDown(e, row)}
            >
              <div className={highlighted.has(row.path) ? 'treemap-row treemap-highlighted' : 'treemap-row'}>
                {canExpand ? (
                  <button type="button" className="treemap-twist" aria-label={`${open ? 'Collapse' : 'Expand'} ${name}`} onClick={() => setOpen(row.path, !open)}>
                    {open ? '▾' : '▸'}
                  </button>
                ) : <span className="treemap-twist" />}
                <input type="checkbox" aria-label={`Select ${name}`} checked={selected.has(row.path)} onChange={() => onToggle(row.path)} />
                <span className="treemap-name">{name}</span>
                <span className="treemap-meta">{changed}</span>
                <span>{size(row.allocated)}</span>
                {row.is_dir && (
                  <button type="button" aria-label={`Open ${name}`} onClick={() => onOpen(row.path)}>Open</button>
                )}
              </div>
              {open && <ul role="group">{group(row.path, level + 1)}</ul>}
            </li>
          )
        })}
        {folder.rows.length > limit && (
          <li role="none">
            <button type="button" onClick={() => setLimits((all) => new Map(all).set(path, limit + PAGE))}>
              Show more ({folder.rows.length - limit} left)
            </button>
          </li>
        )}
      </>
    )
  }

  return (
    <ul role="tree" className="treemap-list" aria-label={`Contents of ${root}`} aria-multiselectable="true">
      {group(root, 1)}
    </ul>
  )
}
