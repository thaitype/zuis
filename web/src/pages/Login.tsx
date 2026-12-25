import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'
import { AuthPage, FIELD } from './AuthPage'
import { SsoButton } from './Sso'
import { useWays } from './ways'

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

  const { password: password_on, sso, href } = useWays()

  return (
    <AuthPage
      title="Sign in"
      onSubmit={() => login.mutate()}
      error={login.error ? errorText(login.error) : undefined}
    >
      {sso && <SsoButton href={href} quiet={password_on} />}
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
