import { cn } from '@/lib/utils'

export function Switch({ checked, label, disabled, onChange }: { checked: boolean; label: string; disabled?: boolean; onChange: (checked: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        'relative h-[18px] w-[32px] flex-none rounded-full bg-hint-fg focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:opacity-50',
        checked && 'bg-accent',
      )}
    >
      <span className={cn('absolute top-[2px] left-[2px] h-[14px] w-[14px] rounded-full bg-accent-fg', checked && 'left-[16px]')} />
    </button>
  )
}
