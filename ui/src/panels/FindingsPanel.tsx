import { useEffect, useState } from 'react'
import type { Api, Finding } from '../contracts'
import { baseName, count, size } from '../format'
import { isInside } from '../app/paths'
import { whenShown } from '../visibility'
import { useCleaner } from './cleaner'
import { familyOf } from './families'
import { ReportView, messageOf, useLoad } from './shared'

export interface FindingsPanelProps {
  api: Api
  onHighlight: (paths: string[]) => void
  onOpenCart: () => void
}

export function FindingsPanel({ api, onHighlight, onOpenCart }: FindingsPanelProps) {
  const overview = useLoad(() => api.overview(), [api])
  const findings = useLoad(() => api.findings(), [api])
  const cart = useLoad(() => api.cart(), [api])
  const largest = useLoad(async () => {
    try {
      const o = await api.overview()
      const first = o.drives[0]
      if (!first) return []
      const rows = await api.children(`${first.drive}\\`)
      return [...rows].sort((a, b) => b.allocated - a.allocated).slice(0, 5)
    } catch {
      return []
    }
  }, [api])
  const [claudeWhat, setClaudeWhat] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [active, setActive] = useState<string[]>([])
  const cleaner = useCleaner(api)
  const [notice, setNotice] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const { reload: reloadOverview } = overview
  const { reload: reloadFindings } = findings
  const { reload: reloadCart } = cart

  useEffect(() => {
    const reload = () => {
      reloadOverview()
      reloadFindings()
    }
    const later = whenShown(reload)
    const off = api.onEvent((event) => {
      if (event.type === 'claude_active') setClaudeWhat(event.what)
      else if (event.type === 'cart_changed') reloadCart()
      else if (event.type === 'cleanup_progress') setActive(event.progress?.active ?? [])
      else if (event.type === 'disk_changed') later.run()
      else if (event.type === 'scan_finished' || event.type === 'item_removed') reload()
    })
    return () => {
      off()
      later.stop()
    }
  }, [api, reloadOverview, reloadFindings, reloadCart])

  useEffect(() => {
    if (!cleaner.finished) return
    reloadOverview()
    reloadFindings()
  }, [cleaner.finished, reloadOverview, reloadFindings])

  const list = (findings.data ?? [])
    .filter((f) => f.tier !== 'protected')
    .sort((a, b) => b.allocated - a.allocated)
  const waiting = (cart.data ?? []).filter((c) => c.state === 'waiting').length
  const total = overview.data?.reclaimable ?? 0

  const safe = list.filter((f) => f.tier === 'safe')
  const safeBytes = safe.reduce((sum, f) => sum + f.allocated, 0)
  const shares = new Map<string, { name: string; bytes: number; paths: string[] }>()
  for (const f of list) {
    const family = familyOf(f.recipe_id)
    const share = shares.get(family.id) ?? { name: family.name, bytes: 0, paths: [] }
    share.bytes += f.allocated
    share.paths.push(...f.items.map((i) => i.path))
    shares.set(family.id, share)
  }
  const cleaningNames = list.filter((f) => cleaner.running.includes(f.recipe_id)).map((f) => f.name)

  const start = (text: string) => {
    setBusy(text)
    setError(null)
    setNotice(null)
    cleaner.clear()
  }

  const clean = (ids: string[]) => {
    setError(null)
    setNotice(null)
    cleaner.clean(ids)
  }

  const addToCart = async (f: Finding) => {
    start(`Adding ${f.name} to cart…`)
    try {
      const refused = await api.addToCart(f.items.map((i) => ({ path: i.path, reason: f.summary })))
      reloadCart()
      if (refused.length > 0) setError(refused.map((r) => `${baseName(r.path)}: ${r.reason}`).join('. '))
      setNotice(`Added ${count(Math.max(0, f.items.length - refused.length), 'item')} to cart.`)
    } catch (e) {
      setError(messageOf(e))
    } finally {
      setBusy(null)
    }
  }

  return (
    <section className="panel findings" aria-label="Findings">
      <div className="total-block">
        <p className="total">{size(total)}</p>
        <p className="muted">can be freed</p>
        {shares.size > 0 && (
          <div className="shares" role="group" aria-label="Freeable space by tool">
            {[...shares].map(([id, share]) => (
              <button
                key={id}
                type="button"
                className={`share family-${id}`}
                style={{ flexGrow: share.bytes }}
                aria-label={`${share.name}: ${size(share.bytes)}`}
                title={`${share.name}: ${size(share.bytes)}`}
                onMouseEnter={() => onHighlight(share.paths)}
                onMouseLeave={() => onHighlight([])}
                onFocus={() => onHighlight(share.paths)}
                onBlur={() => onHighlight([])}
              />
            ))}
          </div>
        )}
      </div>

      {safe.length >= 2 && (
        <button type="button" className="primary" disabled={safe.every((f) => cleaner.running.includes(f.recipe_id) || cleaner.queued.includes(f.recipe_id))} onClick={() => clean(safe.map((f) => f.recipe_id))}>
          {`Clean ${safe.length} safe caches · ${size(safeBytes)}`}
        </button>
      )}

      {claudeWhat && <p role="status" className="claude-line">{`Claude is looking at ${claudeWhat}`}</p>}
      {findings.failed && <p role="alert" className="alert">{messageOf(findings.error)}</p>}
      {findings.data && list.length === 0 && <p className="empty">Nothing worth cleaning.</p>}
      {list.length === 0 && (largest.data ?? []).length > 0 && (
        <ul className="panel-list" aria-label="Largest folders">
          {(largest.data ?? []).map((row) => (
            <li key={row.path} title={row.path}>
              <div className="row">
                <span className="strong">{baseName(row.path)}</span>
                <span>{size(row.allocated)}</span>
              </div>
            </li>
          ))}
        </ul>
      )}

      <ul className="panel-list">
        {list.map((f) => {
          const paths = f.items.map((i) => i.path)
          const running = cleaner.running.includes(f.recipe_id)
          const next = cleaner.queued.includes(f.recipe_id)
          const removing = active.some((a) => paths.some((p) => isInside(a, p)))
          return (
            <li
              key={f.recipe_id}
              onMouseEnter={() => onHighlight(paths)}
              onMouseLeave={(e) => { if (!e.currentTarget.contains(document.activeElement)) onHighlight([]) }}
              onFocus={() => onHighlight(paths)}
              onBlur={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) onHighlight([]) }}
            >
              <div className="row">
                <span className="strong name">
                  <span className={`square family-${familyOf(f.recipe_id).id}`} aria-hidden="true" />
                  {f.name}
                </span>
                <span>{size(f.allocated)}</span>
              </div>
              <p className="muted">{f.summary}</p>
              <div className="finding-foot">
                <details>
                  <summary>How to restore</summary>
                  <p className="muted">{`Restore: ${f.restore}`}</p>
                </details>
                {f.tier === 'safe' ? (
                  <button type="button" aria-label={`Clean ${f.name}`} disabled={running || next} onClick={() => clean([f.recipe_id])}>
                    {running ? 'Cleaning…' : next ? 'Next' : 'Clean'}
                  </button>
                ) : (
                  <button type="button" aria-label={`Add ${f.name} to cart`} disabled={busy !== null} onClick={() => addToCart(f)}>Add to cart</button>
                )}
              </div>
              {removing && <div className="row-bar" role="progressbar" aria-label={`Cleaning ${f.name}`}><div /></div>}
            </li>
          )
        })}
      </ul>

      {waiting > 0 && (
        <button type="button" className="primary" onClick={onOpenCart}>{`Review ${count(waiting, 'item')}`}</button>
      )}

      {busy && <p role="status" className="muted">{busy}</p>}
      {cleaningNames.length > 0 && <p role="status" className="muted">{`Cleaning ${cleaningNames.join(', ')}…`}</p>}
      {notice && <p role="status" className="muted">{notice}</p>}
      {cleaner.report && <ReportView report={cleaner.report} />}
      {(error ?? cleaner.error) && <p role="alert" className="alert">{error ?? cleaner.error}</p>}
    </section>
  )
}
