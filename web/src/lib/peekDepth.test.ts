import { expect, it } from 'vitest'
import { MAX_LINES, nextDepth } from './peekDepth'

it('grows by one step at the top, up to the limit', () => {
  expect(nextDepth(0)).toBe(200)
  expect(nextDepth(200)).toBe(400)
  expect(nextDepth(MAX_LINES - 1)).toBe(MAX_LINES)
})
