import { useLayoutEffect, useRef, type RefObject, type UIEvent } from 'react'

const NEAR_TOP_PX = 40
const AT_BOTTOM_PX = 8

/**
 * A view that was at the bottom stays there when it is resized and its text
 * wraps anew, which no scroll event tells.
 */
export function useStayAtBottom(ref: RefObject<HTMLElement | null>, following: RefObject<boolean>, content: unknown) {
  useLayoutEffect(() => {
    const el = ref.current
    if (!el || typeof ResizeObserver === 'undefined') return
    const sizes = new ResizeObserver(() => {
      if (following.current) el.scrollTop = el.scrollHeight
    })
    sizes.observe(el)
    if (el.firstElementChild) sizes.observe(el.firstElementChild)
    return () => sizes.disconnect()
  }, [ref, following, content])
}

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
  useStayAtBottom(ref, following, content)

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
