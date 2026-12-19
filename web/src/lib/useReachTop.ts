import { useLayoutEffect, useRef, type RefObject, type UIEvent } from 'react'

const NEAR_TOP_PX = 40
const AT_BOTTOM_PX = 8

/**
 * Scrolling of a view that grows upwards: `onTop` once per reach of the top, and
 * the same text stays in place when older content arrives above it. `content`
 * changes whenever what is shown changes.
 */
export function useGrowUp(
  ref: RefObject<HTMLElement | null>,
  content: unknown,
  { onTop, onBottom, onLeaveBottom }: { onTop: () => boolean; onBottom?: () => void; onLeaveBottom?: () => void },
) {
  const following = useRef(true)
  const anchor = useRef<number | null>(null)

  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    if (following.current) {
      el.scrollTop = el.scrollHeight
    } else if (anchor.current !== null && el.scrollHeight > anchor.current) {
      el.scrollTop += el.scrollHeight - anchor.current
      anchor.current = null
    }
  }, [ref, content])

  return (event: UIEvent<HTMLElement>) => {
    const el = event.currentTarget
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < AT_BOTTOM_PX
    if (atBottom) {
      if (!following.current) onBottom?.()
      following.current = true
      anchor.current = null
      return
    }
    if (following.current) onLeaveBottom?.()
    following.current = false
    if (el.scrollTop < NEAR_TOP_PX && anchor.current === null && onTop()) anchor.current = el.scrollHeight
  }
}
