import type { Age, Tile } from '../contracts'

export type Direction = 'left' | 'right' | 'up' | 'down'
export type FadingTile = Tile & { opacity: number }

export const AGE_TEXT: Record<Age, string> = {
  recent: 'in the last 30 days',
  months: '1 to 6 months ago',
  half_year: '6 to 12 months ago',
  year: 'over a year ago',
}

export function hitTest(tiles: readonly Tile[], x: number, y: number): Tile | null {
  let best: Tile | null = null
  for (const t of tiles) {
    if (x >= t.x && y >= t.y && x < t.x + t.w && y < t.y + t.h && (!best || t.depth >= best.depth)) best = t
  }
  return best
}

/** The tiles that keyboard focus moves between. */
export const navigable = (tiles: readonly Tile[]) => tiles.filter((t) => !t.expanded && t.depth > 0)

export function nextTile(tiles: readonly Tile[], current: Tile | null, direction: Direction): Tile | null {
  if (!current) return tiles[0] ?? null
  const horizontal = direction === 'left' || direction === 'right'
  const sign = direction === 'right' || direction === 'down' ? 1 : -1
  let best = current
  let bestScore = Infinity
  for (const t of tiles) {
    const dx = t.x + t.w / 2 - (current.x + current.w / 2)
    const dy = t.y + t.h / 2 - (current.y + current.h / 2)
    const along = (horizontal ? dx : dy) * sign
    if (t.path === current.path || along <= 0.5) continue
    // Sideways distance counts double, so a tile straight ahead wins over a nearer diagonal one.
    const score = along + 2 * Math.abs(horizontal ? dy : dx)
    if (score < bestScore) {
      best = t
      bestScore = score
    }
  }
  return best
}

const lerp = (a: number, b: number, p: number) => a + (b - a) * p

const within = (path: string, folder: string) =>
  path === folder || path.startsWith(folder.endsWith('\\') ? folder : `${folder}\\`)

export const isWithin = (path: string, folders: ReadonlySet<string>) => {
  for (const folder of folders) if (within(path, folder)) return true
  return false
}

export function meltStep(before: readonly Tile[], after: readonly Tile[], progress: number): FadingTile[] {
  const p = Math.min(1, Math.max(0, progress))
  if (p === 1) return after.map((t) => ({ ...t, opacity: 1 }))
  const old = new Map(before.map((t) => [t.path, t]))
  const kept = new Set(after.map((t) => t.path))
  const removed = before.filter((t) => !kept.has(t.path))
  const out: FadingTile[] = after.map((t) => {
    const b = old.get(t.path)
    if (!b) return { ...t, opacity: p }
    return { ...t, x: lerp(b.x, t.x, p), y: lerp(b.y, t.y, p), w: lerp(b.w, t.w, p), h: lerp(b.h, t.h, p), opacity: 1 }
  })
  for (const t of removed) {
    // A removed folder and its contents shrink as one block, toward the folder's center.
    const top = removed.reduce((a, c) => (c.depth < a.depth && within(t.path, c.path) ? c : a), t)
    const cx = top.x + top.w / 2
    const cy = top.y + top.h / 2
    out.push({ ...t, x: lerp(t.x, cx, p), y: lerp(t.y, cy, p), w: t.w * (1 - p), h: t.h * (1 - p), opacity: (1 - p) * ((t as Partial<FadingTile>).opacity ?? 1) })
  }
  return out
}

interface Layout { tiles: Tile[]; width: number; height: number; root: string }

/**
 * Where the new layout's tiles start when zooming from the old one, so that the folder
 * being entered or left stays in place. Null when the two layouts do not share it.
 */
export function zoomStart(old: Layout, next: Layout): Tile[] | null {
  const entered = old.tiles.find((t) => t.path === next.root)
  if (entered && entered.w > 0 && entered.h > 0) {
    const sx = entered.w / old.width
    const sy = entered.h / old.height
    const ox = (entered.x / old.width) * next.width
    const oy = (entered.y / old.height) * next.height
    return next.tiles.map((t) => ({ ...t, x: ox + t.x * sx, y: oy + t.y * sy, w: t.w * sx, h: t.h * sy }))
  }
  const left = next.tiles.find((t) => t.path === old.root)
  if (left && left.w > 0 && left.h > 0) {
    const sx = next.width / left.w
    const sy = next.height / left.h
    return next.tiles.map((t) => ({ ...t, x: (t.x - left.x) * sx, y: (t.y - left.y) * sy, w: t.w * sx, h: t.h * sy }))
  }
  return null
}
