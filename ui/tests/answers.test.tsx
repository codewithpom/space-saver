import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it } from 'vitest'
import { App } from '../src/app'
import { Markdown } from '../src/app/Markdown'
import { fakeApi } from '../src/fakeApi'

describe('answers with a table', () => {
  it('shows each row as a card, without pipes', () => {
    const { container } = render(<Markdown text={'Here:\n| What | Size | Safe |\n|---|---:|---|\n| `npm-cache` | 3 GB | Yes |\n| Temp | 1 GB |  |\nDone.'} />)
    const cards = screen.getAllByRole('listitem')
    expect(cards).toHaveLength(2)
    expect(within(cards[0]!).getByText('npm-cache')).toBeInTheDocument()
    expect(cards[0]).toHaveTextContent('Size: 3 GB')
    expect(cards[0]).toHaveTextContent('Safe: Yes')
    expect(cards[1]).not.toHaveTextContent('Safe:')
    expect(container.textContent).not.toContain('|')
    expect(screen.getByText('Done.').tagName).toBe('P')
  })
})

describe('code inside bold', () => {
  it('is shown as code, without backticks', () => {
    const { container } = render(<Markdown text={'**`C:\\x\\.cargo`, 0.76 GB:** text'} />)
    expect(container.querySelector('strong code')).toHaveTextContent('C:\\x\\.cargo')
    expect(container.textContent).not.toContain('`')
  })
})

describe('the path in the top bar', () => {
  it('is left out at the top of a drive, where it would repeat the drive menu', async () => {
    await act(async () => { render(<App api={fakeApi()} />) })
    const path = screen.getByRole('navigation', { name: 'Location' })
    expect(within(path).queryByRole('button')).toBeNull()
    await userEvent.setup().click(screen.getByRole('button', { name: /open users/i }))
    expect(within(path).getByRole('button', { name: 'C:' })).toBeInTheDocument()
    expect(within(path).getByRole('button', { name: 'Users' })).toBeInTheDocument()
  })
})
