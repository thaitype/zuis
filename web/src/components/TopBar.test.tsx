import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { expect, test } from 'vitest'
import { TopBar } from './TopBar'

const bar = (path: string) =>
  render(
    <MemoryRouter initialEntries={[path]}>
      <TopBar>
        <button>account</button>
      </TopBar>
    </MemoryRouter>,
  )

test('the top bar holds the logo and no version', () => {
  bar('/bots')
  expect(screen.getByRole('link', { name: 'zuis' }).getAttribute('href')).toBe('/bots')
  expect(screen.getByRole('banner').textContent).toBe('zuisaccount')
})

test('on the logs the logo is followed by where the page is', () => {
  bar('/logs')
  expect(screen.getByText('/ Logs')).toBeTruthy()
  // The logo still goes back to the bots.
  expect(screen.getByRole('link', { name: 'zuis' }).getAttribute('href')).toBe('/bots')
})

test('on other pages there is no mark of a page', () => {
  bar('/profiles')
  expect(screen.queryByText('/ Logs')).toBeNull()
})
