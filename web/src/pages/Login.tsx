import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useLocation } from 'react-router'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'
import { AuthPage, FIELD } from './AuthPage'

/** Signs in with the instance password. */
export function Login() {
  const api = useApi()
  const queries = useQueryClient()
  const [password, setPassword] = useState('')
  const login = useMutation({
    mutationFn: () => api.login(password),
    onSuccess: (session) => {
      setPassword('')
      // What was read before the sign-in was refused or is another session's.
      queries.removeQueries({ predicate: (q) => q.queryKey[0] !== SESSION_KEY[0] })
      queries.setQueryData(SESSION_KEY, session)
    },
  })

  // Which ways are on. While it is not known the password is offered, as it
  // was before: a zuisd that does not tell is a zuisd with the password.
  const status = useQuery({ queryKey: ['auth-status'], queryFn: api.authStatus, retry: false })
  const ways = status.data?.ways ?? ['password']
  const password_on = ways.includes('password')
  const sso = ways.includes('oidc')
  // Back to the page the browser was on, which is a path of this site.
  const here = useLocation()
  const back = `${here.pathname}${here.search}`

  return (
    <AuthPage
      title="Sign in"
      onSubmit={() => login.mutate()}
      error={login.error ? errorText(login.error) : undefined}
    >
      {sso && (
        <Button asChild variant={password_on ? 'outline' : 'default'}>
          <a href={`/v1/auth/oidc/start?return=${encodeURIComponent(back)}`}>Sign in with SSO</a>
        </Button>
      )}
      {password_on && (
        <>
      <label className="flex flex-col gap-1 text-sm">
        Password
        <input
          autoFocus
          type="password"
          autoComplete="current-password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          className={FIELD}
        />
      </label>
      <Button type="submit" disabled={!password || login.isPending}>
        Sign in
      </Button>
        </>
      )}
    </AuthPage>
  )
}
