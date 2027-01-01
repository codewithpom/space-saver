import type { CleanupProgress } from '../contracts'
import { baseName, count, size } from '../format'
import { ReportView } from '../panels/shared'
import type { Result, Running } from './useCleanup'

function duration(seconds: number): string {
  const s = Math.max(1, Math.round(seconds))
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`
}

function fraction({ done, total, freed, expected }: CleanupProgress): number {
  const raw = expected > 0 ? freed / expected : total > 0 ? done / total : 0
  return total > 0 && done >= total ? 1 : Math.min(0.99, Math.max(0, raw))
}

/** Shows the cleanup in progress, then its result. It floats over the map and blocks nothing. */
export function CleanupDock({ running, result, onDismiss }: { running: Running | null; result: Result | null; onDismiss: () => void }) {
  if (running) {
    const { progress, since } = running
    const part = fraction(progress)
    const percent = Math.floor(part * 100)
    const elapsed = (performance.now() - since) / 1000
    const left = elapsed >= 2 && part >= 0.05 && part < 1 ? (elapsed * (1 - part)) / part : null
    const active = progress.active[0]
    return (
      <div className="dock">
        <div className="dock-line">
          <strong>{active ? `Removing ${baseName(active)}` : 'Cleaning up'}</strong>
          <span>{`${percent}%`}</span>
        </div>
        <div className="dock-bar" role="progressbar" aria-label="Cleanup progress" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}>
          <div style={{ transform: `scaleX(${part})` }} />
        </div>
        <div className="dock-line dock-meta">
          {progress.expected > 0 && <span>{`${size(progress.freed)} of ${size(progress.expected)}`}</span>}
          <span>{`${progress.done} of ${count(progress.total, 'item')}`}</span>
          {left !== null && <span>{`About ${duration(left)} left`}</span>}
        </div>
      </div>
    )
  }
  if (!result) return null
  return (
    <div className="dock">
      {'report' in result ? (
        <ReportView report={result.report} seconds={result.seconds} />
      ) : (
        <div className="report" role="status">
          <p className="freed">
            {result.last.freed > 0
              ? `Freed ${size(result.last.freed)} in ${duration(result.seconds)}`
              : `Cleanup ended: ${result.last.done} of ${count(result.last.total, 'item')} in ${duration(result.seconds)}`}
          </p>
        </div>
      )}
      <button type="button" className="dock-dismiss" onClick={onDismiss}>Dismiss</button>
    </div>
  )
}
