import { size } from '../format'
import { mix, readable, rgb, tileColors, type Rgb, type Theme } from './colors'
import { isWithin, type FadingTile } from './geometry'
import { kindOf, type ColorBy } from './kinds'

/** One rectangle to draw, in CSS pixels. */
export interface Quad {
  tile: FadingTile
  x: number; y: number; w: number; h: number
  fill: Rgb; label: string; alpha: number
  outline: number; outlineColor: Rgb
  focused: boolean
  /** 0 for small tiles, which are drawn square and touching so that they read as one area. */
  radius: number
  checked: boolean
}

export interface Look {
  theme: Theme
  selected: ReadonlySet<string>
  highlighted: ReadonlySet<string>
  focused: string | null
  colorBy: ColorBy
}

const GAP = 1
// One of the two always stands out, whatever is underneath.
const RING_DARK = '#13212e'
const RING_LIGHT = '#ffffff'
const RADIUS = 3
/** Tiles with a side shorter than this many pixels count as small. */
const SMALL = 14
/** How much of its age color an open folder keeps. */
const FOLDER_TONE = 0.6
const HOOD_TONE = 0.85

// A handful of base colors, so their readable forms are worked out once.
const solid = new Map<string, { fill: Rgb; label: string }>()
function base(hex: string) {
  let found = solid.get(hex)
  if (!found) solid.set(hex, (found = readable(rgb(hex))))
  return found
}

const parentOf = (path: string) => path.slice(0, path.lastIndexOf('\\'))
const key = (path: string) => path.replace(/\\$/, '')

export function quads(tiles: readonly FadingTile[], scaleX: number, scaleY: number, look: Look): Quad[] {
  const bg = rgb(look.theme.bg)
  const text = rgb(look.theme.text)
  const folders = new Map<string, Rgb>()
  // The top-level folder each folder belongs to decides its color, so the map reads as neighborhoods.
  const hoods = new Map<string, string>()
  const { hoods: palette } = look.theme
  let next = 0
  // Parents first, so children are drawn over them.
  return [...tiles].sort((a, b) => a.depth - b.depth).map((tile) => {
    const chosen = look.selected.has(tile.path)
    const amber = chosen || isWithin(tile.path, look.selected)
    const byType = look.colorBy === 'type' && !amber
    let fill: Rgb
    let label: string
    let hood = tile.is_dir && palette?.length ? hoods.get(parentOf(tile.path)) : undefined
    if (tile.is_dir && tile.depth === 1 && palette?.length) hood = palette[next++ % palette.length]
    if (hood) hoods.set(key(tile.path), hood)
    if (byType) ({ fill, label } = base(tile.is_dir ? (hood ?? look.theme.kinds.folder) : look.theme.kinds[kindOf(tile.name)]))
    else {
      const colors = tileColors(tile.age, amber)
      fill = rgb(colors.fill)
      label = colors.label
    }
    const w = tile.w * scaleX
    const h = tile.h * scaleY
    const small = !tile.expanded && Math.min(w, h) < SMALL
    // Open folders, and the room their smallest files leave, are a muted version of their own color.
    if (tile.expanded && !amber) ({ fill, label } = readable(mix(bg, fill, byType && hood ? HOOD_TONE : FOLDER_TONE)))
    const folder = folders.get(parentOf(tile.path))
    if (small && !amber && folder) fill = mix(folder, fill, byType ? 0.75 : 0.6)
    if (tile.expanded) folders.set(key(tile.path), fill)
    const highlighted = look.highlighted.has(tile.path)
    if (look.highlighted.size > 0 && !tile.expanded && !isWithin(tile.path, look.highlighted)) fill = mix(fill, bg, 0.3)
    const focused = tile.path === look.focused
    const gx = small ? 0 : Math.min(GAP, w / 4)
    const gy = small ? 0 : Math.min(GAP, h / 4)
    return {
      tile,
      x: tile.x * scaleX + gx, y: tile.y * scaleY + gy, w: Math.max(0, w - 2 * gx), h: Math.max(0, h - 2 * gy),
      fill, label, alpha: tile.opacity,
      outline: focused ? 3 : highlighted ? 2.5 : chosen ? 2 : 0,
      outlineColor: text,
      checked: chosen,
      focused,
      radius: small ? 0 : RADIUS,
    }
  })
}

function cut(ctx: CanvasRenderingContext2D, text: string, max: number): string {
  if (ctx.measureText(text).width <= max) return text
  let low = 0
  let high = text.length
  while (low < high) {
    const mid = Math.ceil((low + high) / 2)
    if (ctx.measureText(`${text.slice(0, mid)}…`).width <= max) low = mid
    else high = mid - 1
  }
  return low ? `${text.slice(0, low)}…` : ''
}

const FONT = "'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif"

export function paintLabels(ctx: CanvasRenderingContext2D, list: readonly Quad[]) {
  // Room above the first child of each open folder, which is where its name goes.
  const childTop = new Map<string, number>()
  for (const { tile, y } of list) {
    const parent = parentOf(tile.path)
    childTop.set(parent, Math.min(y, childTop.get(parent) ?? Infinity))
  }
  ctx.textBaseline = 'top'
  list.forEach((q) => {
    if (q.alpha <= 0.05) return
    ctx.globalAlpha = q.alpha
    ctx.fillStyle = q.label
    const { tile } = q
    const check = q.checked && q.w >= 18 && q.h >= 18
    const room = q.w - 12 - (check ? 16 : 0)
    const fits = tile.expanded ? (childTop.get(key(tile.path)) ?? Infinity) - q.y >= 15 && q.h >= 18 : q.h >= 22
    if (tile.depth > 0 && fits && room >= (tile.expanded ? 28 : 44)) {
      const y = q.y + (tile.expanded ? 3 : 4)
      ctx.font = `${tile.depth === 1 ? '600 ' : ''}12px ${FONT}`
      const taken = ctx.measureText(tile.name).width
      ctx.fillText(cut(ctx, tile.name, room), q.x + 6, y)
      ctx.font = `12px ${FONT}`
      if (tile.expanded) {
        const text = size(tile.allocated)
        const width = ctx.measureText(text).width
        if (taken + width + 14 <= room) ctx.fillText(text, q.x + 6 + room - width, y)
      } else if (q.h >= 40) {
        ctx.fillText(cut(ctx, size(tile.allocated), q.w - 12), q.x + 6, q.y + 21)
      }
    }
    // The shader outline is drawn inside the tile, which is hard to find on a tile this small.
    if (q.focused && q.radius === 0) {
      for (const [color, out] of [[RING_DARK, 4], [RING_LIGHT, 2]] as const) {
        ctx.strokeStyle = color
        ctx.lineWidth = 2
        ctx.strokeRect(q.x - out, q.y - out, q.w + 2 * out, q.h + 2 * out)
      }
    }
    if (check) {
      const x = q.x + q.w - 17
      const y = q.y + 5
      ctx.strokeStyle = q.label
      ctx.lineWidth = 2
      ctx.beginPath()
      ctx.moveTo(x, y + 6)
      ctx.lineTo(x + 4, y + 10)
      ctx.lineTo(x + 12, y + 2)
      ctx.stroke()
    }
  })
  ctx.globalAlpha = 1
}

