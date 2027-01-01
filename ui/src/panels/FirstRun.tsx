import type { Api } from '../contracts'
import { SafeCleanups } from './SafeCleanups'

export interface FirstRunProps {
  api: Api
  onScan: (asAdmin: boolean) => void
}

export function FirstRun({ api, onScan }: FirstRunProps) {
  return (
    <section className="panel first-run" aria-labelledby="first-run-title">
      <h2 id="first-run-title">Before the first scan</h2>
      <p>Windows hides some folders from normal apps. With admin rights, the scan can read all of them.</p>
      <p>Without admin rights, space-saver can only read folders your account can open. The scan is slower and may miss some space.</p>
      <SafeCleanups api={api} note="These caches rebuild themselves. You, or Claude once connected, can clean them without approving each file." />
      <div className="actions-col">
        <button type="button" className="filled" onClick={() => onScan(true)}>Scan with admin rights</button>
        <button type="button" onClick={() => onScan(false)}>Scan without</button>
      </div>
    </section>
  )
}
