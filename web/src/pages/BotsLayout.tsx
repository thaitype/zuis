import { useState } from 'react'
import { Panel, PanelGroup, PanelResizeHandle } from 'react-resizable-panels'
import { Outlet, useParams } from 'react-router'
import { errorText } from '@/api/errors'
import { useBots, useTeams } from '@/api/hooks'
import { AddBotDialog } from '@/components/AddBotDialog'
import { BotList } from '@/components/BotList'
import { ManageTeamsDialog } from '@/components/ManageTeamsDialog'
import { RESIZE_HANDLE } from '@/lib/panels'
import { useIsDesktop } from '@/lib/useMediaQuery'
import type { BotsContext } from './botsContext'

/** The list on the left and the bot on the right; on a phone, one of the two. */
export function BotsLayout() {
  const desktop = useIsDesktop()
  const open = useParams().name !== undefined
  const query = useBots()
  const [adding, setAdding] = useState(false)
  // Held here and not by the list, which a narrow window drops from a bot's page.
  const [managing, setManaging] = useState(false)
  const teams = useTeams().data
  const context: BotsContext = { bots: query.data ?? [], loaded: query.data !== undefined, addBot: () => setAdding(true) }
  const list = (
    <BotList bots={context.bots} loading={query.isPending} none={!desktop && query.data?.length === 0} onAdd={context.addBot} onManage={() => setManaging(true)} />
  )

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {query.isError && (
        <p role="alert" className="bg-status-blocked/15 px-3 py-1 text-sm text-status-blocked">
          {errorText(query.error)}
        </p>
      )}
      {/* One tree at every width: another one would open the bot's page anew. */}
      <PanelGroup direction="horizontal" autoSaveId="zuis-bots-h" className="min-h-0 flex-1">
        {(desktop || !open) && (
          <Panel id="bots-list" order={1} defaultSize={desktop ? 26 : 100} minSize={18} className="flex min-h-0 flex-col bg-surface">
            {list}
          </Panel>
        )}
        {desktop && <PanelResizeHandle aria-label="Resize the bot list" className={RESIZE_HANDLE} />}
        {(desktop || open) && (
          <Panel id="bots-main" order={2} minSize={40} className="flex min-h-0 flex-col">
            <Outlet context={context} />
          </Panel>
        )}
      </PanelGroup>
      {managing && teams && <ManageTeamsDialog doc={teams} bots={context.bots} onClose={() => setManaging(false)} />}
      {adding && <AddBotDialog onClose={() => setAdding(false)} />}
    </div>
  )
}
