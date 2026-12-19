import { useLayoutEffect, useRef, type RefObject, type UIEvent } from 'react'

const NEAR_TOP_PX = 40
const AT_BOTTOM_PX = 8

/**
 * Scrolling of a view that grows upwards: `onTop` once per reach of the top, and
 * the same text stays in place when older content arrives above it. `content`
 * changes whenever what is shown changes. `onTop` returns whether more is
 * coming, or how to find the place again once it has come.
 */
export function useGrowUp(
  ref: RefObject<HTMLElement | null>,
  content: unknown,
  {
    onTop,
    onBottom,
    onLeaveBottom,
  }: { onTop: () => boolean | ((el: HTMLElement) => void); onBottom?: () => void; onLeaveBottom?: () => void },
) {
  const following = useRef(true)
  const anchor = useRef<number | null>(null)
  const restore = useRef<((el: HTMLElement) => void) | null>(null)

  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    if (following.current) {
      el.scrollTop = el.scrollHeight
    } else if (anchor.current !== null && el.scrollHeight > anchor.current) {
      if (restore.current) restore.current(el)
      else el.scrollTop += el.scrollHeight - anchor.current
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
    if (el.scrollTop < NEAR_TOP_PX && anchor.current === null) {
      const more = onTop()
      if (more) {
        anchor.current = el.scrollHeight
        restore.current = typeof more === 'function' ? more : null
      }
    }
  }
}
