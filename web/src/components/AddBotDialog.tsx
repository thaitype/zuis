import { Loader2, TriangleAlert } from 'lucide-react'
import { useState, type KeyboardEvent, type ReactNode } from 'react'
import { Link, useNavigate } from 'react-router'
import { ApiError } from '@/api/client'
import { errorText } from '@/api/errors'
import { useAction, useProfiles, useRuntimes, useStart } from '@/api/hooks'
import { Modal } from '@/components/Modal'
import { SandboxIcon } from '@/components/RuntimeMark'
import { Button } from '@/components/ui/button'
import { agentLabel } from '@/lib/labels'
import { cn } from '@/lib/utils'

const NAME = /^[a-z][a-z0-9-]{0,31}$/

type Runtime = 'local' | 'docker'

/** One of the runtimes, as a radio button: a title, and a line that says what it is or why it is not there. */
function RuntimeOption({
  value,
  checked,
  enabled,
  title,
  sandboxed,
  onPick,
  children,
}: {
  value: Runtime
  checked: boolean
  enabled: boolean
  title: string
  sandboxed: boolean
  onPick: (value: Runtime) => void
  children: ReactNode
}) {
  return (
    <div
      role="radio"
      aria-checked={checked}
      aria-disabled={!enabled}
      data-runtime={value}
      tabIndex={checked ? 0 : -1}
      onClick={() => enabled && onPick(value)}
      onKeyDown={(e) => {
        if (enabled && (e.key === ' ' || e.key === 'Enter')) {
          e.preventDefault()
          onPick(value)
        }
      }}
      className={cn(
        'flex min-h-11 cursor-pointer gap-2.5 rounded-lg border border-border px-3 py-2 text-left focus-visible:outline-2 focus-visible:outline-accent',
        checked && 'border-accent bg-selected',
        !enabled && 'cursor-not-allowed opacity-80',
      )}
    >
      <span
        aria-hidden="true"
        className={cn('mt-0.5 h-4 w-4 flex-none rounded-full border border-border', checked && 'border-[5px] border-accent')}
      />
      <span className="flex min-w-0 flex-col gap-0.5">
        <b className="flex items-center gap-1.5 text-sm font-semibold">
          <SandboxIcon sandboxed={sandboxed} className="h-3.5 w-3.5" />
          {title}
        </b>
        <small className="text-xs break-words text-muted-fg">{children}</small>
      </span>
    </div>
  )
}

/** The reason Docker gives, with the name of the variable set apart. */
function Reason({ text }: { text: string }) {
  const [before, ...after] = text.split('ZUIS_DOCKER_IMAGE')
  return after.length === 0 ? (
    <>{text}</>
  ) : (
    <>
      {before}
      <code>ZUIS_DOCKER_IMAGE</code>
      {after.join('ZUIS_DOCKER_IMAGE')}
    </>
  )
}

/** Name, profile and runtime; the bot is made and started at once. */
export function AddBotDialog({ onClose }: { onClose: () => void }) {
  const profiles = useProfiles().data ?? []
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [picked, setPicked] = useState('')
  const profile = profiles.find((p) => p.name === picked) ?? profiles[0]

  const runtimes = useRuntimes()
  const docker = runtimes.data?.find((r) => r.name === 'docker')
  const dockerOn = docker?.available === true
  const [wanted, setWanted] = useState<Runtime>('local')
  // Docker is picked only while it can be used: a runtime that went away is not made from.
  const runtime: Runtime = wanted === 'docker' && dockerOn ? 'docker' : 'local'

  const create = useAction((api, v: { name: string; profile: string; runtime: Runtime }) =>
    api.createBot(v.name, v.profile, v.runtime),
  )
  const { start } = useStart(name)

  async function submit() {
    if (!profile || !NAME.test(name)) return
    try {
      await create.mutateAsync({ name, profile: profile.name, runtime })
    } catch {
      return // shown below
    }
    // The bot exists now: a start that fails is told on its own page.
    start({})
    navigate(`/bots/${name}`)
    onClose()
  }

  // The arrow keys move between the two, as in any radio group.
  const moveRuntime = (e: KeyboardEvent) => {
    if (!['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.key)) return
    e.preventDefault()
    const next: Runtime = runtime === 'local' ? 'docker' : 'local'
    if (next === 'local' || dockerOn) setWanted(next)
  }

  return (
    <Modal title="Add bot" onClose={onClose}>
      <form
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault()
          void submit()
        }}
      >
        <label className="flex flex-col gap-1 text-sm">
          Name
          <input
            autoFocus
            value={name}
            placeholder="e.g. reviewer"
            onChange={(e) => setName(e.target.value)}
            className="h-9 rounded-md border border-border bg-background px-2"
          />
          <span className="text-xs text-muted-fg">A letter first, then lowercase letters, digits and hyphens.</span>
        </label>
        <label className="flex flex-col gap-1 text-sm">
          Profile
          <select
            value={profile?.name ?? ''}
            onChange={(e) => setPicked(e.target.value)}
            className="h-9 rounded-md border border-border bg-background px-1"
          >
            {profiles.map((p) => (
              <option key={p.name} value={p.name}>
                {p.name} ({agentLabel(p.kind)})
              </option>
            ))}
          </select>
          <span className="text-xs text-muted-fg">{profile?.description}</span>
        </label>
        <Link to="/profiles" className="text-sm text-accent-ink underline" onClick={onClose}>
          Add profile…
        </Link>
        <div role="radiogroup" aria-label="Runtime" className="flex flex-col gap-1 text-sm" onKeyDown={moveRuntime}>
          Runtime
          <div className="flex flex-col gap-1.5">
            <RuntimeOption value="local" checked={runtime === 'local'} enabled title="Local" sandboxed={false} onPick={setWanted}>
              On this machine, as the same OS user as zuis.
            </RuntimeOption>
            <RuntimeOption value="docker" checked={runtime === 'docker'} enabled={dockerOn} title="Docker" sandboxed onPick={setWanted}>
              {runtimes.isPending ? (
                <span className="inline-flex items-center gap-1.5">
                  <Loader2 aria-hidden="true" className="h-3 w-3 animate-spin" />
                  Checking whether Docker is available…
                </span>
              ) : runtimes.isError ? (
                'Not checked.'
              ) : dockerOn ? (
                'In its own container. It sees only its own volume.'
              ) : (
                <>
                  Not available: <Reason text={docker?.reason || 'Docker is not set up'} />
                </>
              )}
            </RuntimeOption>
          </div>
          {runtimes.isError && (
            <span role="alert" className="text-xs text-muted-fg">
              Could not check the runtimes.{' '}
              <button type="button" className="text-accent-ink underline" onClick={() => void runtimes.refetch()}>
                Retry
              </button>
            </span>
          )}
        </div>
        {runtime === 'local' ? (
          <div role="note" className="flex gap-2 rounded-lg border border-border bg-raised px-3 py-2 text-xs">
            <TriangleAlert aria-hidden="true" className="mt-px h-4 w-4 flex-none text-status-working" />
            <span>
              <b>Not sandboxed.</b> The agent runs as the same OS user as zuis, with this machine&apos;s files in reach. You can still create it.
            </span>
          </div>
        ) : (
          <p className="text-xs text-muted-fg">Its home is inside the container. Removing the bot keeps its volume.</p>
        )}
        {create.error && (
          <p role="alert" className="text-sm text-status-blocked">
            {create.error instanceof ApiError && create.error.code === 'runtime_unavailable'
              ? `Docker is not available now: ${create.error.message}`
              : errorText(create.error)}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={!profile || !NAME.test(name) || create.isPending}>
            Create
          </Button>
        </div>
      </form>
    </Modal>
  )
}
