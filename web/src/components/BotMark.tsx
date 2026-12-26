import { cn } from '@/lib/utils'

/**
 * The mark of a bot: a circle with its first letter. `gone` is a bot that no longer exists:
 * an outline and no fill. Chat and send log use this one.
 */
export function BotMark({
  name,
  title,
  on = 'raised',
  gone = false,
  decorative = false,
}: {
  name: string
  title?: string
  on?: 'raised' | 'surface'
  gone?: boolean
  decorative?: boolean
}) {
  return (
    <span
      title={title}
      aria-hidden={decorative ? 'true' : undefined}
      className={cn(
        'inline-flex h-5 w-5 flex-none items-center justify-center rounded-full text-[10px] font-bold',
        gone ? 'border border-dashed border-hint-fg text-hint-fg' : cn('text-accent-ink', on === 'surface' ? 'bg-surface' : 'bg-raised'),
      )}
    >
      {name[0].toUpperCase()}
    </span>
  )
}
