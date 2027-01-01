// Mirrors crates/contracts. Field names match the Rust side exactly.
export type Tier = 'safe' | 'review' | 'protected'
export type Actor = 'person' | 'claude'
export type Age = 'recent' | 'months' | 'half_year' | 'year'
export type CartState = 'waiting' | 'declined' | 'changed' | 'removed' | 'skipped' | 'failed'
export type OutcomeStatus = 'started' | 'removed' | 'skipped' | 'changed' | 'failed'

export interface DriveInfo { drive: string; file_system: string; total: number; free: number }
export interface Overview { drives: DriveInfo[]; scanned_at: number | null; reclaimable: number }
export interface ItemRow {
  path: string; is_dir: boolean; allocated: number; logical: number; items: number; last_changed: number | null
  is_link: boolean; is_hard_linked: boolean; is_cloud_only: boolean
}
export interface Tile {
  path: string; name: string; x: number; y: number; w: number; h: number; depth: number
  is_dir: boolean; expanded: boolean; allocated: number; age: Age
}
export interface Finding { recipe_id: string; name: string; summary: string; restore: string; tier: Tier; items: ItemRow[]; allocated: number }
export interface CartItem { id: string; path: string; is_dir: boolean; allocated: number; reason: string; added_by: Actor; state: CartState; note: string | null }
export interface Outcome { path: string; status: OutcomeStatus; allocated: number; note: string | null }
export interface CleanupReport { outcomes: Outcome[]; free_before: number; free_after: number; waiting_in_bin: number }
/** `expected` is 0 when everything goes to the Recycle Bin. `active` holds the paths being removed right now. */
export interface CleanupProgress { done: number; total: number; freed: number; expected: number; active: string[] }
export interface HistoryEntry {
  id: string; at: number; path: string; allocated: number; asked_by: Actor
  method: 'recycle_bin' | 'permanent' | 'command'; status: OutcomeStatus; note: string | null; recipe_id: string | null
}
export interface SnapshotInfo { id: number; drive: string; taken_at: number; used: number }
export interface GrowthReport { from: SnapshotInfo; to: SnapshotInfo; rows: { path: string; before: number; after: number }[] }
export interface Refusal { path: string; reason: string }
export interface Approval { item_id: string; permanent: boolean }

export type AppEvent =
  | { type: 'scan_started'; root: string; method: 'mft' | 'folder_walk' }
  | { type: 'scan_progress'; files: number; bytes: number }
  | { type: 'scan_finished'; at: number }
  | { type: 'scan_failed'; message: string }
  | { type: 'disk_changed' }
  | { type: 'cart_changed' }
  | { type: 'item_removed'; path: string }
  /** `null` when the run has ended. */
  | { type: 'cleanup_progress'; progress: CleanupProgress | null }
  | { type: 'claude_active'; what: string | null }
  /** The next piece of Claude's answer in the chat. */
  | { type: 'chat_text'; text: string }
  /** The MCP tool Claude is using for the chat, such as `find_junk`. */
  | { type: 'chat_tool'; name: string }
  /** The person started or stopped dragging or resizing the window. */
  | { type: 'window_moving'; moving: boolean }

/** What is installed, and whether it already has Space Saver's tools. */
export interface ClaudeApps { code: { found: boolean; connected: boolean }; desktop: { found: boolean; connected: boolean } }

export interface Settings {
  hidden_from_ai: string[]
  disabled_recipes: string[]
  /** Every Safe recipe, including those switched off. */
  safe_recipes: { id: string; name: string; summary: string }[]
}

/** Everything the interface can ask for. Rejections are `{ code, message }`. */
export interface Api {
  overview(): Promise<Overview>
  startScan(drive: string, asAdmin: boolean): Promise<void>
  treemap(root: string, width: number, height: number): Promise<Tile[]>
  children(path: string): Promise<ItemRow[]>
  search(text: string): Promise<ItemRow[]>
  findings(): Promise<Finding[]>
  cart(): Promise<CartItem[]>
  addToCart(items: { path: string; reason: string }[]): Promise<Refusal[]>
  decline(id: string): Promise<void>
  approve(items: Approval[]): Promise<CleanupReport>
  cleanSafe(recipeIds: string[]): Promise<CleanupReport>
  waitingInBin(): Promise<{ count: number; allocated: number }>
  freeWaitingSpace(): Promise<CleanupReport>
  history(): Promise<HistoryEntry[]>
  growth(drive: string, sinceDays: number): Promise<GrowthReport>
  settings(): Promise<Settings>
  setHiddenFromAi(folders: string[]): Promise<void>
  setDisabledRecipes(ids: string[]): Promise<void>
  /** `config` is the JSON other MCP clients use. */
  connectClaude(): Promise<{ command: string; config: string }>
  confirmConnectClaude(): Promise<void>
  claudeApps(): Promise<ClaudeApps>
  /** Adds Space Saver to the desktop app's settings file. It takes effect after Claude restarts. */
  connectClaudeDesktop(): Promise<void>
  /** Resolves when the answer is complete; the text arrives as `chat_text` events. Remembers the conversation. */
  chatSend(text: string): Promise<void>
  /** Ends the running answer. What was said so far stays. */
  chatStop(): Promise<void>
  /** Starts a new conversation. */
  chatReset(): Promise<void>
  /** Whether Windows shows the blurred desktop behind the window. */
  setSeeThrough(on: boolean): Promise<void>
  onEvent(handler: (event: AppEvent) => void): () => void
}
