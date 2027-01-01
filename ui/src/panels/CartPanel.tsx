import { useEffect, useRef, useState } from 'react'
import type { Api, Approval, CartItem, CleanupReport, CartState } from '../contracts'
import { count, size } from '../format'
import { Confirm, PanelHeader, ReportView, cutMiddle, messageOf, useLoad } from './shared'

export interface CartPanelProps {
  api: Api
  onClose: () => void
}

type Pending = { kind: 'item'; item: CartItem } | { kind: 'bin' } | null

function stateLabel(state: CartState): string {
  switch (state) {
    case 'changed': return 'Changed since it was added, so it was not removed'
    case 'removed': return 'Removed'
    case 'skipped': return 'Skipped'
    case 'failed': return 'Failed'
    default: return 'Waiting'
  }
}

export function CartPanel({ api, onClose }: CartPanelProps) {
  const cart = useLoad(() => api.cart(), [api])
  const bin = useLoad(() => api.waitingInBin(), [api])
  const { reload: reloadCart } = cart
  const { reload: reloadBin } = bin
  const [unticked, setUnticked] = useState<Set<string>>(() => new Set())
  const [progress, setProgress] = useState<string | null>(null)
  const [report, setReport] = useState<CleanupReport | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState<Pending>(null)
  const busy = useRef(false)

  useEffect(() => api.onEvent((event) => {
    if (event.type === 'cart_changed') {
      reloadCart()
      reloadBin()
    }
  }), [api, reloadCart, reloadBin])

  const items = (cart.data ?? []).filter((i) => i.state !== 'declined')
  const waitingItems = items.filter((i) => i.state === 'waiting')
  const chosen = waitingItems.filter((i) => !unticked.has(i.id))

  const run = async (text: string, action: () => Promise<CleanupReport>) => {
    if (busy.current) return
    busy.current = true
    setProgress(text)
    setError(null)
    setReport(null)
    try {
      setReport(await action())
    } catch (e) {
      setError(messageOf(e))
    } finally {
      busy.current = false
      setProgress(null)
      reloadCart()
      reloadBin()
    }
  }

  const recycleChosen = () => {
    const approvals: Approval[] = chosen.map((i) => ({ item_id: i.id, permanent: false }))
    void run(`Moving ${count(approvals.length, 'item')} to Recycle Bin…`, () => api.approve(approvals))
  }

  const removeForGood = (item: CartItem) => {
    void run('Removing for good…', () => api.approve([{ item_id: item.id, permanent: true }]))
  }

  const freeBin = () => {
    void run('Freeing space in Recycle Bin…', () => api.freeWaitingSpace())
  }

  const toggle = (id: string) => {
    setUnticked((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const keep = async (id: string) => {
    setError(null)
    try {
      await api.decline(id)
      setUnticked((prev) => { const next = new Set(prev); next.delete(id); return next })
      reloadCart()
    } catch (e) {
      setError(messageOf(e))
    }
  }

  const onConfirm = () => {
    const p = pending
    setPending(null)
    if (!p) return
    if (p.kind === 'item') removeForGood(p.item)
    else freeBin()
  }

  const binCount = bin.data?.count ?? 0
  const binBytes = bin.data?.allocated ?? 0

  return (
    <section className="panel cart" aria-label="Cart">
      <PanelHeader title="Cart" back={{ label: 'Back to findings', onClick: onClose }} />

      {cart.failed && <p role="alert" className="alert">{messageOf(cart.error)}</p>}
      {cart.data && items.length === 0 && <p className="empty">The cart is empty. Add items from the findings.</p>}

      <ul className="panel-list">
        {items.map((item) => {
          const isWaiting = item.state === 'waiting'
          return (
            <li key={item.id}>
              <div className="row">
                {isWaiting ? (
                  <label className="check">
                    <input type="checkbox" checked={!unticked.has(item.id)} onChange={() => toggle(item.id)} />
                    <span title={item.path}>{cutMiddle(item.path)}</span>
                  </label>
                ) : (
                  <span title={item.path}>{cutMiddle(item.path)}</span>
                )}
                <span>{size(item.allocated)}</span>
              </div>
              <p className="muted">
                {item.added_by === 'claude' && <span className="from-claude">✦ From Claude </span>}
                {item.reason}
              </p>
              {isWaiting ? (
                <div className="actions">
                  <button type="button" onClick={() => void keep(item.id)}>Keep it</button>
                  <button type="button" onClick={() => setPending({ kind: 'item', item })}>Remove for good</button>
                </div>
              ) : (
                <p className="muted">{`${stateLabel(item.state)}${item.note ? `. ${item.note}` : ''}`}</p>
              )}
            </li>
          )
        })}
      </ul>

      {!report && binCount > 0 && <p>{`${size(binBytes)} waiting in Recycle Bin`}</p>}
      {binCount > 0 && (
        <button type="button" disabled={progress !== null} onClick={() => setPending({ kind: 'bin' })}>Free this space now</button>
      )}

      <button
        type="button"
        className="primary"
        disabled={chosen.length === 0 || progress !== null}
        onClick={recycleChosen}
      >
        {`Move ${count(chosen.length, 'item')} to Recycle Bin`}
      </button>

      {progress && <p role="status" className="muted">{progress}</p>}
      {report && <ReportView report={report} />}
      {error && <p role="alert" className="alert">{error}</p>}

      {pending?.kind === 'item' && (
        <Confirm
          title={`Remove ${cutMiddle(pending.item.path)} for good?`}
          confirmLabel="Remove for good"
          onConfirm={onConfirm}
          onCancel={() => setPending(null)}
        >
          <p>{`It is deleted from the disk and can't be undone.`}</p>
        </Confirm>
      )}
      {pending?.kind === 'bin' && (
        <Confirm
          title="Free this space now?"
          confirmLabel="Remove for good"
          onConfirm={onConfirm}
          onCancel={() => setPending(null)}
        >
          <p>{`This permanently removes ${count(binCount, 'item')} from the Recycle Bin. They can't be undone.`}</p>
        </Confirm>
      )}
    </section>
  )
}
