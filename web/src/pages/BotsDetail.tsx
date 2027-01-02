import { ArrowLeft, Info, Keyboard, PanelRight, ScrollText } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { Panel, PanelGroup, PanelResizeHandle } from 'react-resizable-panels'
import { Link, useNavigate, useParams } from 'react-router'
import { errorText, interruptErrorText } from '@/api/errors'
import { agentLabel } from '@/lib/labels'
import { useApi } from '@/api/context'
import { useAction, useSessions, useStart } from '@/api/hooks'
import { useBotEvents } from '@/api/useBotEvents'
import type { SessionInfo } from '@/api/types'
import type { BotInfo } from '@/api/types'
import { Avatar } from '@/components/Avatar'
import { BotDetailsModal } from '@/components/BotDetailsModal'
import { Composer } from '@/components/Composer'
import { BotQueue } from '@/components/queue/BotQueue'
import { StopBotConfirm, SwitchSessionConfirm } from '@/components/queue/Stops'
import { waysOf, type Mode } from '@/components/queue/ways'
import { NotReady } from '@/components/queue/NotReady'
import { KeyBar } from '@/components/KeyBar'
import { SessionPickerModal } from '@/components/SessionPickerModal'
import { SessionId, SessionList } from '@/components/Sessions'
import { SandboxIcon } from '@/components/RuntimeMark'
import { StatusBadge } from '@/components/StatusBadge'
import { TerminalView } from '@/components/TerminalView'
import { TranscriptView } from '@/components/TranscriptView'
import { Confirm } from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Toast } from '@/components/ui/toast'
import { isRunning, knownStatus } from '@/lib/botState'
import { fullWidth } from '@/lib/composerPrefs'
import { keyQueue } from '@/lib/captureKeys'
import { forgetBot } from '@/lib/forget'
import { setKeyCapture, useKeyCapture } from '@/lib/keyCapture'
import { RESIZE_HANDLE } from '@/lib/panels'
import { showRemoved } from '@/lib/removedNotice'
import { isGone, missingWord, removeText, runtimeWords } from '@/lib/runtime'
import { readSessionsOpen, writeLastBot, writeSessionsOpen } from '@/lib/prefs'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { initialView, getStoredView, onBlocked, onChoose, setStoredView, shownView, type View } from '@/lib/viewMode'
import { cn } from '@/lib/utils'
import { useBotsContext, type BotsContext } from './botsContext'

export function BotsDetail() {
  const { name = '' } = useParams()
  const { bots, loaded, listPanel } = useBotsContext()
  const bot = bots.find((b) => b.name === name)
  if (!bot) {
    return <p className="p-6 text-sm text-muted-fg">{loaded ? `There is no bot named ${name}.` : 'Loading…'}</p>
  }
  // A new key drops the temporary view of the bot that was open before.
  return <Bot key={bot.name} bot={bot} listPanel={listPanel} />
}

function Bot({ bot, listPanel }: { bot: BotInfo; listPanel: BotsContext['listPanel'] }) {
  const { name } = bot
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const status = knownStatus(bot.status)
  const running = isRunning(bot)
  const gone = isGone(bot)
  const live = useBotEvents(name)

  const [viewState, setViewState] = useState(() => initialView(getStoredView(name)))
  const next = onBlocked(viewState, status === 'blocked')
  if (next !== viewState) setViewState(next)
  const view = shownView(next)

  const [error, setError] = useState<string | null>(null)
  const [dialog, setDialog] = useState<'details' | 'stop' | 'remove' | 'sessions' | null>(null)
  const [session, setSession] = useState<SessionInfo | null>(null)
  const [sessionsOpen, setSessionsOpen] = useState(readSessionsOpen)
  const sessions = useSessions(name, desktop ? sessionsOpen : dialog === 'sessions')
  const wide = fullWidth.useValue()
  const dismiss = useCallback(() => setError(null), [])
  const failed = { onError: (e: unknown) => setError(errorText(e)) }

  useEffect(() => writeLastBot(name), [name])

  const { start, starting, error: startError } = useStart(name)
  const stop = useAction((api) => api.stop(name))
  // Done before the list is read again, which takes this page away with the bot.
  const remove = useAction(async (api) => {
    const left = await api.remove(name)
    forgetBot(name)
    writeLastBot(null)
    // A docker bot leaves its volume: its name is said where the list is, after this page is gone.
    if (left?.volume) showRemoved({ bot: name, volume: left.volume.name, kept: left.volume.kept })
    navigate('/bots')
  })
  const send = useAction((api, message: { text: string; mode?: Mode }) => api.send(name, message.text, message.mode))
  const keys = useAction((api, key: string) => api.keys(name, [key], bot.epoch))
  const interrupt = useAction((api) => api.interrupt(name))

  // Only where the pane that gets the keys is in sight, and there is a real keyboard.
  const captureOn = useKeyCapture()
  const capturing = captureOn && desktop && view === 'terminal' && running
  const [terminalFocused, setTerminalFocused] = useState(false)
  const armed = capturing && terminalFocused
  const api = useApi()
  const type = useMemo(
    () => keyQueue((items) => api.keys(name, items, bot.epoch), (e) => setError(errorText(e))),
    [api, name, bot.epoch],
  )
  const capture = useMemo(
    () => (capturing ? { onItems: type, onFocusChange: setTerminalFocused, onRefused: setError } : null),
    [capturing, type],
  )

  const choose = (chosen: View) => {
    setStoredView(name, chosen)
    setViewState(onChoose(next, chosen))
  }

  // One switch at a time: a second one would stop what the first is starting.
  const switching = stop.isPending || starting

  // Only a running bot loses something by it, so only then is it asked.
  const pick = (to: SessionInfo) => (running ? setSession(to) : start({ session: to.id }))

  async function switchTo(to: SessionInfo) {
    try {
      if (running) await stop.mutateAsync()
    } catch (e) {
      return setError(errorText(e))
    }
    start({ session: to.id })
  }

  const toggleSessions = () => {
    if (!desktop) return setDialog('sessions')
    setSessionsOpen(!sessionsOpen)
    writeSessionsOpen(!sessionsOpen)
  }


  const main = (
    <div className="flex min-h-0 flex-1 flex-col">
      <header className="flex flex-wrap items-center gap-2 border-b border-border px-3 py-2">
        {!desktop && (
          <Link to="/bots" aria-label="Back to the bot list" className="p-1 text-muted-fg">
            <ArrowLeft className="h-5 w-5" />
          </Link>
        )}
        <Avatar name={name} />
        <h1 className="min-w-0 truncate text-sm font-semibold">{name}</h1>
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="ghost" size="icon" aria-label="Bot menu">
              <Info className="h-4 w-4" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start">
            <DropdownMenuItem onSelect={() => setDialog('details')}>Details</DropdownMenuItem>
            <DropdownMenuItem disabled={!running} onSelect={() => setDialog('stop')}>
              Stop bot
            </DropdownMenuItem>
            <DropdownMenuItem className="text-status-blocked" onSelect={() => setDialog('remove')}>
              Remove…
            </DropdownMenuItem>
            {listPanel && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuItem onSelect={listPanel.toggle}>
                  {listPanel.collapsed ? 'Show bot panel' : 'Hide bot panel'}
                </DropdownMenuItem>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        <StatusBadge bot={bot} />
        {gone && desktop && <span className="status-tag px-[5px] text-[10px] leading-[14px] font-semibold">gone</span>}
        {/* Where it runs: the shield, and on a phone only that, so the header keeps its line. */}
        <button
          type="button"
          data-testid="runtime-chip"
          title={`${runtimeWords(bot)} · details`}
          aria-label={desktop ? undefined : runtimeWords(bot)}
          onClick={() => setDialog('details')}
          className="flex h-6 items-center gap-1 rounded-full border border-border px-2 text-xs text-muted-fg hover:bg-raised max-md:h-9 max-md:w-9 max-md:justify-center max-md:px-0"
        >
          <SandboxIcon sandboxed={bot.sandboxed} className="h-3.5 w-3.5" />
          <span className="max-md:hidden">{runtimeWords(bot)}</span>
        </button>
        <span className="ml-auto" />
        <Button asChild variant="ghost" size="sm" className="gap-1.5 max-md:h-9 max-md:w-9 max-md:px-0">
          <Link to={`/logs?bot=${encodeURIComponent(name)}`} aria-label={`Logs of ${name}`} title="Logs">
            <ScrollText className="h-4 w-4" />
            <span className="max-md:hidden">Logs</span>
          </Link>
        </Button>
        <div role="group" aria-label="View" className="flex rounded-md border border-border bg-raised p-0.5 max-md:order-last max-md:w-full">
          {(['transcript', 'terminal'] as const).map((v) => (
            <button
              key={v}
              type="button"
              aria-pressed={view === v}
              onClick={() => choose(v)}
              className={cn(
                'rounded-[8px] px-3 py-1 text-xs capitalize max-md:flex-1',
                view === v ? 'bg-surface font-semibold shadow-[0_1px_2px_var(--shadow)]' : 'text-muted-fg',
              )}
            >
              {v}
            </button>
          ))}
        </div>
        <Button variant="ghost" size="icon" aria-label="Sessions" title="Sessions" onClick={toggleSessions}>
          <PanelRight className="h-4 w-4" />
        </Button>
      </header>

      {gone ? (
        <div className="flex flex-1 items-center justify-center bg-terminal-bg px-6 text-center text-sm text-terminal-fg">
          <div className="flex max-w-md flex-col gap-1">
            <b>Its {missingWord(bot)} was removed outside zuis.</b>
            <small className="text-xs opacity-80">zuis does not make an empty one in its place. Remove the bot to clear it from the list.</small>
          </div>
        </div>
      ) : view === 'transcript' ? (
        <TranscriptView name={name} working={status === 'working'} blocked={status === 'blocked'} constrained={!wide} live={live} />
      ) : running ? (
        <TerminalView key={bot.epoch} name={name} live={live} state={bot.reason} capture={capture} />
      ) : (
        <div className="flex flex-1 items-center justify-center bg-terminal-bg text-sm text-terminal-fg">
          {status === 'created' ? 'Not started yet.' : 'The bot is stopped.'}
        </div>
      )}

      <div data-testid="composer-dock" className="flex flex-col gap-2 px-3 py-2">
        {bot.detail && <p className="text-xs text-muted-fg">{bot.detail}</p>}
        {startError && !starting && (
          <p role="alert" className="text-xs text-status-blocked">
            {errorText(startError)}
          </p>
        )}
        {running ? (
          <>
            {view === 'terminal' && (
              <div className="flex items-center gap-2">
                {/* Buttons for touch, and for a keyboard that is not captured. */}
                {(!desktop || !captureOn) && <KeyBar disabled={keys.isPending} onKey={(key) => keys.mutate(key, failed)} />}
                {desktop && (
                  <button
                    type="button"
                    aria-pressed={captureOn}
                    aria-label="Toggle keyboard capture"
                    onClick={() => setKeyCapture(!captureOn)}
                    className={cn(
                      'ml-auto flex shrink-0 items-center gap-1.5 rounded-sm border px-2 py-1 text-xs',
                      armed ? 'border-accent bg-accent text-accent-fg' : 'border-border text-muted-fg hover:text-foreground',
                    )}
                  >
                    <Keyboard className="h-3 w-3" />
                    <span className={captureOn ? 'font-bold' : undefined}>
                      {armed ? 'Capturing…' : `Keyboard capture: ${captureOn ? 'On' : 'Off'}`}
                    </span>
                  </button>
                )}
              </div>
            )}
            {/* As wide as the composer, and in line with it. */}
            <div className={cn('flex flex-col gap-2 empty:hidden', !wide && 'mx-auto w-full max-w-[820px]')}>
              {bot.waiting_for && (
                <NotReady
                  waitingFor={bot.waiting_for}
                  agent={agentLabel(bot.kind)}
                  home={bot.home}
                  onOpenTerminal={view === 'terminal' ? undefined : () => choose('terminal')}
                />
              )}
              <BotQueue bot={bot} live={live} onError={setError} />
            </div>
            <Composer
              name={name}
              sending={send.isPending}
              onSend={(text, mode) => send.mutateAsync({ text, mode }, failed)}
              ways={waysOf(bot)}
              onInterrupt={status === 'working' ? () => interrupt.mutate(undefined, { onError: (e) => setError(interruptErrorText(e)) }) : undefined}
              interrupting={interrupt.isPending}
              queued={!!bot.waiting}
            />
          </>
        ) : (
          <div className="flex flex-wrap items-center gap-2">
            <span className="min-w-0 flex-1 text-sm text-muted-fg">
              {gone ? (
                <>
                  It cannot start: its {bot.missing === 'volume' && bot.volume ? <>volume <code className="font-mono text-[12.5px] break-all">{bot.volume}</code></> : (bot.missing ?? 'runtime')} is gone.
                </>
              ) : (
                'Start the bot to send messages.'
              )}
            </span>
            {gone && (
              <Button variant="outline" onClick={() => setDialog('remove')}>
                Remove…
              </Button>
            )}
            <Button
              variant="outline"
              disabled={gone || !bot.agent_session || starting}
              title={gone ? 'Its runtime is gone' : bot.agent_session ? undefined : 'No previous session to continue'}
              onClick={() => start({ continue: true })}
            >
              Continue
            </Button>
            <Button disabled={gone || starting} title={gone ? 'Its runtime is gone' : undefined} onClick={() => start({})}>
              {starting ? 'Starting…' : 'Start'}
            </Button>
          </div>
        )}
      </div>
    </div>
  )

  return (
    <>
      {/* One tree with and without the list: another one would open the page anew. */}
      <PanelGroup direction="horizontal" autoSaveId="zuis-bots-detail-h" className="min-h-0 flex-1">
        <Panel id="detail-main" order={1} minSize={50} className="flex min-h-0 flex-col">
          {main}
        </Panel>
        {desktop && sessionsOpen && (
          <>
            <PanelResizeHandle aria-label="Resize the session list" className={RESIZE_HANDLE} />
            <Panel id="detail-sessions" order={2} defaultSize={26} minSize={16} className="overflow-y-auto p-2">
              <h2 className="px-2 pb-1 text-xs text-muted-fg">Sessions</h2>
              <SessionId id={bot.agent_session} />
              <SessionList sessions={sessions.data ?? []} disabled={switching} onPick={pick} />
            </Panel>
          </>
        )}
      </PanelGroup>

      {dialog === 'details' && <BotDetailsModal bot={bot} onClose={() => setDialog(null)} />}
      {dialog === 'sessions' && (
        <SessionPickerModal
          sessions={sessions.data ?? []}
          currentId={bot.agent_session}
          switchDisabled={switching}
          onSelect={pick}
          onClose={() => setDialog(null)}
        />
      )}
      <StopBotConfirm
        open={dialog === 'stop'}
        name={name}
        waiting={bot.waiting ?? 0}
        onConfirm={() => stop.mutate(undefined, failed)}
        onClose={() => setDialog(null)}
      />
      <Confirm
        open={dialog === 'remove'}
        title={`Remove ${name}?`}
        description={removeText(bot)}
        action="Remove"
        danger
        onConfirm={() => remove.mutate(undefined, failed)}
        onClose={() => setDialog(null)}
      />
      <SwitchSessionConfirm
        open={session !== null}
        name={name}
        session={session?.name ?? ''}
        waiting={bot.waiting ?? 0}
        onConfirm={() => {
          if (session) void switchTo(session)
        }}
        onClose={() => setSession(null)}
      />
      <Toast message={error} onDismiss={dismiss} />
    </>
  )
}
