import { useState } from 'react'
import { errorText } from '@/api/errors'
import { useAction, useProfiles } from '@/api/hooks'
import type { NewProfile } from '@/api/types'
import { Modal } from '@/components/Modal'
import { Confirm } from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { agentLabel, sourceLabel } from '@/lib/labels'

const EMPTY: NewProfile = { name: '', kind: 'claude-code', command: '', description: '', model: '' }
const FIELD = 'rounded-md border border-border bg-background px-2 py-1.5'

export function Profiles() {
  const profiles = useProfiles()
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<string | null>(null)
  const remove = useAction((api, name: string) => api.removeProfile(name))

  return (
    <main className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-3xl">
        <div className="flex items-center justify-between gap-2">
          <h1 className="text-base font-semibold">Profiles</h1>
          <Button size="sm" onClick={() => setAdding(true)}>
            Add profile
          </Button>
        </div>
        <p className="mb-3 text-sm text-muted-fg">A profile is the agent and the command a bot starts with.</p>
        {(profiles.error ?? remove.error) && (
          <p role="alert" className="mb-2 text-sm text-status-blocked">
            {errorText(profiles.error ?? remove.error)}
          </p>
        )}
        <ul className="divide-y divide-border rounded-lg border border-border bg-surface">
          {profiles.data?.map((p) => (
            <li key={p.name} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 text-sm">
              <span className="font-semibold">{p.name}</span>
              <span className="text-muted-fg">{agentLabel(p.kind)}</span>
              <span className="min-w-0 text-muted-fg max-md:order-last max-md:basis-full md:flex-1">{p.description}</span>
              {p.source === 'stored' ? (
                <Button variant="outline" size="sm" className="max-md:ml-auto" onClick={() => setRemoving(p.name)}>
                  Delete
                </Button>
              ) : (
                <span className="rounded-sm border border-border px-1 text-xs text-muted-fg max-md:ml-auto">{sourceLabel(p.source)}</span>
              )}
            </li>
          ))}
        </ul>
      </div>
      {adding && <AddProfile onClose={() => setAdding(false)} />}
      <Confirm
        open={removing !== null}
        title={`Delete profile ${removing}?`}
        description="Bots cannot be made from it afterwards."
        action="Delete"
        danger
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      />
    </main>
  )
}

function AddProfile({ onClose }: { onClose: () => void }) {
  const [draft, setDraft] = useState(EMPTY)
  const save = useAction((api, profile: NewProfile) => api.addProfile(profile))
  const set = (key: keyof NewProfile) => (e: { target: { value: string } }) => setDraft({ ...draft, [key]: e.target.value })

  return (
    <Modal title="Add profile" onClose={onClose}>
      <form
        className="flex flex-col gap-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          const profile = { ...draft, description: draft.description || undefined, model: draft.model || undefined }
          save.mutate(profile, { onSuccess: onClose })
        }}
      >
        <label className="flex flex-col gap-1">
          Name
          <input autoFocus required value={draft.name} onChange={set('name')} className={FIELD} />
        </label>
        <label className="flex flex-col gap-1">
          Agent
          <select value={draft.kind} onChange={set('kind')} className={FIELD}>
            <option value="claude-code">Claude Code</option>
            <option value="grok">Grok</option>
          </select>
        </label>
        <label className="flex flex-col gap-1">
          Command
          <input required value={draft.command ?? ''} onChange={set('command')} className={`${FIELD} font-mono text-xs`} />
          <span className="text-xs text-muted-fg">The full start command. It may begin with KEY=VALUE. It is not shown again.</span>
        </label>
        <label className="flex flex-col gap-1">
          Description (optional)
          <input value={draft.description ?? ''} onChange={set('description')} className={FIELD} />
        </label>
        <label className="flex flex-col gap-1">
          Model (optional)
          <input value={draft.model ?? ''} onChange={set('model')} className={FIELD} />
          <span className="text-xs text-muted-fg">Do not also put --model in the command.</span>
        </label>
        {save.error && <p className="text-status-blocked">{errorText(save.error)}</p>}
        <div className="flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={save.isPending}>
            Save profile
          </Button>
        </div>
      </form>
    </Modal>
  )
}
