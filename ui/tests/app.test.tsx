import { act, cleanup, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { App } from '../src/app'
import type { Api } from '../src/contracts'
import { fakeApi, GB } from '../src/fakeApi'

const show = async (overrides: Partial<Api> = {}) => {
  const api = fakeApi(overrides)
  await act(async () => { render(<App api={api} />) })
  return { api, user: userEvent.setup() }
}
const unscanned = async () => ({ drives: [{ drive: 'C:', file_system: 'NTFS', total: 141 * GB, free: 18 * GB }, { drive: 'D:', file_system: 'NTFS', total: 89 * GB, free: 39 * GB }], scanned_at: null, reclaimable: 0 })

describe('App', () => {
  it('starts with the first run screen and scans the chosen drive', async () => {
    const startScan = vi.fn(async () => {})
    const { user } = await show({ overview: unscanned, startScan })
    await user.click(screen.getByRole('button', { name: 'Scan with admin rights' }))
    expect(startScan).toHaveBeenCalledWith('C:', true)
  })
  it('shows scan progress, then the map', async () => {
    let scanned = false
    const { api } = await show({ overview: async () => ({ ...(await unscanned()), scanned_at: scanned ? 1 : null }) })
    act(() => api.emit({ type: 'scan_started', root: 'C:\\', method: 'folder_walk' }))
    act(() => api.emit({ type: 'scan_progress', files: 120000, bytes: 5 * GB }))
    expect(screen.getByText(/120,000 files/)).toBeInTheDocument()
    expect(screen.getByText(/slower scan/i)).toBeInTheDocument()
    // 5 GB read of the 123 GB in use
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '4')
    scanned = true
    await act(async () => api.emit({ type: 'scan_finished', at: 1 }))
    expect(screen.queryByText(/120,000 files/)).toBeNull()
    expect(screen.getByText(/can be freed/i)).toBeInTheDocument()
  })
  it('shows how far a cleanup is, whichever panel is open, until it ends', async () => {
    const { api, user } = await show()
    const bar = () => screen.queryByRole('progressbar', { name: 'Cleanup progress' })
    expect(bar()).toBeNull()
    act(() => api.emit({ type: 'cleanup_progress', progress: { done: 1, total: 3, freed: GB, expected: 4 * GB, active: ['C:\\x\\npm-cache'] } }))
    expect(bar()).toHaveAttribute('aria-valuenow', '25')
    expect(screen.getByText(/1 GB of 4 GB/)).toBeInTheDocument()
    expect(screen.getByText(/1 of 3/)).toBeInTheDocument()
    expect(screen.getByText(/npm-cache/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'History' }))
    expect(bar()).toBeInTheDocument()
    // Going to the Recycle Bin frees nothing, so items are counted instead.
    act(() => api.emit({ type: 'cleanup_progress', progress: { done: 1, total: 2, freed: 0, expected: 0, active: [] } }))
    expect(bar()).toHaveAttribute('aria-valuenow', '50')
    act(() => api.emit({ type: 'cleanup_progress', progress: null }))
    expect(bar()).toBeNull()
  })
  it('colors the map by kind of file, or by age, and explains the colors', async () => {
    const { user } = await show()
    const legend = () => screen.getByRole('list', { name: 'Map colors' })
    expect(within(legend()).getByText('Media')).toBeInTheDocument()
    await user.click(screen.getByRole('radio', { name: 'Age' }))
    expect(within(legend()).getByText('Over a year')).toBeInTheDocument()
    expect(within(legend()).queryByText('Media')).toBeNull()
  })
  it('answers questions in the side panel, as Claude writes', async () => {
    let finish = () => {}
    const chatSend = vi.fn(() => new Promise<void>((ok) => { finish = ok }))
    const chatStop = vi.fn(async () => {})
    const { api, user } = await show({ chatSend, chatStop })
    await user.click(screen.getByRole('button', { name: 'Ask Claude' }))
    const box = screen.getByRole('textbox', { name: 'Ask Claude' })
    await user.type(box, 'What can go?{Enter}')
    expect(chatSend).toHaveBeenCalledWith('What can go?')
    expect(box).toHaveValue('')
    act(() => api.emit({ type: 'chat_tool', name: 'find_junk' }))
    expect(screen.getByText(/looking for things to clean/i)).toBeInTheDocument()
    act(() => api.emit({ type: 'chat_text', text: 'Your **npm cache** ' }))
    act(() => api.emit({ type: 'chat_text', text: 'can go. <img src=x>' }))
    const log = screen.getByRole('log')
    expect(log).toHaveTextContent('What can go?')
    expect(log).toHaveTextContent('Your npm cache can go. <img src=x>')
    expect(within(log).getByText('npm cache').tagName).toBe('STRONG')
    expect(log.querySelector('img')).toBeNull()
    await user.type(box, 'And?{Enter}')
    expect(chatSend).toHaveBeenCalledOnce()
    await user.click(screen.getByRole('button', { name: 'Stop' }))
    expect(chatStop).toHaveBeenCalledOnce()
    await act(async () => finish())
    expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull()
    // The conversation is still there after looking at another panel.
    await user.click(screen.getByRole('button', { name: 'History' }))
    await user.click(screen.getByRole('button', { name: 'Ask Claude' }))
    expect(screen.getByRole('log')).toHaveTextContent('What can go?')
  })
  it('says why Claude could not answer', async () => {
    const { user } = await show({ chatSend: async () => { throw { code: 'other', message: 'Please run /login' } } })
    await user.click(screen.getByRole('button', { name: 'Ask Claude' }))
    await user.type(screen.getByRole('textbox', { name: 'Ask Claude' }), 'hi{Enter}')
    expect(await screen.findByRole('alert')).toHaveTextContent('Please run /login')
  })
  it('keeps the chosen look', async () => {
    localStorage.clear()
    const setSeeThrough = vi.fn(async () => {})
    const { user } = await show({ setSeeThrough })
    await user.click(screen.getByRole('button', { name: 'Appearance' }))
    await user.click(screen.getByRole('radio', { name: 'Ocean' }))
    await user.click(screen.getByRole('radio', { name: 'Color only' }))
    expect(document.documentElement).toHaveAttribute('data-look', 'ocean')
    expect(setSeeThrough).toHaveBeenLastCalledWith(false)
    cleanup()
    document.documentElement.removeAttribute('data-look')
    await show()
    expect(document.documentElement).toHaveAttribute('data-look', 'ocean')
    localStorage.clear()
  })
  it('stands still behind the glass while the window moves', async () => {
    const { api } = await show()
    act(() => api.emit({ type: 'window_moving', moving: true }))
    expect(document.documentElement).toHaveClass('moving')
    act(() => api.emit({ type: 'window_moving', moving: false }))
    expect(document.documentElement).not.toHaveClass('moving')
  })
  it('explains a failed scan and offers another', async () => {
    const { api } = await show()
    act(() => api.emit({ type: 'scan_failed', message: 'Administrator permission was declined.' }))
    expect(screen.getByRole('alert')).toHaveTextContent('Administrator permission was declined.')
    expect(within(screen.getByRole('alert')).getByRole('button', { name: 'Scan without admin rights' })).toBeInTheDocument()
  })
  it('shows free space and where you are, and goes back up', async () => {
    const treemap = vi.fn(fakeApi().treemap)
    const { user } = await show({ treemap })
    expect(screen.getByText('18 GB free')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /open users/i }))
    expect(treemap.mock.lastCall![0]).toBe('C:\\Users')
    const path = screen.getByRole('navigation', { name: 'Location' })
    await user.click(within(path).getByRole('button', { name: 'C:' }))
    expect(treemap.mock.lastCall![0]).toBe('C:\\')
  })
  it('switches panels', async () => {
    const { user } = await show()
    await user.click(screen.getByRole('button', { name: 'Review 2 items' }))
    expect(screen.getByRole('button', { name: /^Move 2 items/ })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Back to findings' }))
    for (const [button, heading] of [['What grew', /what grew/i], ['History', /history/i], ['Connect Claude', /connect claude/i]] as const) {
      await user.click(screen.getByRole('button', { name: button }))
      expect(screen.getByRole('heading', { name: heading })).toBeInTheDocument()
      await user.click(screen.getByRole('button', { name: 'Back to findings' }))
    }
  })
  it('selecting on the map adds to the cart, again removes it', async () => {
    const api = fakeApi()
    const [add, decline] = [vi.fn(api.addToCart), vi.fn(api.decline)]
    const { user } = await show({ addToCart: add, decline, children: async () => [{ path: 'C:\\work\\app\\node_modules', is_dir: true, allocated: 2 * GB, logical: 0, items: 1, last_changed: null, is_link: false, is_hard_linked: false, is_cloud_only: false }, { path: 'C:\\new', is_dir: true, allocated: GB, logical: 0, items: 1, last_changed: null, is_link: false, is_hard_linked: false, is_cloud_only: false }] })
    await user.click(screen.getByRole('checkbox', { name: /new/i }))
    expect(add).toHaveBeenCalledWith([{ path: 'C:\\new', reason: 'Added from the map' }])
    await user.click(screen.getByRole('checkbox', { name: /node_modules/i }))
    expect(decline).toHaveBeenCalledWith('1')
  })
  it('says why something cannot be added', async () => {
    const { user } = await show({ addToCart: async () => [{ path: 'C:\\Windows', reason: 'It is a protected place.' }] })
    await user.click(screen.getByRole('checkbox', { name: /windows/i }))
    expect(await screen.findByText(/It is a protected place/)).toBeInTheDocument()
  })
  it('searches with Ctrl+F and jumps to a result', async () => {
    const treemap = vi.fn(fakeApi().treemap)
    const { user } = await show({ treemap })
    await user.keyboard('{Control>}f{/Control}')
    const box = screen.getByRole('searchbox')
    expect(box).toHaveFocus()
    await user.type(box, 'users')
    await user.click(await screen.findByRole('option', { name: /Users/ }))
    expect(treemap.mock.lastCall![0]).toBe('C:\\Users')
  })
  it('hides and shows the side panel', async () => {
    const { user } = await show()
    await user.click(screen.getByRole('button', { name: 'Hide panel' }))
    expect(screen.queryByText(/can be freed/i)).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Show panel' }))
    expect(screen.getByText(/can be freed/i)).toBeInTheDocument()
  })
})
