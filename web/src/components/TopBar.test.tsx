import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { expect, test } from 'vitest'
import pkg from '../../package.json'
import { TopBar } from './TopBar'

test('the top bar shows the version of package.json', () => {
  render(
    <MemoryRouter>
      <TopBar />
    </MemoryRouter>,
  )
  expect(screen.getByText(pkg.version)).toBeTruthy()
})
