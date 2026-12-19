import * as AlertDialog from '@radix-ui/react-alert-dialog'
import { ArrowLeft, X } from 'lucide-react'
import { useRef, useState } from 'react'
import { errorText, STALE_TEAMS } from '@/api/errors'
import { useUpdateTeams } from '@/api/hooks'
import type { BotInfo, TeamsDoc } from '@/api/types'
import { Avatar } from '@/components/Avatar'
import { Confirm } from '@/components/ui/alert-dialog'
import { addEmptyTeam, countChanges, moveBot, newTeamId, removeTeam, teamErrors, teamOf, trimNames } from '@/lib/teamsEdit'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { cn } from '@/lib/utils'

const SMALL_BUTTON =
  'min-h-10 flex-none rounded-lg border border-border bg-surface px-3 py-1.5 text-sm text-foreground ' +
  'hover:bg-raised disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring'

/**
 * Teams on the left, the bots of the selected one as a tick list on the right;
 * on a phone, two screens. Edits a copy and saves it in one go. Ticking a bot of
 * another team moves it.
 */
export function ManageTeamsDialog({ doc, bots, onClose }: { doc: TeamsDoc; bots: BotInfo[]; onClose: () => void }) {
  const desktop = useIsDesktop()
  const contentRef = useRef<HTMLDivElement>(null)
  const update = useUpdateTeams()
  const [saving, setSaving] = useState(false)
  const [base, setBase] = useState(doc)
  const [draft, setDraft] = useState(doc)
  const [selected, setSelected] = useState<string | null>(doc.teams[0]?.id ?? null)
  const [view, setView] = useState<'list' | 'team'>('list')
  const [search, setSearch] = useState('')
  const [notice, setNotice] = useState<string | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)

  // A newer document replaces the draft. Unless this Save made it, say so.
  if (doc.rev !== base.rev) {
    setBase(doc)
    setDraft(doc)
    if (!doc.teams.some((t) => t.id === selected)) setSelected(doc.teams[0]?.id ?? null)
    if (!saving) setNotice(STALE_TEAMS)
  }

  const errors = teamErrors(draft)
  const changes = countChanges(base, draft)
  const team = draft.teams.find((t) => t.id === selected) ?? null
  const needle = search.trim().toLowerCase()
  const shown = needle ? bots.filter((b) => b.name.toLowerCase().includes(needle)) : bots
  const busy = update.isPending
  const nameOf = (id: string | null, d: TeamsDoc) => (id === null ? null : (d.teams.find((t) => t.id === id)?.name.trim() || 'New team'))

  const select = (id: string) => {
    setSelected(id)
    setSearch('')
    setView('team')
  }
  const rename = (id: string, name: string) =>
    setDraft({ ...draft, teams: draft.teams.map((t) => (t.id === id ? { ...t, name } : t)) })
  const toggle = (bot: string) => {
    if (busy || !team) return
    setDraft(moveBot(draft, bot, teamOf(draft, bot) === team.id ? null : team.id))
  }
  const addTeamNow = () => {
    const id = newTeamId()
    setDraft(addEmptyTeam(draft, id))
    select(id)
  }
  const deleteSelected = () => {
    if (!team) return
    const next = removeTeam(draft, team.id)
    setDraft(next)
    setSelected(next.teams[0]?.id ?? null)
    setView('list')
    setConfirmDelete(false)
  }
  const save = () => {
    if (busy || changes === 0 || errors.size > 0) return
    setNotice(null)
    setSaving(true)
    update.mutate(trimNames(draft), {
      onSuccess: () => {
        onClose()
      },
      onError: (err) => {
        setSaving(false)
        setNotice(errorText(err))
      },
    })
  }

  const showList = desktop || view === 'list'
  const showTeam = desktop || view === 'team'
  const rowH = desktop ? 'min-h-10' : 'min-h-11'
  const teamError = team ? errors.get(team.id) : undefined
  const footerText = changes === 0 ? 'No changes' : `${changes} ${changes === 1 ? 'change' : 'changes'}`
  const botsInTeam = team?.members.length ?? 0

  return (
    <AlertDialog.Root open onOpenChange={(o) => !o && !busy && onClose()}>
      <AlertDialog.Portal>
      <AlertDialog.Overlay className="fixed inset-0 z-50 bg-scrim" />
      <AlertDialog.Content
        ref={contentRef}
        tabIndex={-1}
        onOpenAutoFocus={(e) => {
          // First focus on the dialog itself: no ring on Cancel the moment it opens.
          e.preventDefault()
          contentRef.current?.focus()
        }}
        className={cn(
          'fixed z-50 flex w-full flex-col overflow-hidden bg-surface text-foreground outline-none',
          desktop
            ? 'left-1/2 top-1/2 h-[min(34rem,90vh)] max-w-3xl -translate-x-1/2 -translate-y-1/2 rounded-xl border border-border shadow-lg'
            : 'inset-0 h-full',
        )}
      >
        <div className="flex flex-none items-center gap-2 border-b border-border px-4 py-2">
          {!desktop && view === 'team' && (
            <button type="button" aria-label="Back" onClick={() => setView('list')} className="flex h-11 w-11 flex-none items-center justify-center rounded-lg hover:bg-raised">
              <ArrowLeft className="h-4 w-4" aria-hidden="true" />
            </button>
          )}
          <AlertDialog.Title className="min-w-0 flex-1 truncate text-base font-semibold">
            {!desktop && view === 'team' && team ? nameOf(team.id, draft) : 'Manage teams'}
          </AlertDialog.Title>
          <AlertDialog.Description className="sr-only">
            Choose a team, then tick the bots that belong to it. Nothing is saved until you press Save.
          </AlertDialog.Description>
          <button type="button" aria-label="Close" disabled={busy} onClick={onClose} className="flex h-11 w-11 flex-none items-center justify-center rounded-lg hover:bg-raised md:h-10 md:w-10">
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        <div className="flex min-h-0 flex-1">
          {showList && (
            <div className={cn('flex min-h-0 flex-col overflow-y-auto p-2', desktop ? 'w-56 flex-none border-r border-border' : 'flex-1')}>
              {draft.teams.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  data-testid="team-row"
                  aria-current={desktop && t.id === selected ? 'true' : undefined}
                  onClick={() => select(t.id)}
                  className={cn(
                    'flex min-h-11 w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-sm md:min-h-10',
                    desktop && t.id === selected ? 'bg-accent/10 text-foreground' : 'text-foreground hover:bg-raised',
                    errors.has(t.id) && 'text-status-blocked',
                  )}
                >
                  <span className="min-w-0 truncate">{t.name.trim() || 'New team'}</span>
                  <span className="flex-none text-xs text-muted-fg">{t.members.length}</span>
                </button>
              ))}
              <div className="my-1 border-t border-border" />
              <button type="button" onClick={addTeamNow} disabled={busy} className="min-h-11 rounded-lg px-2.5 text-left text-sm text-accent-ink hover:bg-raised md:min-h-10">
                + New team
              </button>
            </div>
          )}

          {showTeam && (
            <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2 p-3">
              {team ? (
                <>
                  <div className="flex flex-none items-start gap-2">
                    <div className="min-w-0 flex-1">
                      <input
                        type="text"
                        aria-label="Team name"
                        value={team.name}
                        onChange={(e) => rename(team.id, e.target.value)}
                        aria-invalid={teamError ? true : undefined}
                        className={cn(
                          'h-11 w-full rounded-lg border bg-surface px-3 text-sm text-foreground focus:outline-none focus:ring-2 md:h-10',
                          teamError
                            ? 'border-status-blocked focus:border-status-blocked focus:ring-status-blocked/40'
                            : 'border-border focus:ring-ring/60',
                        )}
                      />
                      {teamError && (
                        <p data-testid="team-name-error" className="mt-1 text-xs text-status-blocked">
                          {teamError}
                        </p>
                      )}
                    </div>
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => setConfirmDelete(true)}
                      className={cn(SMALL_BUTTON, 'h-11 border-status-blocked/50 text-status-blocked md:h-10')}
                    >
                      Delete team…
                    </button>
                  </div>
                  <input
                    type="text"
                    aria-label="Search bots"
                    placeholder="Search bots…"
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                    className="h-11 w-full flex-none rounded-lg border border-border bg-surface px-3 text-sm text-foreground placeholder:text-muted-fg focus:outline-none focus:ring-2 focus:ring-ring/60 md:h-10"
                  />
                  <ul className="min-h-0 flex-1 overflow-y-auto">
                    {shown.map((bot) => {
                      const inTeam = teamOf(draft, bot.name)
                      const was = teamOf(base, bot.name)
                      const ticked = inTeam === team.id
                      const label = ticked
                        ? was !== null && was !== team.id && base.teams.some((t) => t.id === was)
                          ? `from ${nameOf(was, base) ?? ''}`
                          : ''
                        : inTeam === null
                          ? 'no team'
                          : (nameOf(inTeam, draft) ?? '')
                      return (
                        <li key={bot.name}>
                          <label
                            data-testid="team-bot-row"
                            className={cn('flex cursor-pointer items-center gap-2.5 rounded-lg px-1.5 py-1 hover:bg-raised', rowH)}
                          >
                            <input
                              type="checkbox"
                              checked={ticked}
                              disabled={busy}
                              onChange={() => toggle(bot.name)}
                              aria-label={`${bot.name} in ${nameOf(team.id, draft)}`}
                              className="h-4 w-4 flex-none accent-accent"
                            />
                            <Avatar name={bot.name} />
                            <span className="min-w-0 truncate text-sm text-foreground">{bot.name}</span>
                            <span className={cn('ml-auto flex-none text-xs', label.startsWith('from') ? 'text-accent-ink' : 'text-muted-fg')}>{label}</span>
                          </label>
                        </li>
                      )
                    })}
                  </ul>
                </>
              ) : (
                <p className="p-2 text-sm text-muted-fg">No teams yet. Add one with + New team.</p>
              )}
            </div>
          )}
        </div>

        {notice && (
          <p
            role="alert"
            data-testid="teams-save-error"
            className="flex-none border-t border-status-blocked/30 bg-status-blocked/10 px-4 py-2 text-sm text-status-blocked"
          >
            {notice}
          </p>
        )}
        <div className="flex flex-none items-center gap-2 border-t border-border px-4 py-3">
          <span className="min-w-0 flex-1 truncate text-xs text-muted-fg">{footerText}</span>
          <AlertDialog.Cancel disabled={busy} className={cn(SMALL_BUTTON, 'h-11 md:h-10')}>
            Cancel
          </AlertDialog.Cancel>
          <button
            type="button"
            disabled={busy || changes === 0 || errors.size > 0}
            onClick={save}
            className="h-11 rounded-lg bg-accent px-4 text-sm font-medium text-accent-fg hover:opacity-90 disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring md:h-10"
          >
            Save
          </button>
        </div>
      </AlertDialog.Content>
      </AlertDialog.Portal>

      <Confirm
        open={confirmDelete}
        title={`Delete ${team ? nameOf(team.id, draft) : ''}?`}
        description={`Its ${botsInTeam} ${botsInTeam === 1 ? 'bot stays' : 'bots stay'} and will have no team. This is saved when you press Save.`}
        action="Delete team"
        danger
        onConfirm={deleteSelected}
        onClose={() => setConfirmDelete(false)}
      />
    </AlertDialog.Root>
  )
}
