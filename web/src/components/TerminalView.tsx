import { useCallback, useEffect, useLayoutEffect, useRef, useState, type TouchEvent, type WheelEvent } from 'react'
import { useApi } from '@/api/context'
import { errorText } from '@/api/errors'
import { useHistory, useScreen } from '@/api/hooks'
import type { Screen } from '@/api/types'
import { CaptureArea, type Capture } from '@/components/CaptureArea'
import { XtermScreen } from '@/components/XtermScreen'
import { MAX_LINES, nextDepth } from '@/lib/peekDepth'
import { gridFor, type Grid } from '@/lib/paneSize'
import { findRow, rowsOf } from '@/lib/screenText'
import { useGrowUp, useStayAtBottom } from '@/lib/useReachTop'

/** How far a finger moves down at the top before the history opens. */
const PULL_PX = 30
/** How long the box holds still before the pane is given its size. */
const SETTLE_MS = 500

const SCROLLER = 'min-h-0 flex-1 overflow-auto bg-terminal-bg px-2 text-terminal-fg'
// On the terminal's black, whatever the theme.
const LINK = 'px-1 py-1 text-xs text-terminal-fg underline'

const size = (screen: Screen) => ({ cols: screen.cols ?? 80, rows: screen.rows ?? rowsOf(screen.text).length })

/**
 * The screen of a running bot. Scrolling up past it opens what came before,
 * which holds still until the bottom is reached again.
 */
export function TerminalView({
  name,
  live,
  state,
  capture,
}: {
  name: string
  live: boolean
  state: string
  /** `null` while keys are not to be captured. */
  capture: Capture | null
}) {
  const screen = useScreen(name, live)
  // Nothing is told when the screen can no longer be read. The list still sees
  // the bot's state change; reading again then shows why, and polls.
  const { refetch } = screen
  useEffect(() => void refetch({ cancelRefetch: false }), [state, refetch])
  // Counts the connections: zuisd forgets the size when it restarts.
  const [link, setLink] = useState({ live, count: 0 })
  if (link.live !== live) setLink({ live, count: link.count + (live ? 1 : 0) })
  const connection = Math.max(1, link.count)

  // Kept here, so that coming back from the history sends nothing anew.
  const api = useApi()
  const sent = useRef('')
  const resize = useCallback(
    (grid: Grid) => {
      const size = `${connection}:${grid.cols}x${grid.rows}`
      if (sent.current === size) return
      sent.current = size
      api.resize(name, grid).then(
        () => refetch(),
        // The screen stays scaled to fit, and the next change tries again.
        () => (sent.current = ''),
      )
    },
    [api, name, refetch, connection],
  )

  const [history, setHistory] = useState(false)
  const close = useCallback(() => setHistory(false), [])

  return (
    <div className="flex min-h-0 flex-1 flex-col" data-testid="terminal">
      {history ? (
        <History name={name} onLive={close} />
      ) : (
        <Live
          screen={screen.data}
          error={screen.isError ? errorText(screen.error) : null}
          onBack={() => setHistory(true)}
          capture={capture}
          state={state}
          onSize={resize}
        />
      )}
    </div>
  )
}

function Live({
  screen,
  error,
  onBack,
  capture,
  state,
  onSize,
}: {
  screen: Screen | undefined
  error: string | null
  onBack: () => void
  capture: Capture | null
  state: string
  onSize: (grid: Grid) => void
}) {
  const ref = useRef<HTMLDivElement>(null)
  const touch = useRef<number | null>(null)
  const [drawn, setDrawn] = useState(0)
  const atTop = () => (ref.current?.scrollTop ?? 0) <= 0

  // The newest rows are the ones to see when the pane is taller than the view.
  const following = useRef(true)
  useLayoutEffect(() => {
    const el = ref.current
    if (el && following.current) el.scrollTop = el.scrollHeight
  }, [drawn])
  useStayAtBottom(ref, following, drawn)

  const shown = useRef<Grid | null>(null)
  useLayoutEffect(() => {
    shown.current = screen ? size(screen) : null
  })
  const ready = drawn > 0
  useEffect(() => {
    const el = ref.current
    if (!el || !ready) return
    let timer: ReturnType<typeof setTimeout>
    const settle = () => {
      clearTimeout(timer)
      timer = setTimeout(() => {
        const grid = shown.current && gridFor(el, shown.current)
        if (grid) onSize(grid)
      }, SETTLE_MS)
    }
    const box = new ResizeObserver(settle)
    box.observe(el)
    settle()
    return () => {
      box.disconnect()
      clearTimeout(timer)
    }
    // A new state is looked at again: a send that failed may work by now.
  }, [ready, state, onSize])

  return (
    <>
      <div className="flex justify-end bg-terminal-bg px-2">
        <button type="button" className={LINK} onClick={onBack}>
          Earlier output
        </button>
      </div>
      <CaptureArea capture={capture}>
        <div
          ref={ref}
          tabIndex={capture ? undefined : 0}
          className={SCROLLER}
          onScroll={(e) => {
            const el = e.currentTarget
            following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8
          }}
          // On the way down: XtermScreen stops it there.
        onWheelCapture={(e: WheelEvent) => {
            if (e.deltaY < 0 && atTop()) onBack()
          }}
          onTouchStart={(e: TouchEvent) => (touch.current = atTop() ? e.touches[0].clientY : null)}
          onTouchMove={(e: TouchEvent) => {
            if (touch.current !== null && e.touches[0].clientY - touch.current > PULL_PX) onBack()
          }}
        >
          {error ? (
            <p className="p-3 text-sm">{error}</p>
          ) : (
            screen && <XtermScreen text={screen.text} {...size(screen)} onDrawn={() => setDrawn((n) => n + 1)} />
          )}
        </div>
      </CaptureArea>
    </>
  )
}

function History({ name, onLive }: { name: string; onLive: () => void }) {
  const [lines, setLines] = useState(() => nextDepth(0))
  const past = useHistory(name, lines)
  const [drawn, setDrawn] = useState(0)
  const shown = useRef<string[]>([])
  const ref = useRef<HTMLDivElement>(null)

  const onScroll = useGrowUp(ref, drawn, {
    onBottom: onLive,
    onTop: () => {
      if (lines >= MAX_LINES || past.isPlaceholderData || !past.data) return false
      const before = shown.current
      const el = ref.current!
      const rowHeight = el.scrollHeight / Math.max(1, before.length)
      const top = Math.floor(el.scrollTop / rowHeight)
      const within = el.scrollTop - top * rowHeight
      setLines(nextDepth(lines))
      // Found by what the top rows say: more may have come in below as well.
      return (now: HTMLElement) => {
        const after = shown.current
        const row = findRow(before, top, after) ?? top + after.length - before.length
        now.scrollTop = row * (now.scrollHeight / Math.max(1, after.length)) + within
      }
    },
  })

  const data = past.data
  return (
    <>
      <div className="flex items-center justify-end gap-2 bg-terminal-bg px-2 text-xs text-terminal-fg/70">
        <span className="mr-auto">Earlier output, held still</span>
        <button type="button" className={LINK} onClick={onLive}>
          Back to live
        </button>
      </div>
      <div ref={ref} onScroll={onScroll} tabIndex={0} className={SCROLLER} data-testid="history">
        {past.isError ? (
          <p className="p-3 text-sm">{errorText(past.error)}</p>
        ) : (
          data && (
            <XtermScreen
              text={data.text}
              cols={size(data).cols}
              rows={rowsOf(data.text).length}
              onDrawn={() => {
                shown.current = rowsOf(data.text)
                setDrawn((n) => n + 1)
              }}
            />
          )
        )}
      </div>
    </>
  )
}
