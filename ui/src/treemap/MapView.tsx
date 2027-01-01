import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react'
import type { Tile } from '../contracts'
import { size } from '../format'
import { tinted } from './colors'
import { whenShown } from '../visibility'
import { errorText } from './errors'
import { AGE_TEXT, hitTest, isWithin, meltStep, navigable, nextTile, zoomStart, type Direction, type FadingTile } from './geometry'
import { paintLabels, quads } from './paint'
import { createRenderer, type Renderer } from './renderer'
import { TreeList } from './TreeList'
import type { TreemapProps } from './Treemap'

const FALLBACK = { width: 1000, height: 600 }
const EVENT_DELAY = 250
const RESIZE_DELAY = 120
const MELT_MS = 900
const ZOOM_MS = 250
const ARROWS: Record<string, Direction> = { ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' }

interface Layout { tiles: Tile[]; width: number; height: number; root: string }
interface Motion { kind: 'melt' | 'zoom'; from: Tile[]; start: number | null; duration: number }
interface Hover { tile: Tile; x: number; y: number; left: boolean; up: boolean }

const media = (query: string) => matchMedia(query).matches

/** The tiles on screen at this moment of a motion. */
function frame(layout: Layout, motion: Motion | null, progress: number): FadingTile[] {
  if (!motion) return layout.tiles.map((t) => ({ ...t, opacity: 1 }))
  const eased = 1 - (1 - progress) ** 3
  if (media('(prefers-reduced-motion: reduce)')) {
    // Fade only: survivors jump to their new place, and removed tiles stay where they were.
    const next = new Map(layout.tiles.map((t) => [t.path, t]))
    const old = new Set(motion.from.map((t) => t.path))
    const gone = motion.from.filter((t) => !next.has(t.path))
    return [
      ...layout.tiles.map((t) => ({ ...t, opacity: motion.kind === 'zoom' || !old.has(t.path) ? eased : 1 })),
      ...(motion.kind === 'melt' ? gone.map((t) => ({ ...t, opacity: 1 - eased })) : []),
    ]
  }
  // Zooming keeps every tile solid, since the start positions are the same tiles moved.
  return meltStep(motion.from, layout.tiles, eased)
}

export function MapView(props: TreemapProps) {
  const { api, root, selected, highlighted, onOpen, onUp, onToggle, colorBy = 'type', tint, hoods } = props
  const [layout, setLayout] = useState<Layout | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [focus, setFocus] = useState<string | null>(null)
  const [hover, setHover] = useState<Hover | null>(null)
  const [failed, setFailed] = useState(false)

  const box = useRef<HTMLDivElement>(null)
  const glCanvas = useRef<HTMLCanvasElement>(null)
  const textCanvas = useRef<HTMLCanvasElement>(null)
  const renderer = useRef<Renderer | null>(null)
  const failedRef = useRef(false)
  const layoutRef = useRef<Layout | null>(null)
  const motion = useRef<Motion | null>(null)
  const raf = useRef(0)
  const seq = useRef(0)
  const removal = useRef(false)
  const asked = useRef({ width: 0, height: 0 })
  const look = useRef({ selected, highlighted, focused: focus, colorBy, tint, hoods })
  const drawRef = useRef<() => void>(() => {})
  const loadRef = useRef<() => void>(() => {})

  const measure = () => {
    const el = box.current
    if (failedRef.current || !el?.clientWidth || !el.clientHeight) return FALLBACK
    return { width: el.clientWidth, height: el.clientHeight }
  }

  const schedule = () => {
    if (renderer.current && !raf.current) raf.current = requestAnimationFrame(() => drawRef.current())
  }

  const stopMotion = () => {
    motion.current = null
    document.documentElement.classList.remove('zooming')
  }

  const skip = () => {
    if (!motion.current) return
    stopMotion()
    schedule()
  }

  const progress = (m: Motion) => (m.start === null ? 0 : Math.min(1, (performance.now() - m.start) / m.duration))

  drawRef.current = () => {
    raf.current = 0
    const current = layoutRef.current
    const canvas = glCanvas.current
    const labels = textCanvas.current
    if (!renderer.current || !canvas || !labels) return
    const view = measure()
    // Sharper than 2x costs memory that nobody can see.
    const dpr = Math.min(2, window.devicePixelRatio || 1)
    for (const c of [canvas, labels]) {
      const w = Math.round(view.width * dpr)
      const h = Math.round(view.height * dpr)
      // Assigning a size clears the canvas, so only do it when it changes.
      if (c.width !== w) c.width = w
      if (c.height !== h) c.height = h
    }
    const m = motion.current
    if (m && m.start === null) m.start = performance.now()
    const p = m ? progress(m) : 1
    if (p >= 1) stopMotion()
    const list = current
      ? quads(frame(current, motion.current, p), view.width / current.width, view.height / current.height, { ...look.current, theme: theme() })
      : []
    renderer.current.draw(list, view.width, view.height, dpr)
    const ctx = labels.getContext('2d')
    if (ctx) {
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, view.width, view.height)
      paintLabels(ctx, list)
    }
    if (motion.current) schedule()
  }

  const theme = () => tinted(media('(prefers-color-scheme: light)') ? 'light' : 'dark', look.current.tint, look.current.hoods)

  const apply = (next: Layout) => {
    const old = layoutRef.current
    // A refresh that lands during a melt carries it on instead of cutting it short.
    const running = motion.current?.kind === 'melt' ? motion.current : null
    const left = removal.current ? MELT_MS : running ? running.duration * (1 - progress(running)) : 0
    const shown = old && motion.current ? frame(old, motion.current, progress(motion.current)).filter((t) => t.opacity > 0.05) : old?.tiles
    stopMotion()
    if (renderer.current && old && shown) {
      if (old.root !== next.root) {
        const from = zoomStart(old, next)
        if (from) {
          motion.current = { kind: 'zoom', from, start: null, duration: ZOOM_MS }
          document.documentElement.classList.add('zooming')
        }
      } else if (left > 0) {
        const from = shown.map((t) => ({ ...t, x: t.x * (next.width / old.width), y: t.y * (next.height / old.height), w: t.w * (next.width / old.width), h: t.h * (next.height / old.height) }))
        motion.current = { kind: 'melt', from, start: null, duration: left }
      }
    }
    layoutRef.current = next
    setLayout(next)
    setHover(null)
    schedule()
  }

  loadRef.current = () => {
    const id = ++seq.current
    const { width, height } = measure()
    asked.current = { width, height }
    const melting = removal.current
    api.treemap(root, width, height).then(
      (tiles) => {
        if (id !== seq.current) return
        apply({ tiles, width, height, root })
        if (melting) removal.current = false
        setError(null)
      },
      (reason: unknown) => {
        if (id !== seq.current) return
        // The old map stays when a refresh fails, but not when it shows another folder.
        if (layoutRef.current && layoutRef.current.root !== root) {
          stopMotion()
          layoutRef.current = null
          setLayout(null)
          schedule()
        }
        setError(errorText(reason))
      },
    )
  }

  useLayoutEffect(() => {
    const canvas = glCanvas.current
    if (!canvas) return
    renderer.current = createRenderer(canvas, () => drawRef.current())
    if (!renderer.current) {
      failedRef.current = true
      setFailed(true)
    }
    return () => {
      cancelAnimationFrame(raf.current)
      raf.current = 0
      stopMotion()
      renderer.current?.dispose()
      renderer.current = null
      // An empty canvas gives its backing store back right away instead of at the next collection.
      for (const c of [canvas, textCanvas.current]) if (c) c.width = c.height = 0
    }
  }, [])

  useEffect(() => {
    setFocus(null)
    loadRef.current()
    return () => { seq.current++ }
  }, [api, root])

  useEffect(() => {
    let changed: ReturnType<typeof setTimeout> | undefined
    let removed: ReturnType<typeof setTimeout> | undefined
    const later = whenShown(() => loadRef.current())
    const off = api.onEvent((event) => {
      if (event.type === 'disk_changed' || event.type === 'scan_finished') {
        clearTimeout(changed)
        changed = setTimeout(() => later.run(), EVENT_DELAY)
      } else if (event.type === 'item_removed') {
        removal.current = true
        // Not pushed back by later removals, so tiles melt while a long cleanup is still running.
        removed ??= setTimeout(() => { removed = undefined; loadRef.current() }, EVENT_DELAY)
      }
    })
    return () => {
      off()
      later.stop()
      clearTimeout(changed)
      clearTimeout(removed)
    }
  }, [api])

  useEffect(() => {
    const el = box.current
    if (!el) return
    let timer: ReturnType<typeof setTimeout> | undefined
    const observer = new ResizeObserver(() => {
      schedule()
      clearTimeout(timer)
      timer = setTimeout(() => {
        const now = measure()
        if (now.width !== asked.current.width || now.height !== asked.current.height) loadRef.current()
      }, RESIZE_DELAY)
    })
    observer.observe(el)
    // Theme and screen scale changes need a redraw but not a new layout.
    let unwatch = () => {}
    const watch = () => {
      unwatch()
      const queries = [matchMedia('(prefers-color-scheme: light)'), matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`)]
      const changed = () => { watch(); schedule() }
      queries.forEach((q) => q.addEventListener('change', changed))
      unwatch = () => queries.forEach((q) => q.removeEventListener('change', changed))
    }
    watch()
    return () => {
      observer.disconnect()
      clearTimeout(timer)
      unwatch()
    }
  }, [])

  useEffect(() => {
    look.current = { selected, highlighted, focused: focus, colorBy, tint, hoods }
    schedule()
  }, [selected, highlighted, focus, colorBy, tint, hoods])

  const tiles = layout?.tiles ?? []
  const focused = tiles.find((t) => t.path === focus) ?? null

  const keyDown = (e: KeyboardEvent) => {
    skip()
    if (e.ctrlKey || e.altKey || e.metaKey) return
    const direction = ARROWS[e.key]
    if (direction) {
      const next = nextTile(navigable(tiles), focused, direction)
      if (next) setFocus(next.path)
    } else if (e.key === 'Enter') {
      if (!e.repeat && focused?.is_dir) onOpen(focused.path)
    } else if (e.key === ' ') {
      if (!e.repeat && focused) onToggle(focused.path)
    } else if (e.key === 'Backspace') {
      if (!e.repeat) onUp()
    } else return
    e.preventDefault()
  }

  const at = (e: MouseEvent) => {
    const rect = e.currentTarget.getBoundingClientRect()
    if (!layout || !rect.width || !rect.height) return null
    const x = e.clientX - rect.left
    const y = e.clientY - rect.top
    const tile = hitTest(layout.tiles, (x * layout.width) / rect.width, (y * layout.height) / rect.height)
    return tile && tile.depth > 0 ? { tile, x, y, left: x > rect.width / 2, up: y > rect.height / 2 } : null
  }

  const describe = (t: Tile) => `${t.name}, ${size(t.allocated)}, ${t.is_dir ? 'folder' : 'file'}, last changed ${AGE_TEXT[t.age]}`

  return (
    <div className={failed ? 'treemap treemap-fallback' : 'treemap'}>
      <div
        ref={box}
        className="treemap-surface"
        role="application"
        aria-label="Disk map. Arrow keys move, Enter opens a folder, Space selects, Backspace goes up."
        tabIndex={0}
        onKeyDown={keyDown}
        onMouseDown={skip}
        onMouseMove={failed ? undefined : (e) => setHover(at(e))}
        onMouseLeave={() => setHover(null)}
        onClick={failed ? undefined : (e) => setFocus(at(e)?.tile.path ?? null)}
        onDoubleClick={failed ? undefined : (e) => {
          const hit = at(e)
          if (hit?.tile.is_dir) onOpen(hit.tile.path)
        }}
        onContextMenu={failed ? undefined : (e) => {
          e.preventDefault()
          const hit = at(e)
          if (hit) onToggle(hit.tile.path)
        }}
      >
        {failed ? (
          <p>This PC can't draw the map, so here is the same folder as a list.</p>
        ) : (
          <>
            <canvas ref={glCanvas} aria-hidden="true" />
            <canvas ref={textCanvas} aria-hidden="true" />
          </>
        )}
      </div>
      <div role="status" className={failed ? 'treemap-status' : 'treemap-hidden'}>
        {focused ? `${describe(focused)}${isWithin(focused.path, selected) ? ', selected for cleanup' : ''}` : ''}
      </div>
      {error && <p role="alert" className="treemap-error">{error}</p>}
      {hover && !failed && (
        <div className={`treemap-tip${hover.left ? ' treemap-tip-left' : ''}${hover.up ? ' treemap-tip-up' : ''}`} aria-hidden="true" style={{ left: hover.x, top: hover.y }}>
          <strong>{hover.tile.name}</strong>
          <span>{size(hover.tile.allocated)}</span>
          <span>Last changed {AGE_TEXT[hover.tile.age]}</span>
        </div>
      )}
      {failed && <TreeList key={root} {...props} />}
    </div>
  )
}
