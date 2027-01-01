import type { Api } from '../contracts'
import { baseName, day, size } from '../format'
import { PanelHeader, codeOf, cutMiddle, messageOf, useLoad } from './shared'

export interface GrowthPanelProps {
  api: Api
  drive: string
  onHighlight: (paths: string[]) => void
  onClose: () => void
}

const SINCE_DAYS = 7

export function GrowthPanel({ api, drive, onHighlight, onClose }: GrowthPanelProps) {
  const growth = useLoad(() => api.growth(drive, SINCE_DAYS), [api, drive])
  const rows = (growth.data?.rows ?? [])
    .map((r) => ({ ...r, delta: r.after - r.before }))
    .filter((r) => r.delta > 0)
    .sort((a, b) => b.delta - a.delta)

  return (
    <section className="panel growth" aria-label="What grew">
      <PanelHeader title="What grew" back={{ label: 'Back to findings', onClick: onClose }} />

      {growth.failed && codeOf(growth.error) === 'not_found' && (
        <p className="empty">Growth needs two scans on different days.</p>
      )}
      {growth.failed && codeOf(growth.error) !== 'not_found' && (
        <p role="alert" className="alert">{messageOf(growth.error)}</p>
      )}

      {growth.data && (
        <p className="muted">{`${growth.data.from.drive} from ${day(growth.data.from.taken_at)} to ${day(growth.data.to.taken_at)}`}</p>
      )}
      {growth.data && rows.length === 0 && <p className="empty">Nothing grew in that time.</p>}

      <ul className="panel-list">
        {rows.map((r) => (
          <li
            key={r.path}
            tabIndex={0}
            onMouseEnter={() => onHighlight([r.path])}
            onMouseLeave={() => onHighlight([])}
            onFocus={() => onHighlight([r.path])}
            onBlur={() => onHighlight([])}
          >
            <div className="row">
              <span className="strong">{baseName(r.path)}</span>
              <span>{`+${size(r.delta)}`}</span>
            </div>
            <p className="muted" title={r.path}>{cutMiddle(r.path)}</p>
          </li>
        ))}
      </ul>
    </section>
  )
}
