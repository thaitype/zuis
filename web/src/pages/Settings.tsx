import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Button } from '@/components/ui/button'
import { MIN_CHARS, passwordProblem } from '@/lib/password'
import { FIELD } from './AuthPage'

/** The password: the first one for a browser that came in another way, or a change. */
export function Settings() {
  const api = useApi()
  const queries = useQueryClient()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, staleTime: Infinity })
  // Not known yet, or no password way: nothing to set.
  const isSet = session.data?.password_set
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [shown, setShown] = useState(false)
  const [done, setDone] = useState<string>()
  const save = useMutation({
    mutationFn: () => api.setPassword(password, isSet ? current : undefined),
    onSuccess: () => {
      setDone(isSet ? 'The password is changed.' : 'The password is set. You can sign in with it.')
      setCurrent('')
      setPassword('')
      setAgain('')
      void queries.invalidateQueries({ queryKey: SESSION_KEY })
    },
  })
  const problem = password || again ? passwordProblem(password, again) : undefined
  const type = shown ? 'text' : 'password'

  return (
    <main className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-3xl">
        <h1 className="text-base font-semibold">Settings</h1>
        {isSet == null ? (
          <p className="mt-3 text-sm text-muted-fg">This sign-in has no password to set.</p>
        ) : (
          <form
            className="mt-3 flex max-w-sm flex-col gap-3 rounded-lg border border-border bg-surface p-4"
            onSubmit={(e) => {
              e.preventDefault()
              setDone(undefined)
              if (!problem) save.mutate()
            }}
          >
            <h2 className="text-sm font-semibold">{isSet ? 'Change the password' : 'Set a password'}</h2>
            {!isSet && (
              <p className="text-sm text-muted-fg">
                No password is set yet. With one you can also sign in without the identity provider.
              </p>
            )}
            {isSet && (
              <label className="flex flex-col gap-1 text-sm">
                Current password
                <input
                  type={type}
                  autoComplete="current-password"
                  value={current}
                  onChange={(e) => setCurrent(e.target.value)}
                  className={FIELD}
                />
              </label>
            )}
            <div className="flex flex-col gap-1 text-sm">
              <label className="flex flex-col gap-1">
                New password
                <input
                  type={type}
                  autoComplete="new-password"
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  className={FIELD}
                />
              </label>
              <span className="text-xs text-muted-fg">At least {MIN_CHARS} characters.</span>
            </div>
            <label className="flex flex-col gap-1 text-sm">
              New password again
              <input
                type={type}
                autoComplete="new-password"
                value={again}
                onChange={(e) => setAgain(e.target.value)}
                className={FIELD}
              />
            </label>
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={shown} onChange={(e) => setShown(e.target.checked)} />
              Show the passwords
            </label>
            <Button type="submit" disabled={!password || (isSet && !current) || !!problem || save.isPending}>
              {isSet ? 'Change the password' : 'Set a password'}
            </Button>
            {(problem ?? save.error) && (
              <p role="alert" className="text-sm text-status-blocked">
                {problem ?? errorText(save.error)}
              </p>
            )}
            {done && !problem && <p role="status" className="text-sm">{done}</p>}
          </form>
        )}
      </div>
    </main>
  )
}
