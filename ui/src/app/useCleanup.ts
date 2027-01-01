import { useEffect, useMemo, useRef, useState } from 'react'
import type { Api, CleanupProgress, CleanupReport } from '../contracts'

export interface Running { progress: CleanupProgress; since: number }
export type Result =
  | { report: CleanupReport; seconds: number }
  /** A run that someone else asked for, so only its progress is known. */
  | { last: CleanupProgress; seconds: number }

/** Follows cleanups. The returned `api` also keeps the report of each one this window starts. */
export function useCleanup(api: Api) {
  const [running, setRunning] = useState<Running | null>(null)
  const [result, setResult] = useState<Result | null>(null)
  const run = useRef<{ since: number; last: CleanupProgress } | null>(null)
  const reported = useRef(false)

  useEffect(() => api.onEvent((event) => {
    if (event.type !== 'cleanup_progress') return
    const { progress } = event
    if (progress) {
      if (!run.current) {
        reported.current = false
        setResult(null)
      }
      run.current = { since: run.current?.since ?? performance.now(), last: progress }
      setRunning({ progress, since: run.current.since })
    } else {
      const ended = run.current
      run.current = null
      setRunning(null)
      if (ended && !reported.current) setResult({ last: ended.last, seconds: (performance.now() - ended.since) / 1000 })
    }
  }), [api])

  const tracked = useMemo<Api>(() => {
    const keep = async (call: () => Promise<CleanupReport>) => {
      const since = performance.now()
      reported.current = false
      setResult(null)
      const report = await call()
      reported.current = true
      setResult({ report, seconds: (performance.now() - since) / 1000 })
      return report
    }
    return {
      ...api,
      approve: (items) => keep(() => api.approve(items)),
      cleanSafe: (ids) => keep(() => api.cleanSafe(ids)),
      freeWaitingSpace: () => keep(() => api.freeWaitingSpace()),
    }
  }, [api])

  return { api: tracked, running, result, dismiss: () => setResult(null) }
}
