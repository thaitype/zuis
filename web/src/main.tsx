import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter } from 'react-router'
import { createApi, type Fetch } from '@/api/client'
import { ApiContext } from '@/api/context'
import { applyTheme, getTheme } from '@/lib/theme'
import { createMock } from '@/mock/server'
import { App } from './App'
import './index.css'

// The mock stands in until the UI is tried against zuisd; `VITE_API=real` skips it.
const fetch: Fetch = import.meta.env.VITE_API === 'real' ? (request) => window.fetch(request) : createMock().fetch
const api = createApi(fetch, window.location.origin)
const queries = new QueryClient({ defaultOptions: { queries: { retry: 1 } } })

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
