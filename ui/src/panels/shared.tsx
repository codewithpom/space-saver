import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import type { CleanupReport, OutcomeStatus } from '../contracts'
import { count, size } from '../format'
import './panels.css'

/** Runs `load` on mount and whenever `deps` change or `reload` is called. Replies that arrive late are ignored. */
export function useLoad<T>(load: () => Promise<T>, deps: readonly unknown[]) {
  const [tick, setTick] = useState(0)
  const [state, setState] = useState<{ data: T | undefined; error: unknown; failed: boolean; loading: boolean }>({
    data: undefined, error: undefined, failed: false, loading: true,
  })
  useEffect(() => {
    let live = true
    load().then(
      (data) => { if (live) setState({ data, error: undefined, failed: false, loading: false }) },
      (error: unknown) => { if (live) setState((s) => ({ ...s, error, failed: true, loading: false })) },
    )
    return () => { live = false }
    // The caller lists every value that the load depends on.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tick, ...deps])
  const reload = useCallback(() => setTick((t) => t + 1), [])
  return { ...state, reload }
}

/** Text for a rejection. The app sends `{ code, message }`. */
export function messageOf(e: unknown): string {
  if (typeof e === 'object' && e !== null && 'message' in e && typeof e.message === 'string') return e.message
  return 'Something went wrong. Try again.'
}

export function codeOf(e: unknown): string | undefined {
  if (typeof e === 'object' && e !== null && 'code' in e && typeof e.code === 'string') return e.code
  return undefined
}

/** Keeps the start and the end of a long path, so the file name stays visible. */
export function cutMiddle(path: string, max = 40): string {
  if (path.length <= max) return path
  const keep = max - 1
  const head = Math.ceil(keep / 2)
  const tail = Math.floor(keep / 2)
  return `${path.slice(0, head)}…${path.slice(path.length - tail)}`
}

export function PanelHeader({ title, back }: { title: string; back?: { label: string; onClick: () => void } }) {
  return (
    <header className="panel-header">
      <h2>{title}</h2>
      {back && <button type="button" className="link" onClick={back.onClick}>{back.label}</button>}
    </header>
  )
}

/** A confirmation with role alertdialog. Focus starts on Cancel, stays inside, and returns to the opener. */
export function Confirm({ title, children, confirmLabel, onConfirm, onCancel }: {
  title: string; children: ReactNode; confirmLabel: string; onConfirm: () => void; onCancel: () => void
}) {
  const box = useRef<HTMLDivElement>(null)
  const titleId = useId()
  const bodyId = useId()

  useEffect(() => {
    const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null
    box.current?.querySelector<HTMLButtonElement>('button[data-initial]')?.focus()
    return () => { opener?.focus() }
  }, [])

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.stopPropagation()
      onCancel()
      return
    }
    if (e.key !== 'Tab' || !box.current) return
    const buttons = box.current.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')
    const first = buttons[0]
    const last = buttons[buttons.length - 1]
    if (!first || !last) return
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault()
      last.focus()
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault()
      first.focus()
    }
  }

  return (
    <div ref={box} role="alertdialog" aria-modal="true" aria-labelledby={titleId} aria-describedby={bodyId} className="confirm" onKeyDown={onKeyDown}>
      <p id={titleId} className="confirm-title">{title}</p>
      <div id={bodyId} className="confirm-body">{children}</div>
      <div className="actions">
        <button type="button" data-initial onClick={onCancel}>Cancel</button>
        <button type="button" className="filled" onClick={onConfirm}>{confirmLabel}</button>
      </div>
    </div>
  )
}

function outcomeLabel(status: OutcomeStatus): string {
  switch (status) {
    case 'skipped': return 'Skipped'
    case 'failed': return 'Failed'
    case 'changed': return 'Changed since it was approved, so it went back to the cart'
    default: return 'Not removed'
  }
}

/** Measured space first, then what waits in the Recycle Bin, then what was not removed and why. */
export function ReportView({ report, seconds }: { report: CleanupReport; seconds?: number }) {
  const freed = Math.max(0, report.free_after - report.free_before)
  const notRemoved = report.outcomes.filter((o) => o.status === 'skipped' || o.status === 'failed' || o.status === 'changed')
  return (
    <div className="report" role="status">
      <p className="freed">
        {freed === 0 && report.waiting_in_bin > 0
          ? 'Moved to Recycle Bin'
          : `Freed ${size(freed)}${seconds === undefined ? '' : ` in ${Math.max(1, Math.round(seconds))} s`}`}
      </p>
      {report.waiting_in_bin > 0 && <p>{`${size(report.waiting_in_bin)} waiting in Recycle Bin`}</p>}
      {notRemoved.length > 0 && (
        <>
          <p className="problem">{`${count(notRemoved.length, 'item')} not removed`}</p>
          <ul className="panel-list">
            {notRemoved.map((o, i) => (
              <li key={`${o.path}-${i}`} title={o.path}>
                {`${cutMiddle(o.path)}: ${outcomeLabel(o.status)}${o.note ? `. ${o.note}` : ''}`}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  )
}
