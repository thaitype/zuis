/** Screen text as zuisd sends it with `format=ansi`: rows, with colour codes. */

export const rowsOf = (text: string): string[] => text.replace(/\r?\n$/, '').split(/\r?\n/)

/**
 * One write that draws `text` in place of what a terminal shows. It goes in one
 * piece: a reset on its own would show an empty terminal until the text is in.
 * The first code hides the cursor, whose place is not known.
 */
export const frame = (text: string): string => `\x1b[?25l\x1bc${rowsOf(text).join('\r\n')}`

// eslint-disable-next-line no-control-regex
const plain = (row: string): string => row.replace(/\x1b\[[0-9;:]*m/g, '').trimEnd()

/**
 * Where row `top` of `before` is in `after`, found by it and the two below. Of
 * several such places, the one nearest to where rows added on top would put it.
 * `null` when the rows are gone.
 */
export function findRow(before: string[], top: number, after: string[]): number | null {
  const wanted = before.slice(top, top + 3).map(plain)
  const expected = top + after.length - before.length
  let best: number | null = null
  for (let i = 0; i + wanted.length <= after.length; i++) {
    if (!wanted.every((row, j) => plain(after[i + j]) === row)) continue
    if (best === null || Math.abs(i - expected) < Math.abs(best - expected)) best = i
  }
  return best
}
