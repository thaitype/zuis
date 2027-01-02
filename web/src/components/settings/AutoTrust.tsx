import { useMutation, useQueryClient } from '@tanstack/react-query'
import { Check } from 'lucide-react'
import { useState } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { useBots, useSettings } from '@/api/hooks'
import { Switch } from '@/components/ui/switch'
import { isRunning } from '@/lib/botState'
import { BOX, Card } from './Card'

const OFF = 'Off. The next new folder asks again. Folders that are trusted stay trusted.'

/** What the switch says once it is on. `running` is unknown without the list. */
function onNote(running: number | undefined): string {
  if (running === undefined) return 'On. The bots that run now use it after their next start.'
  if (running === 0) return 'On. Each bot uses it from its next start.'
  if (running === 1) return 'On. The 1 bot that runs now uses it after its next start.'
  return `On. The ${running} bots that run now use it after their next start.`
}

/** The switch shows what zuisd answered, never what was only asked for. */
export function AutoTrust() {
  const api = useApi()
  const queries = useQueryClient()
  const settings = useSettings()
  const bots = useBots()
  const [changed, setChanged] = useState(false)
  const save = useMutation({
    mutationFn: (auto_trust: boolean) => api.putSettings({ auto_trust }),
    onSuccess: (answer) => {
      queries.setQueryData(['settings'], answer)
      setChanged(true)
    },
  })
  const on = settings.data?.auto_trust ?? false
  const error = save.error ?? settings.error

  return (
    <Card title="Bots">
      <div className={`${BOX} flex gap-4 px-4 py-3`}>
        <div className="min-w-0 flex-1">
          <b className="text-sm font-semibold">Auto trust</b>
          <p className="text-sm text-muted-fg">
            Claude Code and Grok ask once whether you trust a folder. With this on, zuis says yes beforehand for the bot’s own folder, and for no other.
          </p>
          <p className="mt-1 text-xs text-muted-fg">
            For all bots, local and docker, from the next start of each. Turning it off does not take back trust that was given.
          </p>
          {changed && !save.isPending && !save.error && (
            <p role="status" className="mt-2 flex items-center gap-1.5 text-xs font-medium">
              <Check className="h-3.5 w-3.5 flex-none text-status-idle" /> {on ? onNote(bots.data?.filter(isRunning).length) : OFF}
            </p>
          )}
          {error && (
            <p role="alert" className="mt-2 text-xs text-status-blocked">
              {errorText(error)}
            </p>
          )}
        </div>
        <Switch checked={on} label="Auto trust" disabled={!settings.data || save.isPending} onChange={(next) => save.mutate(next)} />
      </div>
    </Card>
  )
}
