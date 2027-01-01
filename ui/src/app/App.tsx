import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { Api, CartItem, ItemRow, Overview } from '../contracts'
import { baseName, day, size } from '../format'
import { CartPanel, ConnectClaude, FindingsPanel, FirstRun, GrowthPanel, HistoryPanel } from '../panels'
import { messageOf } from '../panels/shared'
import { Treemap } from '../treemap'
import type { ColorBy } from '../treemap/kinds'
import { whenShown } from '../visibility'
import { useAppearance } from './appearance'
import { AppearancePanel } from './AppearancePanel'
import { ChatPanel } from './ChatPanel'
import { CleanupDock } from './CleanupDock'
import { Icon } from './icons'
import { MapKey } from './MapKey'
import { Search } from './Search'
import { desktopFrame, WindowButtons, type WindowFrame } from './WindowButtons'
import { crumbs, driveOf, isInside, parentOf } from './paths'
import { lookOf } from './looks'
import { useChat } from './useChat'
import { useCleanup } from './useCleanup'
import { useCountUp } from './useCountUp'
import './app.css'

const NARROW = 900
const NONE: ReadonlySet<string> = new Set()

type View = 'findings' | 'cart' | 'growth' | 'history' | 'connect' | 'chat' | 'appearance'

interface Scan { method: 'mft' | 'folder_walk' | null; files: number; bytes: number }

/** `frame` drives the app's own title bar; without one (in a browser) the window is left alone. */
export function App({ api: source, frame = desktopFrame }: { api: Api; frame?: WindowFrame }) {
  const { api, running, result, dismiss } = useCleanup(source)
  const [colorBy, setColorBy] = useState<ColorBy>('type')
  const [appearance, setAppearance] = useAppearance(api)
  const chat = useChat(api)
  const chosenLook = useMemo(() => lookOf(appearance.look, appearance.custom), [appearance.look, appearance.custom])
  // Paths already in the cart when the conversation began, so that only Claude's new ones are counted.
  const beforeChat = useRef<ReadonlySet<string>>(NONE)
  const [overview, setOverview] = useState<Overview | null>(null)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [drive, setDrive] = useState<string | null>(null)
  const [scannedDrive, setScannedDrive] = useState<string | null>(null)
  const [root, setRoot] = useState<string | null>(null)
  const [scan, setScan] = useState<Scan | null>(null)
  const [method, setMethod] = useState<Scan['method']>(null)
  const [failure, setFailure] = useState<string | null>(null)
  const [cart, setCart] = useState<CartItem[]>([])
  const [view, setView] = useState<View>('findings')
  const [panelOpen, setPanelOpen] = useState(() => window.innerWidth >= NARROW)
  const [listView, setListView] = useState(false)
  const [highlighted, setHighlighted] = useState<ReadonlySet<string>>(NONE)
  const [notice, setNotice] = useState<string | null>(null)
  const request = useRef(0)
  const scanning = useRef<string | null>(null)

  const loadOverview = useCallback(async () => {
    const id = ++request.current
    try {
      const next = await api.overview()
      if (id !== request.current) return
      setOverview(next)
      setLoadError(null)
    } catch (e) {
      if (id === request.current) setLoadError(messageOf(e))
    }
  }, [api])

  const loadCart = useCallback(() => {
    api.cart().then(setCart, (e: unknown) => setNotice(messageOf(e)))
  }, [api])

  useEffect(() => {
    if (!frame) return
    // Lets the desktop show through; see app.css.
    document.documentElement.classList.add('desktop')
    return () => document.documentElement.classList.remove('desktop')
  }, [frame])

  useEffect(() => {
    void loadOverview()
    loadCart()
  }, [loadOverview, loadCart])

  useEffect(() => {
    const later = whenShown(() => void loadOverview())
    const off = api.onEvent((event) => {
    switch (event.type) {
      case 'scan_started':
        setScan({ method: event.method, files: 0, bytes: 0 })
        setMethod(event.method)
        setFailure(null)
        scanning.current = driveOf(event.root)
        setDrive(scanning.current)
        break
      case 'scan_progress':
        setScan((s) => ({ method: s?.method ?? null, files: event.files, bytes: event.bytes }))
        break
      case 'scan_finished':
        // The progress view stays until the new figures are in, so nothing flashes by.
        void loadOverview().then(() => {
          setScan(null)
          if (scanning.current) {
            setScannedDrive(scanning.current)
            setRoot(`${scanning.current}\\`)
          }
          loadCart()
        })
        break
      case 'scan_failed':
        setScan(null)
        setFailure(event.message)
        break
      case 'disk_changed':
        later.run()
        break
      case 'item_removed':
        // The treemap hears this too and melts the tile. Only leave a folder that is gone.
        setRoot((r) => (r && isInside(r, event.path) ? parentOf(event.path) : r))
        void loadOverview()
        loadCart()
        break
      case 'cart_changed':
        loadCart()
        break
    }
    })
    return () => {
      off()
      later.stop()
    }
  }, [api, loadOverview, loadCart])

  const startScan = (asAdmin: boolean) => {
    const target = drive ?? overview?.drives[0]?.drive
    if (!target) return
    setDrive(target)
    setFailure(null)
    api.startScan(target, asAdmin).catch((e: unknown) => {
      setScan(null)
      setFailure(messageOf(e))
    })
  }

  const chosenDrive = drive ?? overview?.drives[0]?.drive ?? ''
  const mappedDrive = scannedDrive ?? overview?.drives[0]?.drive ?? ''
  const info = overview?.drives.find((d) => d.drive === chosenDrive)
  const free = useCountUp(info?.free)
  const mapped = overview?.scanned_at != null && chosenDrive === mappedDrive
  const here = root ?? `${chosenDrive}\\`
  // At the top of a drive the path would only repeat the drive menu.
  const trail = crumbs(here)

  const selected = useMemo(() => new Set(cart.filter((c) => c.state === 'waiting').map((c) => c.path)), [cart])

  const toggle = async (path: string) => {
    const entry = cart.find((c) => c.path.toLowerCase() === path.toLowerCase() && c.state !== 'removed' && c.state !== 'declined')
    setNotice(null)
    try {
      if (entry) await api.decline(entry.id)
      // An entry that changed or failed is replaced by a fresh one the person can approve.
      if (entry?.state !== 'waiting') {
        const refused = await api.addToCart([{ path, reason: 'Added from the map' }])
        if (refused.length > 0) setNotice(refused.map((r) => `${baseName(r.path)}: ${r.reason}`).join('. '))
      }
    } catch (e) {
      setNotice(messageOf(e))
    }
    loadCart()
  }

  const highlight = useCallback((paths: string[]) => setHighlighted(paths.length ? new Set(paths) : NONE), [])

  const show = (next: View) => {
    setView(next)
    setHighlighted(NONE)
    setPanelOpen(true)
  }

  const pick = (row: ItemRow) => {
    setRoot(row.is_dir && !row.is_link ? row.path : parentOf(row.path))
    setHighlighted(new Set([row.path]))
  }

  if (chat.messages.length === 0) beforeChat.current = new Set(cart.map((c) => c.id))
  const addedByChat = cart.filter((c) => c.added_by === 'claude' && c.state === 'waiting' && !beforeChat.current.has(c.id)).length
  // The appearance panel is there before the first scan too; the others need a map.
  const sideOpen = panelOpen && (mapped || view === 'appearance')
  const current = (name: View) => (sideOpen && view === name ? 'true' : undefined)
  const usedShare = info && info.total > 0 ? Math.min(1, Math.max(0, 1 - info.free / info.total)) : 0
  const up = () => setRoot((r) => parentOf(r ?? here))
  const back = () => show('findings')

  // Held below 100 until the scan says it is done: the figure in use is only an estimate of what will be read.
  const used = info ? info.total - info.free : 0
  const percent = scan && used > 0 ? Math.min(99, Math.floor((scan.bytes / used) * 100)) : 0
  const progress = (
    <div className="progress" role="progressbar" aria-label="Scan progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
      <div style={{ width: `${percent}%` }} />
    </div>
  )
  const slower = scan?.method === 'folder_walk' && 'This is the slower scan, without admin rights. It may miss some space.'

  return (
    <div className={sideOpen ? 'app panel-open' : 'app'}>
      <header className="topbar glass" data-tauri-drag-region="deep">
        <select
          aria-label="Drive"
          value={chosenDrive}
          disabled={scan !== null}
          onChange={(e) => {
            setDrive(e.target.value)
            setRoot(null)
            setScannedDrive(mappedDrive)
          }}
        >
          {overview?.drives.map((d) => <option key={d.drive} value={d.drive}>{d.drive}</option>)}
        </select>
        <nav aria-label="Location">
          {mapped && trail.length > 1 && trail.map((c, i, all) => (
            <span key={c.path}>
              {i > 0 && <span aria-hidden="true">›</span>}
              <button type="button" aria-current={i === all.length - 1 ? 'location' : undefined} onClick={() => setRoot(c.path)}>{c.name}</button>
            </span>
          ))}
        </nav>
        {mapped && <Search api={api} onPick={pick} />}
        {free !== undefined && (
          <div className="space">
            <span className="free">{`${size(free)} free`}</span>
            <span className="used" aria-hidden="true" title={`${Math.round(usedShare * 100)}% used`}><span style={{ transform: `scaleX(${usedShare})` }} /></span>
          </div>
        )}
        {mapped && (
          <div className="tools">
            <button type="button" title="List view" aria-pressed={listView} onClick={() => setListView((v) => !v)}><Icon name="list" /><span className="word">List view</span></button>
            <button type="button" title="What grew" aria-current={current('growth')} onClick={() => show('growth')}><Icon name="grew" /><span className="word">What grew</span></button>
            <button type="button" title="History" aria-current={current('history')} onClick={() => show('history')}><Icon name="history" /><span className="word">History</span></button>
            <span className="divider" aria-hidden="true" />
            <button type="button" className="ask" title="Ask Claude" aria-current={current('chat')} onClick={() => show('chat')}><Icon name="ask" /><span className="word">Ask Claude</span></button>
            <button type="button" title="Connect Claude" aria-label="Connect Claude" aria-current={current('connect')} onClick={() => show('connect')}><Icon name="claude" /><span className="word">Connections</span></button>
          </div>
        )}
        <div className="tools">
          <button type="button" title="Appearance" aria-current={current('appearance')} onClick={() => show('appearance')}><Icon name="look" /><span className="word">Appearance</span></button>
        </div>
        {mapped && (
          <div className="tools">
            <span className="divider" aria-hidden="true" />
            <button type="button" title={panelOpen ? 'Hide panel' : 'Show panel'} onClick={() => setPanelOpen((o) => !o)}><Icon name="panel" /><span className="word">{panelOpen ? 'Hide panel' : 'Show panel'}</span></button>
          </div>
        )}
        {frame && <WindowButtons frame={frame} />}
      </header>

      <main className="stage">
        {mapped && (
          <div className="map">
            <Treemap
              api={api}
              root={here}
              selected={selected}
              highlighted={highlighted}
              colorBy={colorBy}
              tint={chosenLook.tint}
              hoods={chosenLook.hoods}
              listView={listView}
              onOpen={(path) => { setRoot(path); setHighlighted(NONE) }}
              onUp={up}
              onToggle={(path) => void toggle(path)}
            />
          </div>
        )}

        {sideOpen && (
          <aside className="side glass">
            <div key={view} className="view">
            {view === 'findings' && <FindingsPanel api={api} onHighlight={highlight} onOpenCart={() => show('cart')} />}
            {view === 'cart' && <CartPanel api={api} onClose={back} />}
            {view === 'growth' && <GrowthPanel api={api} drive={mappedDrive} onHighlight={highlight} onClose={back} />}
            {view === 'history' && <HistoryPanel api={api} onClose={back} />}
            {view === 'connect' && <ConnectClaude api={api} onClose={back} />}
            {view === 'chat' && <ChatPanel api={api} chat={chat} added={addedByChat} onOpenCart={() => show('cart')} onConnect={() => show('connect')} onClose={back} />}
            {view === 'appearance' && <AppearancePanel value={appearance} onChange={setAppearance} onClose={mapped ? back : () => setView('findings')} />}
            </div>
          </aside>
        )}

        {overview && !mapped && !scan && (
          <div className="centered">
            <FirstRun api={api} onScan={startScan} />
          </div>
        )}

        {scan && !mapped && (
          <div className="centered">
            <section className="scan" aria-label={`Scanning ${chosenDrive}`}>
              <h2>{`Scanning ${chosenDrive}`}</h2>
              <div role="status">
                <p className="scan-count">{`${scan.files.toLocaleString('en-US')} files read`}</p>
                <p className="scan-size">{`${size(scan.bytes)} so far`}</p>
              </div>
              {progress}
              {slower && <p className="scan-note">{slower}</p>}
            </section>
          </div>
        )}

        <div className="notes">
          <CleanupDock running={running} result={result} onDismiss={dismiss} />
          {loadError && (
            <div role="alert" className="note">
              <p>{loadError}</p>
              <button type="button" onClick={() => void loadOverview()}>Try again</button>
            </div>
          )}
          {failure && (
            <div role="alert" className="note">
              <p>{failure}</p>
              {mapped && overview?.scanned_at != null && <p>{`The map still shows the scan from ${day(overview.scanned_at)}.`}</p>}
              <button type="button" onClick={() => startScan(false)}>Scan without admin rights</button>
              <button type="button" onClick={() => setFailure(null)}>Dismiss</button>
            </div>
          )}
          {notice && (
            <div role="status" className="note">
              <p>{notice}</p>
              <button type="button" onClick={() => setNotice(null)}>Dismiss</button>
            </div>
          )}
        </div>
      </main>

      {mapped && scan && (
        <div className="statusline">
          <span role="status">{`Scanning ${chosenDrive} · ${scan.files.toLocaleString('en-US')} files read, ${size(scan.bytes)}`}</span>
          {progress}
          {slower && <span>{slower}</span>}
          <MapKey colorBy={colorBy} onChange={setColorBy} />
        </div>
      )}
      {mapped && !scan && overview?.scanned_at != null && (
        <div className="statusline">
          <span>{`Scanned ${day(overview.scanned_at)}${method === 'folder_walk' ? ' without admin rights' : ''}`}</span>
          <button type="button" onClick={() => startScan(method !== 'folder_walk')}>Scan again</button>
          {method === 'folder_walk' && <button type="button" onClick={() => startScan(true)}>Use admin rights</button>}
          <MapKey colorBy={colorBy} onChange={setColorBy} />
        </div>
      )}
    </div>
  )
}
