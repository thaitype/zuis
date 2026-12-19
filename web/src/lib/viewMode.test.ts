import { describe, expect, it } from 'vitest'
import { initialView, onBlocked, onChoose, shownView } from './viewMode'

describe('the blocked auto-switch', () => {
  it('shows the Terminal when a bot becomes blocked and goes back after', () => {
    const blocked = onBlocked(initialView('transcript'), true)
    expect(shownView(blocked)).toBe('terminal')
    expect(shownView(onBlocked(blocked, false))).toBe('transcript')
  })

  it('keeps a Terminal the person picked', () => {
    const picked = onChoose(onBlocked(initialView('transcript'), true), 'terminal')
    expect(shownView(onBlocked(picked, false))).toBe('terminal')
    expect(shownView(onBlocked(onBlocked(initialView('terminal'), true), false))).toBe('terminal')
  })

  it('switches only on a new block', () => {
    const back = onChoose(onBlocked(initialView('transcript'), true), 'transcript')
    expect(shownView(onBlocked(back, true))).toBe('transcript')
    expect(shownView(onBlocked(onBlocked(back, false), true))).toBe('terminal')
  })
})
