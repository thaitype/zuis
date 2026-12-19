import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import { StatusBadge } from './StatusBadge'

const badge = (status: string, reason: string) =>
  render(<StatusBadge bot={{ status, reason }} />).container.firstElementChild as HTMLElement

it('shows the status with the reason as its tooltip', () => {
  const el = badge('stopped', 'missing')
  expect(el.textContent).toBe('stopped')
  expect(el.title).toBe('missing')
  expect(el.dataset.status).toBe('stopped')
})

it('shows a status it does not know, styled as unknown', () => {
  const el = badge('paused', 'on_hold')
  expect(el.textContent).toBe('paused')
  expect(el.title).toBe('on_hold')
  expect(el.dataset.status).toBe('unknown')
})
