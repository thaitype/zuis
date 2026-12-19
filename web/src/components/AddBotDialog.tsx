import { useState } from 'react'
import { Link, useNavigate } from 'react-router'
import { errorText } from '@/api/errors'
import { useAction, useProfiles, useStart } from '@/api/hooks'
import { Modal } from '@/components/Modal'
import { Button } from '@/components/ui/button'
import { agentLabel } from '@/lib/labels'

const NAME = /^[a-z][a-z0-9-]{0,31}$/

/** Name and profile; the bot is made and started at once. */
export function AddBotDialog({ onClose }: { onClose: () => void }) {
  const profiles = useProfiles().data ?? []
  const navigate = useNavigate()
  const [name, setName] = useState('')
  const [picked, setPicked] = useState('')
  const profile = profiles.find((p) => p.name === picked) ?? profiles[0]

  const create = useAction((api, v: { name: string; profile: string }) => api.createBot(v.name, v.profile))
  const { start } = useStart(name)

  async function submit() {
    if (!profile || !NAME.test(name)) return
    try {
      await create.mutateAsync({ name, profile: profile.name })
    } catch {
      return // shown below
    }
    // The bot exists now: a start that fails is told on its own page.
    start({})
    navigate(`/bots/${name}`)
    onClose()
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
        {create.error && <p className="text-sm text-status-blocked">{errorText(create.error)}</p>}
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
