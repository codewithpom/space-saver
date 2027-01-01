import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type { Api, AppEvent } from '../contracts'

/** The real app. One listener feeds every handler, so they all hear events in order. */
export function tauriApi(): Api {
  const handlers = new Set<(event: AppEvent) => void>()
  void listen<AppEvent>('app-event', ({ payload }) => handlers.forEach((h) => h(payload)))
  return {
    overview: () => invoke('overview'),
    startScan: (drive, asAdmin) => invoke('start_scan', { drive, asAdmin }),
    treemap: (root, width, height) => invoke('treemap', { root, width, height }),
    children: (path) => invoke('children', { path }),
    search: (text) => invoke('search', { text }),
    findings: () => invoke('findings'),
    cart: () => invoke('cart'),
    addToCart: (items) => invoke('add_to_cart', { items }),
    decline: (id) => invoke('decline', { id }),
    approve: (items) => invoke('approve', { items }),
    cleanSafe: (recipeIds) => invoke('clean_safe', { recipeIds }),
    waitingInBin: () => invoke('waiting_in_bin'),
    freeWaitingSpace: () => invoke('free_waiting_space'),
    history: () => invoke('history'),
    growth: (drive, sinceDays) => invoke('growth', { drive, sinceDays }),
    settings: () => invoke('settings'),
    setHiddenFromAi: (folders) => invoke('set_hidden_from_ai', { folders }),
    setDisabledRecipes: (ids) => invoke('set_disabled_recipes', { ids }),
    connectClaude: () => invoke('connect_claude'),
    confirmConnectClaude: () => invoke('confirm_connect_claude'),
    claudeApps: () => invoke('claude_apps'),
    connectClaudeDesktop: () => invoke('connect_claude_desktop'),
    chatSend: (text) => invoke('chat_send', { text }),
    chatStop: () => invoke('chat_stop'),
    chatReset: () => invoke('chat_reset'),
    setSeeThrough: (on) => invoke('set_see_through', { on }),
    onEvent: (handler) => {
      handlers.add(handler)
      return () => { handlers.delete(handler) }
    },
  }
}
