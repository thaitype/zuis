import { ChevronRight } from 'lucide-react'
import { useRef, useState } from 'react'
import { Panel, PanelGroup, PanelResizeHandle, type ImperativePanelHandle } from 'react-resizable-panels'
import { Outlet, useParams } from 'react-router'
import { errorText } from '@/api/errors'
import { useBots, useTeams } from '@/api/hooks'
import { AddBotDialog } from '@/components/AddBotDialog'
import { BotList } from '@/components/BotList'
import { ManageTeamsDialog } from '@/components/ManageTeamsDialog'
import { RemovedToast } from '@/components/RemovedToast'
import { RESIZE_HANDLE } from '@/lib/panels'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { cn } from '@/lib/utils'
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
  // Saved with the sizes of the panels, so a reload keeps it.
  const listPanel = useRef<ImperativePanelHandle>(null)
  const [collapsed, setCollapsed] = useState(false)
  const toggle = () => (collapsed ? listPanel.current?.expand() : listPanel.current?.collapse())
  const context: BotsContext = {
    bots: query.data ?? [],
    loaded: query.data !== undefined,
    addBot: () => setAdding(true),
    listPanel: desktop ? { collapsed, toggle } : undefined,
  }
  const list = (
    <BotList bots={context.bots} loading={query.isPending} none={!desktop && query.data?.length === 0} onAdd={context.addBot} onManage={() => setManaging(true)} />
  )

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      {query.isError && (
        <p role="alert" className="bg-status-blocked/15 px-3 py-1 text-sm text-status-blocked">
          {errorText(query.error)}
        </p>
      )}
      {/* One tree at every width: another one would open the bot's page anew. */}
      {/* Room for the button that shows the list, so that it covers nothing. */}
      <PanelGroup direction="horizontal" autoSaveId="zuis-bots-h" className={cn('min-h-0 flex-1', desktop && collapsed && 'pl-[18px]')}>
        {(desktop || !open) && (
          <Panel
            id="bots-list"
            ref={listPanel}
            order={1}
            defaultSize={desktop ? 26 : 100}
            minSize={18}
            collapsible={desktop}
            collapsedSize={0}
            onCollapse={() => setCollapsed(true)}
            onExpand={() => setCollapsed(false)}
            className="flex min-h-0 flex-col bg-surface"
          >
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
      {desktop && collapsed && (
        <button
          type="button"
          aria-label="Show bot panel"
          title="Show bot panel"
          onClick={toggle}
          className="absolute top-1/2 left-0 z-10 flex -translate-y-1/2 items-center justify-center rounded-r-md border border-l-0 border-border bg-surface py-2 text-muted-fg transition-colors hover:bg-raised hover:text-foreground"
        >
          <ChevronRight className="h-4 w-4" />
        </button>
      )}
      {managing && teams && <ManageTeamsDialog doc={teams} bots={context.bots} onClose={() => setManaging(false)} />}
      {adding && <AddBotDialog onClose={() => setAdding(false)} />}
      <RemovedToast />
    </div>
  )
}
