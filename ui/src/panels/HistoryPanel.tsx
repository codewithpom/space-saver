import type { Api, HistoryEntry, OutcomeStatus } from '../contracts'
import { day, size } from '../format'
import { PanelHeader, cutMiddle, messageOf, useLoad } from './shared'

export interface HistoryPanelProps {
  api: Api
  onClose: () => void
}

function statusLabel(h: HistoryEntry): string {
  const status: OutcomeStatus = h.status
  if (status === 'removed') {
    if (h.method === 'recycle_bin') return 'Moved to Recycle Bin'
    if (h.method === 'permanent') return 'Removed for good'
    return 'Cleaned by command'
  }
  switch (status) {
    case 'failed': return 'Failed'
    case 'skipped': return 'Skipped'
    case 'changed': return 'Changed since the scan'
    default: return 'Started'
  }
}

export function HistoryPanel({ api, onClose }: HistoryPanelProps) {
  const history = useLoad(() => api.history(), [api])
  const rows = history.data ?? []

  return (
    <section className="panel history" aria-label="History">
      <PanelHeader title="History" back={{ label: 'Back to findings', onClick: onClose }} />
      {history.failed && <p role="alert" className="alert">{messageOf(history.error)}</p>}
      {history.data && rows.length === 0 && <p className="empty">Nothing has been removed yet.</p>}

      <ul className="panel-list">
        {rows.map((h) => (
          <li key={h.id}>
            <p className="strong" title={h.path}>{cutMiddle(h.path)}</p>
            <p className="muted">
              <strong className={h.status === 'failed' ? 'problem' : undefined}>{statusLabel(h)}</strong>
              {h.note ? ` — ${h.note}` : ''}
            </p>
            <p className="muted">{`${size(h.allocated)} · ${h.asked_by === 'claude' ? 'Asked by Claude' : 'Asked by you'} · ${day(h.at)}`}</p>
            {h.status === 'removed' && h.method === 'recycle_bin' && (
              <p className="muted">Can be restored from the Recycle Bin.</p>
            )}
          </li>
        ))}
      </ul>
    </section>
  )
}
