import { useSyncExternalStore } from 'react'
import type { Api, CleanupReport } from '../contracts'
import { messageOf } from './shared'

export interface CleanState {
  running: readonly string[]
  queued: readonly string[]
  report: CleanupReport | null
  error: string | null
  /** Counts finished runs, so that lists can reload after each. */
  finished: number
}

interface Cleaner {
  get(): CleanState
  subscribe(listener: () => void): () => void
  clean(ids: string[]): void
  clear(): void
}

// Kept per api, not per panel: a queued cleanup must still run after the panel is switched.
const cleaners = new WeakMap<Api, Cleaner>()

function create(api: Api): Cleaner {
  let state: CleanState = { running: [], queued: [], report: null, error: null, finished: 0 }
  const listeners = new Set<() => void>()
  const set = (next: Partial<CleanState>) => {
    state = { ...state, ...next }
    listeners.forEach((l) => l())
  }
  const run = async (ids: readonly string[]) => {
    set({ running: ids, queued: [], error: null })
    try {
      set({ report: await api.cleanSafe([...ids]) })
    } catch (e) {
      set({ error: messageOf(e) })
    }
    set({ finished: state.finished + 1 })
    if (state.queued.length) void run(state.queued)
    else set({ running: [] })
  }
  return {
    get: () => state,
    subscribe(listener) {
      listeners.add(listener)
      return () => { listeners.delete(listener) }
    },
    clean(ids) {
      const fresh = ids.filter((id) => !state.running.includes(id) && !state.queued.includes(id))
      if (!fresh.length) return
      if (state.running.length) set({ queued: [...state.queued, ...fresh] })
      else {
        set({ report: null })
        void run(fresh)
      }
    },
    clear: () => set({ report: null, error: null }),
  }
}

export function useCleaner(api: Api) {
  let cleaner = cleaners.get(api)
  if (!cleaner) cleaners.set(api, (cleaner = create(api)))
  return { ...useSyncExternalStore(cleaner.subscribe, cleaner.get), clean: cleaner.clean, clear: cleaner.clear }
}
