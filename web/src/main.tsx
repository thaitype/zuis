import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { BrowserRouter } from 'react-router'
import { createApi, EVERYTHING, ZUISD } from '@/api/client'
import { ApiContext } from '@/api/context'
import { applyTheme, getTheme } from '@/lib/theme'
import { App } from './App'
import './index.css'

// `VITE_API=mock` runs the UI on made-up data. A build without it holds none.
const api =
  import.meta.env.VITE_API === 'mock'
    ? createApi((await import('@/mock/server')).createMock().fetch, window.location.origin, EVERYTHING)
    : createApi((request) => window.fetch(request), window.location.origin, ZUISD)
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

var proofVar = 2
export const proofUsed = proofVar
