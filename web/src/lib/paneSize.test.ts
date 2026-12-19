import { describe, expect, it } from 'vitest'
import { gridFor } from './paneSize'

const sized = (el: HTMLElement, width: number, height: number) =>
  Object.defineProperties(el, { offsetWidth: { value: width }, offsetHeight: { value: height } })

describe('the grid that fills a box', () => {
  it('leaves the padding out and goes by the cell of the xterm', () => {
    const box = sized(document.createElement('div'), 816, 488)
    box.style.padding = '4px 8px'
    const screen = sized(document.createElement('div'), 600, 160)
    screen.className = 'xterm-screen'
    box.append(screen)
    // A cell of 7.5 by 16.
    expect(gridFor(box, { cols: 80, rows: 10 })).toEqual({ cols: 106, rows: 30 })
  })

  it('is unknown while nothing is drawn', () => {
    expect(gridFor(sized(document.createElement('div'), 800, 480), { cols: 80, rows: 10 })).toBeNull()
  })
})
