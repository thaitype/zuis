import { ArrowUpToLine, ChevronDown, CornerDownRight, ListEnd } from 'lucide-react'
import type { ReactNode } from 'react'
import type { Mode, Ways } from '@/components/queue/ways'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { cn } from '@/lib/utils'

const WORD = { queue: 'Queue', steer: 'Steer' }
const ICON = { queue: ListEnd, steer: CornerDownRight }

/**
 * The button says what one click does, and the menu beside it has each way. A
 * way picked there is for this message only (@ref CORE-14).
 */
export function SplitSend({
  ways,
  disabled,
  onSend,
}: {
  ways: Ways
  disabled: boolean
  /** No mode: the bot's default. */
  onSend: (mode?: Mode) => void
}) {
  const Icon = ICON[ways.button]
  const tag = (mode: 'queue' | 'steer') =>
    ways.def === mode ? 'Profile default' : mode === 'queue' && ways.steerOff ? 'Used on this bot' : undefined
  return (
    <span className={cn('inline-flex h-9 items-stretch rounded-full bg-accent text-accent-fg', disabled && 'opacity-50')}>
      <button
        type="button"
        data-testid="send"
        aria-label={`Send: ${WORD[ways.button]}`}
        disabled={disabled}
        className="flex items-center gap-1.5 rounded-l-full pr-2.5 pl-3.5 text-sm font-medium"
        onClick={() => onSend()}
      >
        <Icon className="h-4 w-4" /> {WORD[ways.button]}
      </button>
      <span className="my-2 w-px bg-accent-fg/40" />
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button type="button" aria-label="Other ways to send" disabled={disabled} className="flex items-center rounded-r-full pr-3 pl-2">
            <ChevronDown className="h-4 w-4" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-[370px] max-w-[calc(100vw-1rem)]">
          <Way icon={ListEnd} name="Queue" tag={tag('queue')} onSelect={() => onSend('queue')}>
            Waits, and goes when the bot is ready.
          </Way>
          <Way icon={CornerDownRight} name="Steer" tag={tag('steer')} disabled={ways.steerOff} onSelect={() => onSend('steer')}>
            {ways.steerWhy === 'grok' ? (
              <>
                Not on this bot: Grok would hold the text until the turn ends. To allow it, set{' '}
                <code className="font-mono text-[11px]">follow_up_behavior = "steer"</code> in Grok.
              </>
            ) : ways.steerWhy === 'question' ? (
              'Not now: text is never typed into a question.'
            ) : ways.steerWhy === 'no turn' ? (
              'Not now: the bot is not in a turn.'
            ) : (
              'Typed in now, while it works. The bot reads it at its next step.'
            )}
          </Way>
          <Way icon={ArrowUpToLine} name="Send now" onSelect={() => onSend('now')}>
            {ways.now}
          </Way>
        </DropdownMenuContent>
      </DropdownMenu>
    </span>
  )
}

function Way({
  icon: Icon,
  name,
  tag,
  disabled,
  onSelect,
  children,
}: {
  icon: typeof ListEnd
  name: string
  tag?: string
  disabled?: boolean
  onSelect: () => void
  children: ReactNode
}) {
  return (
    // The item dims as a whole when off, but its reason stays readable.
    <DropdownMenuItem disabled={disabled} className="items-start gap-2.5 data-[disabled]:opacity-100" onSelect={onSelect}>
      <Icon className={cn('mt-0.5 h-4 w-4 flex-none', disabled && 'opacity-50')} />
      <span className="flex min-w-0 flex-col">
        <span className="flex items-center gap-2">
          <span className={cn('font-medium', disabled && 'opacity-50')}>{name}</span>
          {tag && <span className="rounded-sm border border-border px-1 text-[11px] text-muted-fg">{tag}</span>}
        </span>
        <span className="text-xs text-muted-fg">{children}</span>
      </span>
    </DropdownMenuItem>
  )
}
