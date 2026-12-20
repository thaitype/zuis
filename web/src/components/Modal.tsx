import { X } from 'lucide-react'
import { useEffect, useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

/** A sheet on a phone, a centred panel from tablet width up. Escape and the backdrop close it. */
export function Modal({ title, onClose, children }: { title: string; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null)

  useEffect(() => {
    let before = document.activeElement as HTMLElement | null
    // A menu that opened this gives the focus back to its button once it has
    // closed. It is taken from there, or Escape would not reach the dialog.
    const takeBack = (e: FocusEvent) => {
      const at = e.target as HTMLElement
      if (at.getAttribute('aria-haspopup') !== 'menu' || ref.current?.contains(at)) return
      before = at
      ref.current?.focus()
    }
    document.addEventListener('focusin', takeBack)
    if (!ref.current?.contains(document.activeElement)) ref.current?.focus()
    return () => {
      document.removeEventListener('focusin', takeBack)
      before?.focus()
    }
  }, [])

  return createPortal(
    <div
      className="fixed inset-0 z-[70] flex items-end justify-center bg-scrim text-foreground md:items-center md:p-6"
      onClick={(e) => e.target === e.currentTarget && onClose()}
      onKeyDown={(e) => e.key === 'Escape' && onClose()}
    >
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        className="flex max-h-[85vh] w-full max-w-xl flex-col rounded-t-xl border border-border bg-surface shadow-lg focus:outline-none md:rounded-xl"
      >
        <div className="flex shrink-0 items-center justify-between gap-4 border-b border-border px-4 py-3">
          <h2 className="text-base font-semibold">{title}</h2>
          <button type="button" aria-label="Close" className="rounded-sm p-1 text-muted-fg hover:bg-raised" onClick={onClose}>
            <X className="h-5 w-5" />
          </button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto p-4">{children}</div>
      </div>
    </div>,
    document.body,
  )
}
