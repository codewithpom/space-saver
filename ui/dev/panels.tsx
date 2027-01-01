// Preview of every panel with sample data. Open /dev/panels.html while `npm run dev` is running.
import type { ReactNode } from 'react'
import { createRoot } from 'react-dom/client'
import { fakeApi, GB } from '../src/fakeApi'
import { CartPanel, ConnectClaude, FindingsPanel, FirstRun, GrowthPanel, HistoryPanel } from '../src/panels'
import '../src/tokens.css'

const api = fakeApi({ waitingInBin: async () => ({ count: 3, allocated: 2 * GB }) })
const no = () => {}
const Box = ({ children }: { children: ReactNode }) => <div className="glass" style={{ width: 340, padding: 16 }}>{children}</div>
createRoot(document.getElementById('root')!).render(
  <div style={{ display: 'flex', flexWrap: 'wrap', gap: 20, padding: 20, alignItems: 'flex-start', background: 'linear-gradient(90deg,#27455e,#cfe6f2)' }}>
    <Box><FindingsPanel api={api} onHighlight={no} onOpenCart={no} /></Box>
    <Box><CartPanel api={api} onClose={no} /></Box>
    <Box><HistoryPanel api={api} onClose={no} /></Box>
    <Box><GrowthPanel api={api} drive="C:" onHighlight={no} onClose={no} /></Box>
    <Box><FirstRun api={api} onScan={no} /></Box>
    <Box><ConnectClaude api={api} onClose={no} /></Box>
  </div>,
)
