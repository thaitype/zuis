import type { ReactNode } from 'react'

/** One part of the Settings page. */
export function Card({ title, sub, action, children }: { title: string; sub?: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="mt-6" aria-label={title}>
      <div className="mb-2 flex items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-semibold">{title}</h2>
          {sub && <p className="text-sm text-muted-fg">{sub}</p>}
        </div>
        {action}
      </div>
      {children}
    </section>
  )
}

export const BOX = 'rounded-lg border border-border bg-surface'
