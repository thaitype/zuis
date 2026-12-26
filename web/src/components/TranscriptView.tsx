import { ChevronDown, ChevronRight } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router'
import { ApiError } from '@/api/client'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { useBots, useTranscriptGap, useTranscriptTail } from '@/api/hooks'
import type { ToolCall, Turn } from '@/api/types'
import { BotMark } from '@/components/BotMark'
import { Markdown } from '@/components/Markdown'
import { groupBotRuns, type BotBubble } from '@/lib/botMessage'
import { buildDisplayItems, groupHeader, type ToolGroup } from '@/lib/displayItems'
import { addEarlier, earlierOffset, EMPTY_LIST, entries, firstGap, mergeWindow } from '@/lib/mergeWindow'
import { useGrowUp } from '@/lib/useReachTop'
import { cn } from '@/lib/utils'

const WINDOW = 60

function Fold({ label, children }: { label: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(false)
  return (
    <div className="w-full text-xs">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="flex w-full items-center gap-1.5 rounded-sm px-2 py-0.5 text-left text-muted-fg hover:bg-raised"
      >
        {open ? <ChevronDown size={11} /> : <ChevronRight size={11} />}
        <span className="min-w-0 flex-1 truncate">{label}</span>
      </button>
      {open && <div className="mt-0.5 flex flex-col gap-0.5 pl-3">{children}</div>}
    </div>
  )
}

function Tool({ tool }: { tool: ToolCall }) {
  return (
    <Fold label={<span className={cn(tool.is_error && 'text-status-blocked')}>{tool.name}</span>}>
      <pre className="overflow-x-auto rounded-sm bg-raised p-2 font-mono">{JSON.stringify(tool.input, null, 2)}</pre>
      {tool.result && <pre className="max-h-60 overflow-auto rounded-sm bg-raised p-2 font-mono">{tool.result}</pre>}
    </Fold>
  )
}

function Group({ group, working }: { group: ToolGroup; working: boolean }) {
  return (
    <Fold label={groupHeader(group, working)}>
      {group.tools.map((tool) => (
        <Tool key={tool.id} tool={tool} />
      ))}
    </Fold>
  )
}

/** What a bubble holds: code and inline code stand on the page colour, as in the person's bubble. */
const BUBBLE_CODE = '[&_pre]:border [&_pre]:border-border [&_pre]:bg-surface [&_:not(pre)>code]:bg-surface'

/** The right-hand corners of bubble `i` of `n` (C10-3): 14px at the top of the first, 5px elsewhere. */
function corners(i: number, n: number) {
  if (n === 1) return 'rounded-[14px_14px_5px_14px]'
  return i === 0 ? 'rounded-[14px_14px_5px_14px]' : 'rounded-[14px_5px_5px_14px]'
}

function BotName({ bot, gone }: { bot: string; gone: boolean }) {
  if (gone) {
    return (
      <span title={`${bot} no longer exists`} className="flex min-w-0 items-center gap-1.5">
        <span className="min-w-0 truncate text-muted-fg">{bot}</span>
        <span className="flex-none font-normal text-hint-fg">· removed</span>
      </span>
    )
  }
  return (
    <Link
      to={`/bots/${bot}`}
      title={`Open ${bot}`}
      className="min-w-0 truncate rounded-sm text-bot-msg-name hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
    >
      {bot}
    </Link>
  )
}

/** Messages from one bot, one after the other: the first bubble has the header (C10-2, C10-3). */
function BotRun({ bot, bubbles, gone }: { bot: string; bubbles: BotBubble[]; gone: boolean }) {
  return (
    <div className="flex max-w-[80%] min-w-0 flex-col items-end gap-[3px] self-end max-md:max-w-[88%]">
      {bubbles.map((bubble, i) => (
        <div
          key={bubble.key}
          role="group"
          aria-label={`Message from bot ${bot}`}
          className={cn(
            'max-w-full min-w-0 border border-bot-msg-border bg-bot-msg px-3 py-2 text-sm text-foreground',
            corners(i, bubbles.length),
            BUBBLE_CODE,
          )}
        >
          {i === 0 && (
            <div className="mb-1 flex min-w-0 items-center gap-1.5 text-xs font-semibold tracking-[0.01em]">
              <BotMark name={bot} on="surface" gone={gone} decorative />
              <BotName bot={bot} gone={gone} />
            </div>
          )}
          <Markdown text={bubble.body} breaks />
        </div>
      ))}
    </div>
  )
}

function TurnRow({ turn }: { turn: Turn }) {
  if (turn.role === 'human') {
    return (
      <div className="max-w-[80%] self-end rounded-xl rounded-br-[5px] border border-border bg-raised px-3 py-2 text-sm max-md:max-w-[88%] [&_pre]:bg-surface">
        <Markdown text={turn.text ?? ''} breaks />
      </div>
    )
  }
  if (turn.role === 'event') return <p className="truncate text-xs text-muted-fg">{turn.text}</p>
  if (turn.role === 'compact_summary') {
    return (
      <Fold label="Conversation compacted">
        <Markdown text={turn.text ?? ''} />
      </Fold>
    )
  }
  return (
    <div className="max-w-[90%] text-sm">
      {turn.text && <Markdown text={turn.text} />}
      {turn.tools.map((tool) => (
        <Tool key={tool.id} tool={tool} />
      ))}
    </div>
  )
}

export function TranscriptView({
  name,
  working,
  blocked,
  constrained,
  live,
}: {
  name: string
  working: boolean
  blocked: boolean
  constrained: boolean
  live: boolean
}) {
  const api = useApi()
  const [list, setList] = useState(EMPTY_LIST)
  const [earlier, setEarlier] = useState(false)
  const tail = useTranscriptTail(name, WINDOW, live)

  // Nothing is seen yet, also when the answer is already there from an earlier look.
  const [seen, setSeen] = useState<typeof tail.data>(undefined)
  if (tail.data && tail.data !== seen) {
    setSeen(tail.data)
    setList(mergeWindow(list, tail.data, 0))
  }

  // From the turn before the hole: its tool calls may have results by now.
  const hole = firstGap(list)
  const gap = useTranscriptGap(name, list.session, hole === null ? null : hole - 1)
  const [filled, setFilled] = useState<typeof gap.data>(undefined)
  if (gap.data && gap.data !== filled) {
    setFilled(gap.data)
    setList(addEarlier(list, gap.data, 0))
  }

  const ref = useRef<HTMLDivElement>(null)
  const onScroll = useGrowUp(ref, list.byIndex.size, {
    onTop: () => {
      const offset = earlierOffset(list)
      if (offset === null || earlier) return false
      setEarlier(true)
      void api
        .transcript(name, WINDOW, offset)
        .then((window) => setList((now) => addEarlier(now, window, offset)))
        .finally(() => setEarlier(false))
      return true
    },
  })

  // A screen taller than the first window has nothing to scroll: ask for more.
  const offset = earlierOffset(list)
  useEffect(() => {
    const el = ref.current
    if (el && offset !== null && el.clientHeight > 0 && el.scrollHeight <= el.clientHeight) {
      void api.transcript(name, WINDOW, offset).then((window) => setList((now) => addEarlier(now, window, offset)))
    }
  }, [api, name, offset])

  const items = groupBotRuns(buildDisplayItems(entries(list)))
  // Until the list is there, no bot is called removed.
  const bots = useBots().data
  const gone = (bot: string) => bots !== undefined && !bots.some((b) => b.name === bot)
  // A kind of agent that zuisd cannot read has no transcript; that is no fault.
  const noTranscript = tail.error instanceof ApiError && tail.error.code === 'unsupported'

  return (
    <div ref={ref} onScroll={onScroll} data-testid="transcript" className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className={cn('flex flex-col gap-3', constrained && 'mx-auto max-w-[820px]')}>
        {earlier && <p className="text-center text-xs text-muted-fg">Loading earlier…</p>}
        {(tail.isSuccess || noTranscript) && items.length === 0 && <p className="text-sm text-muted-fg">Nothing here yet.</p>}
        {items.map((item) =>
          item.kind === 'turn' ? (
            <TurnRow key={item.key} turn={item.turn} />
          ) : item.kind === 'botrun' ? (
            <BotRun key={item.key} bot={item.bot} bubbles={item.bubbles} gone={gone(item.bot)} />
          ) : (
            <Group key={item.key} group={item.group} working={working} />
          ),
        )}
        {tail.isError && !noTranscript && (
          <p role="alert" className="text-sm text-status-blocked">
            {errorText(tail.error)}
          </p>
        )}
        {working && (
          <div role="status" aria-label="The bot is working" className="flex w-fit gap-1 rounded-2xl bg-raised px-3 py-2">
            {['-0.3s', '-0.15s', '0s'].map((delay) => (
              <span key={delay} style={{ animationDelay: delay }} className="h-1.5 w-1.5 animate-bounce rounded-full bg-raised-fg" />
            ))}
          </div>
        )}
        {blocked && (
          <span className="w-fit rounded-full bg-status-blocked/15 px-2 py-0.5 text-xs text-status-blocked">blocked</span>
        )}
      </div>
    </div>
  )
}
