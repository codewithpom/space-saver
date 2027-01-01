// Preview of the map with generated data. Open /dev/treemap.html while `npm run dev` is running.
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import type { Age, Tile } from '../src/contracts'
import { fakeApi, GB } from '../src/fakeApi'
import '../src/tokens.css'
import { Treemap } from '../src/treemap'

const ages: Age[] = ['recent', 'months', 'half_year', 'year']
const gone = new Set<string>()
function build(w: number, h: number): Tile[] {
  const out: Tile[] = [{ path: 'C:\\', name: 'C:\\', x: 0, y: 0, w, h, depth: 0, is_dir: true, expanded: true, allocated: 123 * GB, age: 'recent' }]
  const split = (path: string, x: number, y: number, w: number, h: number, depth: number, seed: number) => {
    const n = 2 + (seed % 3)
    const weights = Array.from({ length: n }, (_, i) => (gone.has(`${path}item${i}`) ? 0 : 1 + ((seed * 7 + i * 13) % 5)))
    const sum = weights.reduce((a, b) => a + b, 0) || 1
    let at = 0
    weights.forEach((weight, i) => {
      if (!weight) return
      const f = weight / sum
      const r = w > h ? { x: x + at * w, y, w: f * w, h } : { x, y: y + at * h, w, h: f * h }
      at += f
      const open = depth < 5 && r.w * r.h > 9000
      const p = `${path}item${i}`
      out.push({ path: p, name: `item${i}`, ...r, depth, is_dir: open || i % 2 === 0, expanded: open, allocated: (r.w * r.h * GB) / 9000, age: ages[(seed + i) % 4]! })
      if (open) split(`${p}\\`, r.x + 3, r.y + 20, r.w - 6, r.h - 23, depth + 1, seed * 3 + i + 1)
    })
  }
  split('C:\\', 3, 20, w - 6, h - 23, 1, 4)
  return out
}
const api = fakeApi({ treemap: async (_r, w, h) => build(w, h) })
function Preview() {
  const [selected, select] = useState<ReadonlySet<string>>(new Set())
  const toggle = (p: string) => select((s) => { const n = new Set(s); if (!n.delete(p)) n.add(p); return n })
  Object.assign(window, { melt: () => { for (const path of selected) { gone.add(path); api.emit({ type: 'item_removed', path }) } api.emit({ type: 'disk_changed' }); select(new Set()) } })
  return <div style={{ height: '100%' }}><Treemap api={api} root="C:\" selected={selected} highlighted={new Set()} listView={false} onOpen={console.log} onUp={() => {}} onToggle={toggle} /></div>
}
createRoot(document.getElementById('root')!).render(<Preview />)
