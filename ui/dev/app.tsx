// The whole window with a generated disk. Open /dev/app.html while `npm run dev` is running.
// Add ?scan to see the first scan in progress, or ?rescan for a scan over an existing map.
// A wallpaper stands behind the window; &wall=white or &wall=black test the extremes, &solid the fallback.
import { createRoot } from 'react-dom/client'
import { App } from '../src/app'
import type { Finding, ItemRow } from '../src/contracts'
import { fakeApi, GB, NOW } from '../src/fakeApi'
import '../src/tokens.css'
import { children, treemap } from './disk'

const query = new URLSearchParams(location.search)
const mode = query.has('scan') ? 'scan' : query.has('rescan') ? 'rescan' : ''
const no = async () => {}
const frame = query.has('solid') ? undefined : { minimize: no, toggleMaximize: no, close: no, isMaximized: async () => false, onResized: async () => () => {} }
if (frame) {
  const wall = document.body.appendChild(document.createElement('div'))
  wall.className = 'wallpaper'
  const color = query.get('wall')
  if (color) wall.style.background = color
}
const row = (path: string, allocated: number): ItemRow => ({ path, is_dir: true, allocated, logical: allocated, items: 9, last_changed: NOW, is_link: false, is_hard_linked: false, is_cloud_only: false })
const finding = (recipe_id: string, name: string, tier: 'safe' | 'review', gb: number): Finding =>
  ({ recipe_id, name, summary: 'Rebuilt by the tool when it is needed again.', restore: 'Automatic on the next install.', tier, items: [row(`C:\\Users\\dev\\${recipe_id}`, gb * GB)], allocated: gb * GB })
const findings = [
  finding('node-modules', 'node_modules folders', 'review', 5.8), finding('npm-cache', 'npm download cache', 'safe', 3.2), finding('uv-cache', 'uv package cache', 'safe', 1.7),
  finding('rust-target', 'Rust build output', 'review', 1.2), finding('user-temp', 'old temporary files', 'safe', 0.9), finding('gradle-cache', 'Gradle cache', 'review', 0.6),
]
// Takes a few seconds and reports as it goes, like the app.
async function cleanSafe(ids: string[]) {
  const chosen = findings.filter((f) => ids.includes(f.recipe_id))
  const expected = chosen.reduce((a, f) => a + f.allocated, 0)
  const total = chosen.length * 4
  for (let done = 0; done < total; done++) {
    api.emit({ type: 'cleanup_progress', progress: { done, total, freed: (expected * done) / total, expected, active: [chosen[Math.floor(done / 4)]!.items[0]!.path] } })
    await new Promise((r) => setTimeout(r, 900))
  }
  api.emit({ type: 'cleanup_progress', progress: null })
  return { outcomes: [{ path: 'C:\\Users\\dev\\npm-cache\\_logs', status: 'skipped' as const, allocated: 1, note: 'In use by Code' }], free_before: 18 * GB, free_after: 18 * GB + expected, waiting_in_bin: 0 }
}
async function chatSend() {
  const wait = () => new Promise((r) => setTimeout(r, 500))
  api.emit({ type: 'chat_tool', name: 'find_junk' })
  await wait()
  for (const text of ['Three caches are **safe to clean**, about 5.8 GB:\n\n- `npm-cache`, 3.2 GB\n- `uv-cache`, 1.7 GB\n- old temporary files, 900 MB\n\n', 'They rebuild themselves when a tool needs them again.\n\n| What | Size | Risk |\n|---|---|---|\n| `.venv` | 1 GB | Check first |\n| Cargo registry | 0.8 GB | Downloads again |\n\nIf you no longer use the project, its environment is the biggest win.']) {
    api.emit({ type: 'chat_text', text })
    await wait()
  }
}
// ?look=ocean picks a look for the preview.
const wanted = new URLSearchParams(location.search).get('look')
const ground = new URLSearchParams(location.search).get('bg')
if (wanted) localStorage.setItem('space-saver.appearance', JSON.stringify({ look: wanted, background: ground ?? 'both' }))
const api = fakeApi({
  chatSend,
  findings: async () => findings,
  cleanSafe,
  treemap: async (root, w, h) => treemap(root, w, h),
  children: async (path) => children(path),
  ...(mode === 'scan' && { overview: async () => ({ drives: [{ drive: 'C:', file_system: 'NTFS', total: 141 * GB, free: 18 * GB }], scanned_at: null, reclaimable: 0 }) }),
  ...(mode !== 'scan' && { overview: async () => ({ drives: [{ drive: 'C:', file_system: 'NTFS', total: 141 * GB, free: 18 * GB }], scanned_at: NOW, reclaimable: 14.2 * GB }) }),
})
createRoot(document.getElementById('root')!).render(<App api={api} frame={frame} />)
if (mode === 'scan' || mode === 'rescan') {
  setTimeout(() => {
    api.emit({ type: 'scan_started', root: 'C:\\', method: 'folder_walk' })
    api.emit({ type: 'scan_progress', files: 478357, bytes: 61.7 * GB })
  }, 200)
}
