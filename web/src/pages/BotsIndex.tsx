import { Navigate } from 'react-router'
import { EmptyBots } from '@/components/EmptyBots'
import { readLastBot } from '@/lib/prefs'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { useBotsContext } from './botsContext'

/** On a wide screen the last bot opens again. */
export function BotsIndex() {
  const desktop = useIsDesktop()
  const { bots, loaded, addBot } = useBotsContext()
  const last = desktop ? readLastBot() : null
  if (last && bots.some((b) => b.name === last)) return <Navigate replace to={`/bots/${last}`} />

  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
      {loaded && bots.length === 0 ? (
        <EmptyBots onAdd={addBot} />
      ) : (
        <p className="text-sm text-muted-fg">Pick a bot from the list.</p>
      )}
    </div>
  )
}
