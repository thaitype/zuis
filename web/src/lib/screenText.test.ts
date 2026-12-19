import { expect, it } from 'vitest'
import { findRow, frame, rowsOf } from './screenText'

it('draws in one write that starts with a reset', () => {
  expect(frame('a\r\nb\r\n')).toBe('\x1b[?25l\x1bca\r\nb')
  expect(rowsOf('a\nb')).toEqual(['a', 'b'])
})

it('finds the top rows again when rows came in above and below', () => {
  const before = ['c', 'd', 'e', 'f']
  const after = ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i']
  // Counting the added rows would put row 1 at 6.
  expect(findRow(before, 1, after)).toBe(3)
})

it('takes the nearest of rows that repeat, and ignores colours', () => {
  const before = ['x', 'x', 'x']
  const after = ['x', 'x', 'x', 'y', '\x1b[31mx\x1b[0m', 'x', 'x']
  expect(findRow(before, 0, after)).toBe(4)
  expect(findRow(before, 0, ['y'])).toBeNull()
})
