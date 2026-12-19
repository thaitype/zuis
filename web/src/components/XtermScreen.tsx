import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { frame } from '@/lib/screenText'
import { createTerm, type Term } from '@/lib/xterm'

/** Smaller than this cannot be read: a wider pane is scrolled sideways. */
const MIN_ZOOM = 0.6

/**
 * Screen text in an xterm of the given size, made smaller to fit the width of
 * what holds it. The size is the pane's, never the window's: lines that wrap
 * differently would break what the program drew.
 */
export function XtermScreen({
  text,
  cols,
  rows,
  onDrawn,
}: {
  text: string
  cols: number
  rows: number
  onDrawn?: () => void
}) {
  const outer = useRef<HTMLDivElement>(null)
  const host = useRef<HTMLDivElement>(null)
  const term = useRef<Term | null>(null)
  const drawn = useRef(onDrawn)
  const [zoom, setZoom] = useState(1)

  useLayoutEffect(() => {
    drawn.current = onDrawn
  })

  useEffect(() => {
    term.current = createTerm(host.current!, cols, rows)
    return () => {
      term.current?.dispose()
      term.current = null
    }
    // Made once; a new size is applied below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  useEffect(() => {
    term.current?.resize(cols, rows)
    term.current?.write(frame(text), () => {
      const natural = host.current?.querySelector<HTMLElement>('.xterm-screen')?.offsetWidth
      const room = outer.current?.clientWidth
      if (natural && room) setZoom(Math.min(1, Math.max(MIN_ZOOM, room / natural)))
      drawn.current?.()
    })
  }, [text, cols, rows])

  return (
    // xterm takes the wheel for itself even with nothing to scroll, which would
    // leave the view around it unmoved. It is kept from getting there.
    <div ref={outer} className="w-full" onWheelCapture={(e) => e.stopPropagation()}>
      {/* Its hidden input sits under the cursor, past the last row: not to be scrolled to. */}
      <div ref={host} className="w-max overflow-hidden" style={{ zoom }} />
    </div>
  )
}
