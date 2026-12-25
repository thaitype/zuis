import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { LogOut } from 'lucide-react'
import { useApi } from '@/api/context'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'

/** Ends this browser's session. Shown only for a session: a token has none. */
export function SignOut() {
  const api = useApi()
  const queries = useQueryClient()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, staleTime: Infinity })
  const out = useMutation({
    mutationFn: api.logout,
    onSettled: () => {
      // Nothing read under the session stays; the login comes back.
      queries.removeQueries({ predicate: (q) => q.queryKey[0] !== SESSION_KEY[0] })
      void queries.invalidateQueries({ queryKey: SESSION_KEY })
    },
  })
  if (!session.data?.csrf) return null
  return (
    <Button
      variant="ghost"
      size="icon"
      onClick={() => out.mutate()}
      disabled={out.isPending}
      aria-label="Sign out"
      title="Sign out"
    >
      <LogOut className="h-4 w-4" />
    </Button>
  )
}
