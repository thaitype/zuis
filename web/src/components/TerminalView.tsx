import { useRef, useState } from 'react'
import { errorText } from '@/api/errors'
import { useScreen } from '@/api/hooks'
import { MAX_LINES, MIN_LINES, nextDepth } from '@/lib/peekDepth'
import { useGrowUp } from '@/lib/useReachTop'

/** The screen of a running bot as plain text. It holds still while scrolled up. */
export function TerminalView({ name }: { name: string }) {
  const [lines, setLines] = useState(MIN_LINES)
  const [held, setHeld] = useState<{ text: string; lines: number } | null>(null)
  const screen = useScreen(name, lines)
  const live = screen.data?.text ?? ''

  // Scrolled up, the text changes only when a deeper capture arrives.
  if (held && held.lines !== lines && !screen.isPlaceholderData && screen.data) setHeld({ text: live, lines })
  const text = held ? held.text : live

  const ref = useRef<HTMLPreElement>(null)
  const onScroll = useGrowUp(ref, text, {
    onLeaveBottom: () => setHeld({ text: live, lines }),
    onBottom: () => {
      setHeld(null)
      setLines((n) => nextDepth(n, 'bottom'))
    },
    onTop: () => {
      if (lines >= MAX_LINES || screen.isPlaceholderData) return false
      setLines(nextDepth(lines, 'top'))
      return true
    },
  })

  return (
    <pre
      ref={ref}
      onScroll={onScroll}
      data-testid="terminal"
      tabIndex={0}
      className="m-0 min-h-0 flex-1 overflow-auto bg-terminal-bg p-3 font-mono text-xs leading-5 text-terminal-fg"
    >
      {screen.isError ? errorText(screen.error) : text}
    </pre>
  )
}
