import { TriangleAlert } from 'lucide-react'
import { useState, type ReactNode } from 'react'
import { errorText } from '@/api/errors'
import { useBots, useSecretAction } from '@/api/hooks'
import type { EditedProfile, NewProfile, ProfileEdit, ProfileInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { Button } from '@/components/ui/button'
import { agentLabel } from '@/lib/labels'
import { cn } from '@/lib/utils'

const FIELD = 'rounded-md border border-border bg-background px-2 py-1.5'
const KINDS = ['claude-code', 'grok']

type Mode = 'queue' | 'steer'

/** An empty field is left out, never sent as `""`. */
const given = (text: string) => (text.trim() ? text : undefined)

function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <label className="flex flex-col gap-1">
        {label}
        {children}
      </label>
      {hint && <span className="text-xs text-muted-fg">{hint}</span>}
    </div>
  )
}

/**
 * The command of a profile is never sent to the browser: it is kept, or
 * replaced by what is typed here. Going back drops what was typed.
 */
function Command({ kept, value, onChange }: { kept?: ReactNode; value: string | null; onChange: (value: string | null) => void }) {
  if (kept && value === null) {
    return (
      <div className="flex flex-col gap-1">
        Command
        <div className="flex items-center gap-2 rounded-md border border-dashed border-border px-2 py-1">
          <span className="flex-1 text-xs text-muted-fg">{kept}</span>
          <Button type="button" variant="outline" size="sm" className="h-7" onClick={() => onChange('')}>
            Replace…
          </Button>
        </div>
      </div>
    )
  }
  return (
    <div className="flex flex-col gap-1">
      <label className="flex flex-col gap-1">
        Command
        <input
          required={!kept}
          autoFocus={!!kept}
          autoComplete="off"
          spellCheck={false}
          placeholder={kept ? 'The full start command' : undefined}
          value={value ?? ''}
          onChange={(e) => onChange(e.target.value)}
          className={`${FIELD} font-mono text-xs`}
        />
      </label>
      <span className="text-xs text-muted-fg">
        {kept ? (
          <>
            Replaces the old command. It may begin with KEY=VALUE. It is not shown again. Left empty, the old command stays.{' '}
            <button type="button" className="text-accent-ink underline" onClick={() => onChange(null)}>
              Keep the old one
            </button>
          </>
        ) : (
          'The full start command. It may begin with KEY=VALUE. It is not shown again.'
        )}
      </span>
    </div>
  )
}

function WhileWorking({ kind, mode, onChange }: { kind: string; mode: Mode; onChange: (mode: Mode) => void }) {
  const choice = (value: Mode, title: string, text: string) => (
    <label className={cn('flex min-h-11 cursor-pointer gap-2.5 rounded-lg border border-border px-3 py-2', mode === value && 'border-accent bg-selected')}>
      <input type="radio" name="while-working" className="mt-0.5 accent-[var(--accent)]" checked={mode === value} onChange={() => onChange(value)} />
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="font-medium">{title}</span>
        <span className="text-xs text-muted-fg">{text}</span>
      </span>
    </label>
  )
  return (
    <div className="flex flex-col gap-1">
      While the bot works, a message is…
      <div role="radiogroup" aria-label="While the bot works" className="grid gap-1.5 sm:grid-cols-2">
        {choice('queue', 'Queued', 'It waits, and goes when the turn ends.')}
        {choice('steer', 'Steered', 'It is typed in now, and read at the next step.')}
      </div>
      {kind === 'grok' && mode === 'steer' && (
        <div role="note" className="mt-1 flex gap-2 rounded-lg border border-border bg-raised px-3 py-2 text-xs">
          <TriangleAlert className="mt-px h-4 w-4 flex-none text-status-working" />
          <span>
            <b>Grok cannot be steered with its usual settings,</b> so zuis will queue instead. To allow it, set{' '}
            <code className="font-mono">follow_up_behavior = "steer"</code> in Grok.
          </span>
        </div>
      )}
    </div>
  )
}

function Agent({ value, hint, onChange }: { value: string; hint?: string; onChange: (kind: string) => void }) {
  return (
    <Field label="Agent" hint={hint}>
      <select value={value} onChange={(e) => onChange(e.target.value)} className={FIELD}>
        {[...new Set([...KINDS, value])].map((kind) => (
          <option key={kind} value={kind}>
            {agentLabel(kind)}
          </option>
        ))}
      </select>
    </Field>
  )
}

/** The mock has no field for it: it is shown, and sent back as it was read. */
function PermissionMode({ mode }: { mode: string | null | undefined }) {
  return mode ? <p className="text-xs text-muted-fg">Permission mode: {mode}</p> : null
}

interface FormProps {
  title: string
  action: string
  error: unknown
  pending: boolean
  onClose: () => void
  onSubmit: () => void
  children: ReactNode
}

function Form({ title, action, error, pending, onClose, onSubmit, children }: FormProps) {
  return (
    <Modal title={title} onClose={onClose}>
      <form
        className="flex flex-col gap-3 text-sm"
        onSubmit={(e) => {
          e.preventDefault()
          onSubmit()
        }}
      >
        {children}
        {error != null && (
          <p role="alert" className="text-status-blocked">
            {errorText(error)}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" size="sm" disabled={pending}>
            {action}
          </Button>
        </div>
      </form>
    </Modal>
  )
}

/** The fields that every form has. */
function useFields(from?: ProfileInfo) {
  const [description, setDescription] = useState(from?.description ?? '')
  const [model, setModel] = useState<string | null>(null)
  const [mode, setMode] = useState<Mode>(from?.while_working === 'steer' ? 'steer' : 'queue')
  return { description, setDescription, model, setModel, mode, setMode }
}

function Texts({ description, setDescription, model, setModel }: { description: string; setDescription: (v: string) => void; model: string; setModel: (v: string) => void }) {
  return (
    <>
      <Field label="Description (optional)">
        <input value={description} onChange={(e) => setDescription(e.target.value)} className={FIELD} />
      </Field>
      <Field label="Model (optional)" hint="Do not also put --model in the command.">
        <input value={model} onChange={(e) => setModel(e.target.value)} className={FIELD} />
      </Field>
    </>
  )
}

export function AddProfile({ onClose }: { onClose: () => void }) {
  const [name, setName] = useState('')
  const [kind, setKind] = useState('claude-code')
  const [command, setCommand] = useState('')
  const f = useFields()
  const save = useSecretAction((api, profile: NewProfile) => api.addProfile(profile))

  return (
    <Form
      title="Add profile"
      action="Save profile"
      error={save.error}
      pending={save.isPending}
      onClose={onClose}
      onSubmit={() =>
        save.mutate(
          { name, kind, command, description: given(f.description), model: given(f.model ?? ''), while_working: f.mode },
          { onSuccess: onClose },
        )
      }
    >
      <Field label="Name">
        <input autoFocus required value={name} onChange={(e) => setName(e.target.value)} className={FIELD} />
      </Field>
      <Agent value={kind} onChange={setKind} />
      <Command value={command} onChange={(v) => setCommand(v ?? '')} />
      <Texts description={f.description} setDescription={f.setDescription} model={f.model ?? ''} setModel={f.setModel} />
      <WhileWorking kind={kind} mode={f.mode} onChange={f.setMode} />
    </Form>
  )
}

/** "2 bots use this profile" and from when a change holds. */
function Users({ profile }: { profile: string }) {
  const bots = useBots()
  const names = bots.data?.filter((bot) => bot.profile === profile).map((bot) => bot.name) ?? []
  if (!names.length) return null
  const one = names.length === 1
  return (
    <div className="rounded-lg border border-border bg-raised px-3 py-2 text-xs">
      <b>
        {names.length} {one ? 'bot uses' : 'bots use'} this profile:
      </b>{' '}
      {names.join(', ')}. A change applies from the next start of {one ? 'it. Until then it keeps what it' : 'each. Until then they keep what they'} started with.
    </div>
  )
}

export function Fixed({ rows }: { rows: [string, ReactNode][] }) {
  return (
    <dl className="grid grid-cols-[7rem_1fr] gap-y-1.5">
      {rows.map(([key, value]) => (
        <div key={key} className="contents">
          <dt className="text-muted-fg">{key}</dt>
          <dd className="min-w-0 [overflow-wrap:anywhere]">{value}</dd>
        </div>
      ))}
    </dl>
  )
}

export function EditProfile({ profile, onClose, onSaved }: { profile: ProfileInfo; onClose: () => void; onSaved: (saved: EditedProfile) => void }) {
  const [command, setCommand] = useState<string | null>(null)
  const f = useFields(profile)
  const model = f.model ?? profile.model ?? ''
  const save = useSecretAction((api, edit: ProfileEdit) => api.editProfile(profile.name, edit))

  return (
    <Form
      title={`Edit ${profile.name}`}
      action="Save profile"
      error={save.error}
      pending={save.isPending}
      onClose={onClose}
      onSubmit={() =>
        save.mutate(
          {
            kind: profile.kind,
            command: given(command ?? ''),
            description: given(f.description),
            model: given(model),
            permission_mode: profile.permission_mode ?? undefined,
            while_working: f.mode,
          },
          {
            onSuccess: (saved) => {
              onSaved(saved)
              onClose()
            },
          },
        )
      }
    >
      <Users profile={profile.name} />
      <Fixed rows={[['Name', <b className="font-semibold">{profile.name}</b>], ['Agent', agentLabel(profile.kind)]]} />
      <p className="-mt-1.5 text-xs text-muted-fg">Name and agent stay, because bots depend on them. Duplicate the profile to change them.</p>
      <Command kept="Kept as it is. zuis does not show it, since it may hold a key." value={command} onChange={setCommand} />
      <Texts description={f.description} setDescription={f.setDescription} model={model} setModel={f.setModel} />
      <PermissionMode mode={profile.permission_mode} />
      <WhileWorking kind={profile.kind} mode={f.mode} onChange={f.setMode} />
    </Form>
  )
}

export function DuplicateProfile({ source, onClose }: { source: ProfileInfo; onClose: () => void }) {
  const [name, setName] = useState(`${source.name}-copy`.slice(0, 32))
  const [kind, setKind] = useState(source.kind)
  const [command, setCommand] = useState<string | null>(null)
  const f = useFields(source)
  const same = kind === source.kind
  // A model, like the permission mode, belongs to the agent it was written for.
  const model = f.model ?? (same ? (source.model ?? '') : '')
  const save = useSecretAction((api, profile: NewProfile) => api.addProfile(profile))

  return (
    <Form
      title={`Duplicate ${source.name}`}
      action="Create profile"
      error={save.error}
      pending={save.isPending}
      onClose={onClose}
      onSubmit={() => {
        const typed = given(command ?? '')
        save.mutate(
          {
            name,
            kind,
            // With another agent nothing is copied, whatever the field holds.
            ...(typed || !same ? { command: command ?? '' } : { copy_command_from: source.name }),
            description: given(f.description),
            model: given(model),
            permission_mode: same ? (source.permission_mode ?? undefined) : undefined,
            while_working: f.mode,
          },
          { onSuccess: onClose },
        )
      }}
    >
      <Field label="Name" hint={`${source.name} and its bots stay as they are.`}>
        <input autoFocus required value={name} onChange={(e) => setName(e.target.value)} className={FIELD} />
      </Field>
      <Agent
        value={kind}
        hint="With another agent the command is not copied: you give a new one."
        onChange={(next) => {
          setKind(next)
          setCommand(null)
        }}
      />
      <Command kept={same ? `Copied from ${source.name}. zuis does not show it.` : undefined} value={command} onChange={setCommand} />
      <Texts description={f.description} setDescription={f.setDescription} model={model} setModel={f.setModel} />
      <PermissionMode mode={same ? source.permission_mode : null} />
      <WhileWorking kind={kind} mode={f.mode} onChange={f.setMode} />
    </Form>
  )
}
