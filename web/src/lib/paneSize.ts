export interface Grid {
  cols: number
  rows: number
}

/** What zuisd accepts. */
const COLS = [40, 300] as const
const ROWS = [10, 100] as const

const within = (n: number, [low, high]: readonly [number, number]) => Math.min(high, Math.max(low, n))

/**
 * The rows and columns that fill `box`, going by the cell of the xterm in it,
 * which now shows `shown`. `null` while either cannot be measured.
 */
export function gridFor(box: HTMLElement, shown: Grid): Grid | null {
  const screen = box.querySelector<HTMLElement>('.xterm-screen')
  if (!screen?.offsetWidth || !screen.offsetHeight) return null
  const style = getComputedStyle(box)
  const px = (value: string) => parseFloat(value) || 0
  // Not the client size: a scrollbar that goes once the rows fit would change it.
  const width = box.offsetWidth - px(style.paddingLeft) - px(style.paddingRight)
  const height = box.offsetHeight - px(style.paddingTop) - px(style.paddingBottom)
  if (width <= 0 || height <= 0) return null
  return {
    cols: within(Math.floor(width / (screen.offsetWidth / shown.cols)), COLS),
    rows: within(Math.floor(height / (screen.offsetHeight / shown.rows)), ROWS),
  }
}
