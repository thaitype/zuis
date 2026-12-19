import { Keyboard } from 'lucide-react'
import { useEffect, useState, type ClipboardEvent, type KeyboardEvent, type ReactNode } from 'react'
import type { KeyItem } from '@/api/types'
import { itemsFromText, keyFromEvent, MAX_PASTE_CHARS } from '@/lib/captureKeys'
import { cn } from '@/lib/utils'

export interface Capture {
  onItems: (items: KeyItem[]) => void
  onFocusChange: (focused: boolean) => void
  onRefused: (message: string) => void
}

/**
 * While it has the focus, keys and pastes go to the bot. It listens on the way
 * down: xterm inside it takes the focus and would use them up.
 */
export function CaptureArea({ capture, children }: { capture: Capture | null; children: ReactNode }) {
  const [focused, setFocused] = useState(false)
  const onFocusChange = capture?.onFocusChange

  // Gone without a blur, as when the history opens in its place.
  useEffect(() => () => onFocusChange?.(false), [onFocusChange])

  const focus = (to: boolean) => {
    setFocused(to)
    onFocusChange?.(to)
  }

  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (!capture) return
    e.stopPropagation()
    // Ctrl+C on selected text copies it.
    const selected = e.currentTarget.querySelector('.xterm-selection')?.childElementCount
    if (e.ctrlKey && e.key === 'c' && selected) return
    const item = keyFromEvent(e.nativeEvent)
    if (item === null) return
    e.preventDefault()
    capture.onItems([item])
  }

  function onPaste(e: ClipboardEvent<HTMLDivElement>) {
    if (!capture) return
    e.preventDefault()
    e.stopPropagation()
    const items = itemsFromText(e.clipboardData.getData('text'))
    if (items === null) capture.onRefused(`Paste refused: over ${MAX_PASTE_CHARS} characters.`)
    else if (items.length > 0) capture.onItems(items)
  }

  return (
    <div
      className={cn('relative flex min-h-0 flex-1 flex-col', capture && 'focus-within:ring-1 focus-within:ring-accent focus-within:ring-inset')}
      tabIndex={capture ? 0 : undefined}
      role={capture ? 'group' : undefined}
      aria-label={capture ? 'Terminal output: click to send keystrokes to the bot' : undefined}
      onKeyDownCapture={onKeyDown}
      onPasteCapture={onPaste}
      onFocus={() => focus(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) focus(false)
      }}
    >
      {children}
      {capture && !focused && (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute top-2 right-7 flex items-center gap-1 rounded-full bg-muted/70 px-2 py-0.5 text-xs text-muted-fg"
        >
          <Keyboard className="h-3 w-3" />
          click to capture
        </span>
      )}
    </div>
  )
}
