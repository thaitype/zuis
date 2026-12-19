import { X } from 'lucide-react'
import { useState } from 'react'
import { errorText } from '@/api/errors'
import { useAction } from '@/api/hooks'
import type { TeamsDoc } from '@/api/pending'
import type { BotInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { Button } from '@/components/ui/button'
import { moveBot, newTeamId, teamErrors, teamOf, trimNames } from '@/lib/teamsEdit'

/** Edits a copy of the teams and saves it in one go. */
export function ManageTeamsDialog({ doc, bots, onClose }: { doc: TeamsDoc; bots: BotInfo[]; onClose: () => void }) {
  // The copy keeps the `rev` it started from, so a change made elsewhere is refused.
  const [draft, setDraft] = useState(doc)
  const save = useAction((api, next: TeamsDoc) => api.putTeams(next))
  const errors = teamErrors(draft)

  return (
    <Modal title="Manage teams" onClose={onClose}>
      <ul className="flex flex-col gap-2">
        {draft.teams.map((team) => (
          <li key={team.id}>
            <div className="flex items-center gap-2">
              <input
                aria-label="Team name"
                value={team.name}
                onChange={(e) =>
                  setDraft({ ...draft, teams: draft.teams.map((t) => (t.id === team.id ? { ...t, name: e.target.value } : t)) })
                }
                className="h-9 min-w-0 flex-1 rounded border border-border bg-background px-2 text-sm"
              />
              <Button
                variant="ghost"
                size="icon"
                aria-label={`Delete team ${team.name}`}
                onClick={() => setDraft({ ...draft, teams: draft.teams.filter((t) => t.id !== team.id) })}
              >
                <X className="h-4 w-4" />
              </Button>
            </div>
            {errors.has(team.id) && <p className="text-xs text-status-blocked">{errors.get(team.id)}</p>}
          </li>
        ))}
      </ul>
      <Button
        variant="outline"
        size="sm"
        className="mt-2"
        onClick={() => setDraft({ ...draft, teams: [...draft.teams, { id: newTeamId(), name: '', members: [] }] })}
      >
        Add team
      </Button>
      <h3 className="mb-1 mt-4 text-sm font-semibold">Bots</h3>
      <ul className="flex flex-col gap-1">
        {bots.map((bot) => (
          <li key={bot.name} className="flex items-center justify-between gap-3 text-sm">
            <span className="truncate">{bot.name}</span>
            <select
              aria-label={`Team of ${bot.name}`}
              value={teamOf(draft, bot.name) ?? ''}
              onChange={(e) => setDraft(moveBot(draft, bot.name, e.target.value || null))}
              className="h-8 rounded border border-border bg-background px-1 text-sm"
            >
              <option value="">No team</option>
              {draft.teams.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.name || '(new team)'}
                </option>
              ))}
            </select>
          </li>
        ))}
      </ul>
      {save.error && <p className="mt-2 text-sm text-status-blocked">{errorText(save.error)}</p>}
      <div className="flex justify-end gap-2 pt-4">
        <Button variant="outline" size="sm" onClick={onClose}>
          Cancel
        </Button>
        <Button
          size="sm"
          disabled={errors.size > 0 || save.isPending}
          onClick={() => save.mutate(trimNames(draft), { onSuccess: onClose })}
        >
          Save
        </Button>
      </div>
    </Modal>
  )
}
