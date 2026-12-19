import { useEffect } from 'react'

/** An error said once, in the corner. */
export function Toast({ message, onDismiss }: { message: string | null; onDismiss: () => void }) {
  useEffect(() => {
    if (!message) return
    const id = setTimeout(onDismiss, 5_000)
    return () => clearTimeout(id)
  }, [message, onDismiss])
  if (!message) return null
  return (
    <div
      role="status"
      className="fixed bottom-6 right-6 z-[80] flex max-w-sm items-center gap-3 rounded-lg border border-border bg-surface px-4 py-3 text-sm text-status-blocked shadow-lg"
    >
      <span>{message}</span>
      <button type="button" className="text-muted-fg underline" onClick={onDismiss}>
        Close
      </button>
    </div>
  )
}
