import { cn } from '@/lib/utils'

/** The key names of zuis. */
const KEYS = [
  { key: 'Escape', label: 'Esc' },
  { key: 'Tab', label: 'Tab' },
  { key: 'BackTab', label: 'Shift Tab' },
  { key: 'Up', label: '↑' },
  { key: 'Down', label: '↓' },
  { key: 'Left', label: '←' },
  { key: 'Right', label: '→' },
  { key: 'Enter', label: 'Enter' },
]

export function KeyBar({ disabled, onKey }: { disabled: boolean; onKey: (key: string) => void }) {
  return (
    <div role="group" aria-label="Keys" className="flex flex-wrap gap-1">
      {KEYS.map(({ key, label }) => (
        <button
          key={key}
          type="button"
          aria-label={`Send ${key} key`}
          disabled={disabled}
          onClick={() => onKey(key)}
          className={cn(
            'min-h-8 min-w-10 rounded-sm border border-border px-2 py-0.5 font-mono text-xs',
            'hover:bg-raised disabled:cursor-not-allowed disabled:opacity-40',
          )}
        >
          {label}
        </button>
      ))}
    </div>
  )
}
