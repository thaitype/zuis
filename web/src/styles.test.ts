import { describe, expect, it } from 'vitest'

const sources = import.meta.glob<string>(['./**/*.{ts,tsx}', '!./**/*.test.{ts,tsx}', '!./test/**'], {
  query: '?raw',
  import: 'default',
  eager: true,
})

const PALETTE = 'white|black|slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose'
const RAW = new RegExp(
  [
    /#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})\b/.source,
    /\b(?:rgba?|hsla?|oklch|oklab|hwb|lab|lch)\(/.source,
    `\\b(?:bg|text|border|ring|fill|stroke|from|via|to|outline|shadow|decoration)-(?:${PALETTE})\\b`,
  ].join('|'),
  'i',
)

describe('colours', () => {
  it('come from the tokens of index.css, in every source file', () => {
    expect(Object.keys(sources).length).toBeGreaterThan(30)
    const found = Object.entries(sources).flatMap(([file, text]) =>
      text.split('\n').flatMap((line, i) => (RAW.test(line) ? [`${file}:${i + 1} ${line.trim()}`] : [])),
    )
    expect(found).toEqual([])
  })
})
