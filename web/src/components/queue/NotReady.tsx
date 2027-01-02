import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { Button } from '@/components/ui/button'

/**
 * Why a bot is not ready, and what a person does about it (@ref CORE-15).
 * `waitingFor` is what zuisd answered, and a value not known here has the words
 * of `other`.
 */
export function NotReady({
  waitingFor,
  agent,
  home,
  onOpenTerminal,
}: {
  waitingFor: string
  /** The agent's name, such as Claude Code. */
  agent: string
  home: string
  /** Left out where the terminal is already shown. */
  onOpenTerminal?: () => void
}) {
  const [title, text] = words(waitingFor, agent, home, !onOpenTerminal)
  return (
    <div
      role="status"
      className="flex items-center gap-3 rounded-xl border border-[color-mix(in_srgb,var(--status-blocked)_40%,var(--surface))] bg-[color-mix(in_srgb,var(--status-blocked)_6%,var(--surface))] px-3 py-2"
    >
      <span data-status="blocked" className="pl-0.5">
        <span className="status-dot block" />
      </span>
      <span className="min-w-0 flex-1">
        <b className="block text-[13px] font-semibold">{title}</b>
        <span className="block text-xs text-muted-fg">{text}</span>
      </span>
      {onOpenTerminal && (
        <Button variant="outline" size="sm" className="bg-surface" onClick={onOpenTerminal}>
          Open terminal
        </Button>
      )}
    </div>
  )
}

function words(waitingFor: string, agent: string, home: string, inSight: boolean): [string, ReactNode] {
  switch (waitingFor) {
    case 'permission':
      return ['Waits for your permission', `Answer the question in the terminal${inSight ? ' above' : ''}. Messages wait until then.`]
    case 'trust':
      return [
        'Waits for trust in its folder',
        <>
          {agent} asks whether you trust <code className="font-mono">{home}</code>. Answer in the terminal, or turn on{' '}
          <Link to="/settings" className="text-accent-ink underline">
            Auto trust
          </Link>{' '}
          for the next start.
        </>,
      ]
    case 'sign_in':
      return ['Not signed in', `Sign in to ${agent} in the terminal. Messages wait until then.`]
    // Make ready is not on this page yet, so these two send to the terminal.
    case 'picker':
      return ['A menu is open in the terminal', 'Close it in the terminal. Messages wait until then.']
    case 'draft':
      return ['There is text in the input box', 'Someone may be typing it in the terminal. Messages wait until the box is empty.']
    default:
      return ['Not ready for a message', 'Look at the terminal. Messages wait until then.']
  }
}
