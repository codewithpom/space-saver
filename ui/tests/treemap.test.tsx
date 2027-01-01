import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { fakeApi, tiles } from '../src/fakeApi'
import { Treemap, hitTest, meltStep, nextTile, tileColors } from '../src/treemap'

const t = (path: string) => tiles.find((x) => x.path === path)!

describe('drawing rules', () => {
  it('finds the deepest tile under the pointer', () => {
    expect(hitTest(tiles, 100, 100)?.name).toBe('vm.vhdx')
    expect(hitTest(tiles, 5, 5)?.name).toBe('Users')
    expect(hitTest(tiles, 900, 100)?.name).toBe('Windows')
    expect(hitTest(tiles, 2000, 100)).toBeNull()
  })
  it('colors by age, and amber only when selected', () => {
    expect(tileColors('year', false)).toEqual({ fill: '#cfe6f2', label: '#13212e' })
    expect(tileColors('half_year', false)).toEqual({ fill: '#8dbbd3', label: '#13212e' })
    expect(tileColors('months', false)).toEqual({ fill: '#35617f', label: '#ffffff' })
    expect(tileColors('recent', false)).toEqual({ fill: '#27455e', label: '#ffffff' })
    for (const a of ['year', 'recent'] as const) expect(tileColors(a, true)).toEqual({ fill: '#f5b14c', label: '#13212e' })
  })
  it('moves to the nearest tile in a direction and stays put at the edge', () => {
    const open = tiles.filter((x) => !x.expanded)
    expect(nextTile(open, t('C:\\Users\\vm.vhdx'), 'down')?.name).toBe('node_modules')
    expect(nextTile(open, t('C:\\Users\\vm.vhdx'), 'right')?.name).toBe('Windows')
    expect(nextTile(open, t('C:\\Users\\vm.vhdx'), 'up')?.name).toBe('vm.vhdx')
  })
  it('melts removed tiles while the others flow to their new place', () => {
    const before = tiles.filter((x) => x.depth === 2)
    const after = [{ ...before[1]!, y: 20, h: 570 }]
    const start = meltStep(before, after, 0)
    expect(start.find((x) => x.path.endsWith('vhdx'))).toMatchObject({ opacity: 1 })
    expect(start.find((x) => x.path.endsWith('modules'))).toMatchObject({ y: 310, h: 280, opacity: 1 })
    const mid = meltStep(before, after, 0.5)
    expect(mid.find((x) => x.path.endsWith('vhdx'))!.opacity).toBeLessThan(1)
    expect(meltStep(before, after, 1)).toMatchObject([{ y: 20, h: 570, opacity: 1 }])
  })
})

const setup = async (props = {}) => {
  const api = fakeApi()
  const p = { api, root: 'C:\\', selected: new Set<string>(), highlighted: new Set<string>(), onOpen: vi.fn(), onUp: vi.fn(), onToggle: vi.fn(), listView: false, ...props }
  await act(async () => { render(<Treemap {...p} />) })
  return { ...p, user: userEvent.setup() }
}

describe('Treemap', () => {
  it('works from the keyboard and tells screen readers where it is', async () => {
    const p = await setup()
    const map = screen.getByRole('application', { name: /disk map/i })
    map.focus()
    await p.user.keyboard('{ArrowRight}')
    const status = screen.getByRole('status')
    expect(status).toHaveTextContent(/vm\.vhdx|node_modules|Windows/)
    expect(status).toHaveTextContent(/GB/)
    await p.user.keyboard(' ')
    expect(p.onToggle).toHaveBeenCalledOnce()
    await p.user.keyboard('{Backspace}')
    expect(p.onUp).toHaveBeenCalledOnce()
  })
  it('opens folders, not files', async () => {
    const p = await setup()
    const map = screen.getByRole('application')
    map.focus()
    for (let i = 0; i < 5; i++) await p.user.keyboard('{ArrowRight}')
    await p.user.keyboard('{Enter}')
    expect(p.onOpen).toHaveBeenCalledWith('C:\\Windows')
  })
  it('offers a list with the same actions', async () => {
    const p = await setup({ listView: true, selected: new Set(['C:\\Users']) })
    const tree = screen.getByRole('tree')
    const users = within(tree).getByRole('treeitem', { name: /Users.*60 GB/ })
    expect(users).toHaveAttribute('aria-selected', 'true')
    await p.user.click(within(users).getByRole('button', { name: /open users/i }))
    expect(p.onOpen).toHaveBeenCalledWith('C:\\Users')
    await p.user.click(within(users).getByRole('checkbox', { name: /users/i }))
    expect(p.onToggle).toHaveBeenCalledWith('C:\\Users')
  })
  it('falls back to the list when WebGL is missing', async () => {
    await setup()
    expect(screen.getByText(/can't draw the map/i)).toBeInTheDocument()
    expect(screen.getByRole('tree')).toBeInTheDocument()
  })
  it('says what went wrong when loading fails', async () => {
    await setup({ api: fakeApi({ treemap: async () => { throw { code: 'not_scanned', message: 'No scan yet. Scan a drive first.' } } }) })
    expect(screen.getByText('No scan yet. Scan a drive first.')).toBeInTheDocument()
  })
  it('reloads when the disk changes', async () => {
    const treemap = vi.fn(async () => tiles)
    const api = fakeApi({ treemap })
    await setup({ api })
    const n = treemap.mock.calls.length
    await act(async () => { api.emit({ type: 'disk_changed' }); await new Promise((r) => setTimeout(r, 400)) })
    expect(treemap.mock.calls.length).toBeGreaterThan(n)
  })
})
