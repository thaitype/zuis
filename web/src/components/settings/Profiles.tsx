import { Check, MoreVertical } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/api/errors'
import { useAction, useBots, useProfiles } from '@/api/hooks'
import type { EditedProfile, ProfileInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { Confirm } from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { agentLabel, sourceLabel } from '@/lib/labels'
import { BOX, Card } from './Card'
import { AddProfile, DuplicateProfile, EditProfile, Fixed } from './ProfileForm'

type Open = { add: true } | { edit: ProfileInfo } | { view: ProfileInfo } | { duplicate: ProfileInfo }

const modeWord = (p: ProfileInfo) => (p.while_working === 'steer' ? 'Steer' : 'Queue')

/** From when a saved change holds, by the answer of the edit. */
function savedNote({ profile, bots }: EditedProfile): string {
  if (!bots.length) return `Saved ${profile.name}. No bot uses it yet.`
  if (bots.length === 1) return `Saved ${profile.name}. ${bots[0]} uses it from its next start. Until then it keeps what it started with.`
  return `Saved ${profile.name}. ${bots.join(', ')} use it from their next start. Until then they keep what they started with.`
}

export function Profiles() {
  const profiles = useProfiles()
  const [open, setOpen] = useState<Open>()
  const [saved, setSaved] = useState<EditedProfile>()
  const [removing, setRemoving] = useState<string | null>(null)
  const remove = useAction((api, name: string) => api.removeProfile(name))
  const close = () => setOpen(undefined)
  const show = (next: Open) => {
    setSaved(undefined)
    setOpen(next)
  }

  return (
    <Card
      title="Profiles"
      sub="A profile is the agent and the command a bot starts with."
      action={
        <Button size="sm" onClick={() => show({ add: true })}>
          Add profile
        </Button>
      }
    >
      {(profiles.error ?? remove.error) && (
        <p role="alert" className="mb-2 text-sm text-status-blocked">
          {errorText(profiles.error ?? remove.error)}
        </p>
      )}
      {saved && (
        <p role="status" className="mb-2 flex items-start gap-1.5 text-xs font-medium">
          <Check className="h-3.5 w-3.5 flex-none text-status-idle" /> {savedNote(saved)}
        </p>
      )}
      <ul className={`${BOX} divide-y divide-border`}>
        {profiles.data?.map((p) => (
          <li key={p.name} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2 text-sm">
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="flex flex-wrap items-center gap-x-2">
                <b className="font-semibold">{p.name}</b>
                <span className="text-muted-fg">{agentLabel(p.kind)}</span>
                {p.source !== 'stored' && <span className="rounded-sm border border-border px-1 text-xs text-muted-fg">{sourceLabel(p.source)}</span>}
              </span>
              <span className="truncate text-xs text-muted-fg">
                {p.description ? `${p.description.replace(/\.$/, '')} · ` : ''}While the bot works: {modeWord(p)}
              </span>
            </span>
            {p.source === 'stored' ? (
              <>
                <Button variant="outline" size="sm" onClick={() => show({ edit: p })}>
                  Edit
                </Button>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button variant="ghost" size="icon" className="h-8 w-8" aria-label={`More for ${p.name}`}>
                      <MoreVertical className="h-4 w-4" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end" className="w-40">
                    <DropdownMenuItem onSelect={() => show({ duplicate: p })}>Duplicate</DropdownMenuItem>
                    <DropdownMenuItem className="text-status-blocked" onSelect={() => setRemoving(p.name)}>
                      Delete…
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </>
            ) : (
              <>
                <Button variant="outline" size="sm" onClick={() => show({ view: p })}>
                  View
                </Button>
                <Button variant="outline" size="sm" onClick={() => show({ duplicate: p })}>
                  Duplicate
                </Button>
              </>
            )}
          </li>
        ))}
      </ul>
      {open && 'add' in open && <AddProfile onClose={close} />}
      {open && 'edit' in open && <EditProfile profile={open.edit} onClose={close} onSaved={setSaved} />}
      {open && 'duplicate' in open && <DuplicateProfile source={open.duplicate} onClose={close} />}
      {open && 'view' in open && <ViewProfile profile={open.view} onClose={close} onDuplicate={() => show({ duplicate: open.view })} />}
      <Confirm
        open={removing !== null}
        title={`Delete profile ${removing}?`}
        description="Bots cannot be made from it afterwards."
        action="Delete"
        danger
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      />
    </Card>
  )
}

/** A profile that cannot be edited here: where it is from, and the way to a copy. */
function ViewProfile({ profile, onClose, onDuplicate }: { profile: ProfileInfo; onClose: () => void; onDuplicate: () => void }) {
  const bots = useBots()
  const names = bots.data?.filter((bot) => bot.profile === profile.name).map((bot) => bot.name)
  return (
    <Modal title={profile.name} onClose={onClose}>
      <div className="flex flex-col gap-3 text-sm">
        <Fixed
          rows={[
            ['Agent', agentLabel(profile.kind)],
            ['Command', <span className="text-muted-fg">not shown</span>],
            ...(names ? [['Bots', names.join(', ') || 'none'] satisfies [string, string]] : []),
            ['While it works', profile.while_working === 'steer' ? 'Steered' : 'Queued'],
          ]}
        />
        <p className="text-muted-fg">
          {profile.source === 'config' ? (
            <>
              This profile is in <code className="font-mono text-xs">config.toml</code> in zuisd’s config folder (
              <code className="font-mono text-xs">node/config</code> under ZUIS_HOME, <code className="font-mono text-xs">~/.zuis</code> by default).
              Edit it there and restart zuisd, or duplicate it to edit the copy here.
            </>
          ) : (
            'This profile comes with zuis and cannot be changed. Duplicate it to make one of your own.'
          )}
        </p>
        <div className="flex justify-end gap-2">
          <Button variant="outline" size="sm" onClick={onClose}>
            Close
          </Button>
          <Button size="sm" onClick={onDuplicate}>
            Duplicate
          </Button>
        </div>
      </div>
    </Modal>
  )
}
