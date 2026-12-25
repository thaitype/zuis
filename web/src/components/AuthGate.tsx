import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { ApiError } from '@/api/client'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'
import { Login } from '@/pages/Login'
import { Setup } from '@/pages/Setup'

/**
 * Shows the page only for a browser that zuisd knows. Without a session it is
 * the setup (no password yet) or the login. Any 401 later (the session ended)
 * reads the session again and so brings the login back.
 */
export function AuthGate({ children }: { children: ReactNode }) {
  const api = useApi()
  const queries = useQueryClient()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, retry: false, staleTime: Infinity })

  if (session.isPending) return <p className="p-6 text-sm text-muted-fg">Loading…</p>
  if (session.isError) {
    const error = session.error
    if (error instanceof ApiError && error.code === 'setup_needed') return <Setup />
    if (error instanceof ApiError && error.status === 401) return <Login />
    return (
      <div className="flex flex-col items-start gap-3 p-6 text-sm">
        <p className="text-status-blocked">{errorText(error)}</p>
        <Button size="sm" onClick={() => void queries.invalidateQueries({ queryKey: SESSION_KEY })}>
          Try again
        </Button>
      </div>
    )
  }
  return <>{children}</>
}
