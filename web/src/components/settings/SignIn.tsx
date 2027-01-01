import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, KeyRound } from 'lucide-react'
import { useState } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { SESSION_KEY } from '@/api/session'
import { Modal } from '@/components/Modal'
import { Button } from '@/components/ui/button'
import { MIN_CHARS, passwordProblem } from '@/lib/password'
import { FIELD } from '@/pages/AuthPage'
import { BOX, Card } from './Card'

/** The password: the first one for a browser that came in another way, or a change. */
export function SignIn() {
  const api = useApi()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, staleTime: Infinity })
  // Not known yet, or no password way: nothing to set.
  const isSet = session.data?.password_set
  const [changing, setChanging] = useState(false)
  const [done, setDone] = useState<string>()

  return (
    <Card title="Sign-in">
      <div className={`${BOX} px-4 py-3 text-sm`}>
        {isSet == null ? (
          <p className="text-muted-fg">This sign-in has no password to set.</p>
        ) : (
          <div className="flex flex-wrap items-center gap-3">
            <KeyRound className="h-4 w-4 flex-none text-muted-fg" />
            <span className="min-w-0 flex-1">
              <b className="font-semibold">Password</b>
              <span className="block text-xs text-muted-fg">
                {isSet ? 'A password is set.' : 'No password is set yet. With one you can also sign in without the identity provider.'}
              </span>
            </span>
            <Button
              variant="outline"
              size="sm"
              onClick={() => {
                setDone(undefined)
                setChanging(true)
              }}
            >
              {isSet ? 'Change password…' : 'Set a password…'}
            </Button>
          </div>
        )}
        {done && (
          <p role="status" className="mt-2 flex items-center gap-1.5 text-xs font-medium">
            <Check className="h-3.5 w-3.5 flex-none text-status-idle" /> {done}
          </p>
        )}
      </div>
      {changing && isSet != null && (
        <Password
          isSet={isSet}
          onClose={() => setChanging(false)}
          onDone={() => {
            setDone(isSet ? 'The password is changed.' : 'The password is set. You can sign in with it.')
            setChanging(false)
          }}
        />
      )}
    </Card>
  )
}

function Password({ isSet, onClose, onDone }: { isSet: boolean; onClose: () => void; onDone: () => void }) {
  const api = useApi()
  const queries = useQueryClient()
  const [current, setCurrent] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [shown, setShown] = useState(false)
  const save = useMutation({
    mutationFn: () => api.setPassword(password, isSet ? current : undefined),
    onSuccess: () => {
      void queries.invalidateQueries({ queryKey: SESSION_KEY })
      onDone()
    },
  })
  const problem = password || again ? passwordProblem(password, again) : undefined
  const type = shown ? 'text' : 'password'
  const title = isSet ? 'Change password' : 'Set a password'
  const field = (label: string, value: string, onChange: (value: string) => void, autoComplete: string) => (
    <label className="flex flex-col gap-1">
      {label}
      <input type={type} autoComplete={autoComplete} value={value} onChange={(e) => onChange(e.target.value)} className={FIELD} />
    </label>
  )

  return (
    <Modal title={title} onClose={onClose}>
      <form
        className="flex flex-col gap-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          if (!problem) save.mutate()
        }}
      >
        {isSet && field('Current password', current, setCurrent, 'current-password')}
        <div className="flex flex-col gap-1">
          {field('New password', password, setPassword, 'new-password')}
          <span className="text-xs text-muted-fg">At least {MIN_CHARS} characters.</span>
        </div>
        {field('New password again', again, setAgain, 'new-password')}
        <label className="flex items-center gap-2">
          <input type="checkbox" checked={shown} onChange={(e) => setShown(e.target.checked)} />
          Show the passwords
        </label>
        {(problem ?? save.error) && (
          <p role="alert" className="text-status-blocked">
            {problem ?? errorText(save.error)}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={!password || (isSet && !current) || !!problem || save.isPending}>
            {title}
          </Button>
        </div>
      </form>
    </Modal>
  )
}
