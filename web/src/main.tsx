import { QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter } from 'react-router'
import { createApi, EVERYTHING, ZUISD } from '@/api/client'
import { ApiContext } from '@/api/context'
import { createQueries } from '@/api/session'
import { applyTheme, getTheme } from '@/lib/theme'
import { App } from './App'
import './index.css'

// `VITE_API=mock` runs the UI on made-up data. A build without it holds none.
// `?as=sso` or `?as=password` opens it signed in that way, to see the account menu of each; the mock is
// `window.__zuisMock`, to let a message in or reset the log by hand.
async function mock() {
  const { createMock } = await import('@/mock/server')
  const as = new URLSearchParams(window.location.search).get('as')
  const auth =
    as === 'sso'
      ? { oidc: true, password: 'a long enough password', sub: 'user-7f3a9c2e-0b1d-4e55-9a31-5c0d2a7e8b64', signedIn: true }
      : as === 'password'
        ? { password: 'a long enough password', signedIn: true }
        : undefined
  const made = createMock({ auth })
  ;(window as unknown as { __zuisMock: unknown }).__zuisMock = made
  return made
}
const api =
  import.meta.env.VITE_API === 'mock'
    ? createApi((await mock()).fetch, window.location.origin, EVERYTHING)
    : createApi((request) => window.fetch(request), window.location.origin, ZUISD)
const queries = createQueries()

applyTheme(getTheme())

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ApiContext.Provider value={api}>
      <QueryClientProvider client={queries}>
        <BrowserRouter>
          <App />
        </BrowserRouter>
      </QueryClientProvider>
    </ApiContext.Provider>
  </StrictMode>,
)
