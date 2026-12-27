import { showRemoved, useRemovedNotice } from '@/lib/removedNotice'

/**
 * Said after a docker bot is removed, which names the volume left behind. Not an
 * error, and it does not go by itself: the name of a volume is worth copying.
 */
export function RemovedToast() {
  const notice = useRemovedNotice()
  if (!notice) return null
  return (
    <div
      role="status"
      className="fixed right-6 bottom-6 z-[80] flex max-w-sm items-start gap-3 rounded-lg border border-border bg-surface px-4 py-3 text-sm text-foreground shadow-lg max-md:right-3 max-md:bottom-3 max-md:left-3 max-md:max-w-none"
    >
      <span className="min-w-0 break-words">
        {notice.bot} is removed. Its volume <code className="font-mono text-[13px] break-all">{notice.volume}</code>{' '}
        {notice.kept ? 'is kept' : 'was already gone'}.
      </span>
      <button type="button" className="flex-none text-muted-fg underline" onClick={() => showRemoved(null)}>
        Dismiss
      </button>
    </div>
  )
}
