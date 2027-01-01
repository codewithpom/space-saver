import type { Api, AppEvent, CartItem, CleanupReport, ItemRow, Tile } from './contracts'

export const GB = 1024 ** 3
export const NOW = 1_798_761_600
const row = (path: string, allocated: number): ItemRow => ({
  path, is_dir: true, allocated, logical: allocated, items: 9, last_changed: NOW - 400 * 86400, is_link: false, is_hard_linked: false, is_cloud_only: false,
})
export const tiles: Tile[] = [
  { path: 'C:\\', name: 'C:\\', x: 0, y: 0, w: 1000, h: 600, depth: 0, is_dir: true, expanded: true, allocated: 100 * GB, age: 'recent' },
  { path: 'C:\\Users', name: 'Users', x: 0, y: 0, w: 600, h: 600, depth: 1, is_dir: true, expanded: true, allocated: 60 * GB, age: 'recent' },
  { path: 'C:\\Users\\vm.vhdx', name: 'vm.vhdx', x: 10, y: 20, w: 580, h: 280, depth: 2, is_dir: false, expanded: false, allocated: 30 * GB, age: 'year' },
  { path: 'C:\\Users\\node_modules', name: 'node_modules', x: 10, y: 310, w: 580, h: 280, depth: 2, is_dir: true, expanded: false, allocated: 30 * GB, age: 'half_year' },
  { path: 'C:\\Windows', name: 'Windows', x: 600, y: 0, w: 400, h: 600, depth: 1, is_dir: true, expanded: false, allocated: 40 * GB, age: 'months' },
]
export const cart: CartItem[] = [
  { id: '1', path: 'C:\\work\\app\\node_modules', is_dir: true, allocated: 2 * GB, reason: 'Project unchanged for a year', added_by: 'claude', state: 'waiting', note: null },
  { id: '2', path: 'C:\\Downloads\\old.iso', is_dir: false, allocated: 4 * GB, reason: 'Added from the map', added_by: 'person', state: 'waiting', note: null },
]
const report: CleanupReport = {
  outcomes: [{ path: 'C:\\work\\app\\node_modules', status: 'removed', allocated: 2 * GB, note: null }],
  free_before: 18 * GB, free_after: 19 * GB, waiting_in_bin: 0,
}

/** Sample data for tests and for running the interface without the app. */
export function fakeApi(overrides: Partial<Api> = {}): Api & { emit(event: AppEvent): void } {
  const handlers = new Set<(e: AppEvent) => void>()
  return {
    overview: async () => ({ drives: [{ drive: 'C:', file_system: 'NTFS', total: 141 * GB, free: 18 * GB }], scanned_at: NOW, reclaimable: 14.2 * GB }),
    startScan: async () => {},
    treemap: async () => tiles,
    children: async () => [row('C:\\Users', 60 * GB), row('C:\\Windows', 40 * GB)],
    search: async () => [row('C:\\Users', 60 * GB)],
    findings: async () => [
      { recipe_id: 'node-modules', name: 'Old project packages', summary: 'Installed packages. They install again when needed.', restore: 'Run npm install', tier: 'review', items: [row('C:\\work\\app\\node_modules', 2 * GB), row('C:\\work\\site\\node_modules', GB)], allocated: 3 * GB },
      { recipe_id: 'npm-cache', name: 'npm download cache', summary: 'Downloaded packages. They download again when needed.', restore: 'Automatic', tier: 'safe', items: [row('C:\\npm-cache', 1.5 * GB)], allocated: 1.5 * GB },
    ],
    cart: async () => cart,
    addToCart: async () => [],
    decline: async () => {},
    approve: async () => report,
    cleanSafe: async () => ({ ...report, free_after: 19.5 * GB }),
    waitingInBin: async () => ({ count: 0, allocated: 0 }),
    freeWaitingSpace: async () => report,
    history: async () => [
      { id: 'a', at: NOW, path: 'C:\\old', allocated: GB, asked_by: 'claude', method: 'recycle_bin', status: 'removed', note: null, recipe_id: null },
      { id: 'b', at: NOW, path: 'C:\\busy', allocated: GB, asked_by: 'person', method: 'permanent', status: 'failed', note: 'In use by Code', recipe_id: null },
    ],
    growth: async () => ({
      from: { id: 1, drive: 'C:', taken_at: NOW - 7 * 86400, used: 100 * GB }, to: { id: 2, drive: 'C:', taken_at: NOW, used: 103.4 * GB },
      rows: [{ path: 'C:\\Users\\dev\\vm', before: GB, after: 4.4 * GB }],
    }),
    settings: async () => ({
      hidden_from_ai: ['C:\\Users\\dev\\private'], disabled_recipes: ['pip-cache'],
      safe_recipes: [{ id: 'npm-cache', name: 'npm download cache', summary: 'Downloaded packages.' }, { id: 'pip-cache', name: 'pip download cache', summary: 'Downloaded packages.' }],
    }),
    setHiddenFromAi: async () => {},
    setDisabledRecipes: async () => {},
    connectClaude: async () => ({ command: 'claude mcp add --scope user space-saver -- space-saver mcp', config: '{ "mcpServers": { "space-saver": { "command": "space-saver", "args": ["mcp"] } } }' }),
    confirmConnectClaude: async () => {},
    claudeApps: async () => ({ code: { found: true, connected: false }, desktop: { found: true, connected: false } }),
    connectClaudeDesktop: async () => {},
    chatSend: async () => {},
    chatStop: async () => {},
    chatReset: async () => {},
    setSeeThrough: async () => {},
    onEvent: (h) => { handlers.add(h); return () => handlers.delete(h) },
    emit: (e) => handlers.forEach((h) => h(e)),
    ...overrides,
  }
}
