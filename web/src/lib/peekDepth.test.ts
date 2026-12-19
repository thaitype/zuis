import { expect, it } from 'vitest'
import { MAX_LINES, MIN_LINES, nextDepth } from './peekDepth'

it('grows by one step at the top, up to the limit', () => {
  expect(nextDepth(MIN_LINES, 'top')).toBe(230)
  expect(nextDepth(230, 'top')).toBe(430)
  expect(nextDepth(MAX_LINES - 1, 'top')).toBe(MAX_LINES)
})

it('goes back to the start at the bottom', () => {
  expect(nextDepth(830, 'bottom')).toBe(MIN_LINES)
})
