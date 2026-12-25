import { useMutation, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'
import { MIN_CHARS, passwordProblem } from '@/lib/password'
import { AuthPage, FIELD } from './AuthPage'
import { SsoButton } from './Sso'
import { useWays } from './ways'

/** Sets the first password, with the code that zuisd printed when it started. */
export function Setup() {
  const api = useApi()
  const queries = useQueryClient()
  const [code, setCode] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [shown, setShown] = useState(false)
  const { sso, href } = useWays()
  const setup = useMutation({
    mutationFn: () => api.setup(code.trim(), password),
    onSuccess: (session) => {
      setPassword('')
      setAgain('')
      queries.removeQueries({ predicate: (q) => q.queryKey[0] !== SESSION_KEY[0] })
      queries.setQueryData(SESSION_KEY, session)
    },
  })
  const problem = password || again ? passwordProblem(password, again) : undefined

  return (
    <AuthPage
      title="Set a password"
      intro={
        <>
          zuisd has no password yet. Enter the setup code that it printed to its standard error when it started, or get
          a new one with <code>zuis auth setup-code</code>.
        </>
      }
      onSubmit={() => !problem && setup.mutate()}
      error={problem ?? (setup.error ? errorText(setup.error) : undefined)}
    >
      {/* With a provider the first person in need not set a password at all. */}
      {sso && (
        <>
          <SsoButton href={href} />
          <p className="text-center text-xs text-muted-fg">or set a password with the setup code</p>
        </>
      )}
      <label className="flex flex-col gap-1 text-sm">
        Setup code
        <input
          autoFocus
          value={code}
          onChange={(e) => setCode(e.target.value)}
          autoCapitalize="characters"
          autoComplete="off"
          spellCheck={false}
          className={`${FIELD} font-mono tracking-widest uppercase`}
        />
      </label>
      <div className="flex flex-col gap-1 text-sm">
        <label className="flex flex-col gap-1">
          Password
          <input
            type={shown ? 'text' : 'password'}
            autoComplete="new-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            className={FIELD}
          />
        </label>
        <span className="text-xs text-muted-fg">At least {MIN_CHARS} characters.</span>
      </div>
      <label className="flex flex-col gap-1 text-sm">
        Password again
        <input
          type={shown ? 'text' : 'password'}
          autoComplete="new-password"
          value={again}
          onChange={(e) => setAgain(e.target.value)}
          className={FIELD}
        />
      </label>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={shown} onChange={(e) => setShown(e.target.checked)} />
        Show the password
      </label>
      <Button type="submit" disabled={!code.trim() || !password || !!problem || setup.isPending}>
        Set the password and sign in
      </Button>
    </AuthPage>
  )
}
