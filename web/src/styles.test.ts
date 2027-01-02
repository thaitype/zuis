import { describe, expect, it } from 'vitest'
import styles from './index.css?raw'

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

const TOKENS = new Set([...styles.matchAll(/--color-([a-z-]+):/g)].map((m) => m[1]))
/** The first word of each token, such as `raised` or `status`. */
const FAMILIES = new Set([...TOKENS].map((token) => token.split('-')[0]))
const COLOUR_CLASS = /(?<![\w-])(?:bg|text|border|ring|fill|stroke|from|via|to|outline|decoration)-([a-z]+(?:-[a-z]+)*)/g

describe('colour classes', () => {
  // A class of no token styles nothing, and nothing else says so.
  it('that name a family of tokens are defined in index.css', () => {
    expect(TOKENS.size).toBeGreaterThan(20)
    const found = Object.entries(sources).flatMap(([file, text]) =>
      [...text.matchAll(COLOUR_CLASS)].flatMap(([used, name]) => (FAMILIES.has(name.split('-')[0]) && !TOKENS.has(name) ? [`${file} ${used}`] : [])),
    )
    expect(found).toEqual([])
  })
})
