import { useQuery } from '@tanstack/react-query'
import { KeyRound } from 'lucide-react'
import { Link } from 'react-router'
import { useApi } from '@/api/context'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'

/** The way to the password. Shown for a session of a browser while the password way is on. */
export function SettingsLink() {
  const api = useApi()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, staleTime: Infinity })
  if (!session.data?.csrf || session.data.password_set == null) return null
  return (
    <Button asChild variant="ghost" size="icon">
      <Link to="/settings" aria-label="Password" title="Password">
        <KeyRound className="h-4 w-4" />
      </Link>
    </Button>
  )
}
