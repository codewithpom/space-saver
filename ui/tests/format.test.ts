import { expect, it } from 'vitest'
import { baseName, count, size } from '../src/format'

it('formats sizes, names, and counts', () => {
  const MB = 1024 ** 2
  expect([0, 900, 12 * 1024, 400 * MB, 1300 * MB, 60 * 1024 * MB, -5].map(size)).toEqual(['0 B', '900 B', '12 KB', '400 MB', '1.3 GB', '60 GB', '0 B'])
  expect(baseName('C:\\Users\\dev')).toBe('dev')
  expect(baseName('C:\\')).toBe('C:')
  expect([count(1, 'item'), count(2, 'item')]).toEqual(['1 item', '2 items'])
})
