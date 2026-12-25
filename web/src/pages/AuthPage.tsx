import type { FormEvent, ReactNode } from 'react'

/** The frame of the setup and the login: the name, a title, a form. */
export function AuthPage({
  title,
  intro,
  onSubmit,
  error,
  children,
}: {
  title: string
  intro?: ReactNode
  onSubmit: () => void
  error?: string
  children: ReactNode
}) {
  return (
    <main className="flex min-h-dvh items-center justify-center bg-background p-4 text-foreground">
      <form
        className="flex w-full max-w-sm flex-col gap-3 rounded-lg border border-border bg-surface p-5"
        onSubmit={(e: FormEvent) => {
          e.preventDefault()
          onSubmit()
        }}
      >
        <div className="flex items-center gap-2 text-xl leading-none font-extrabold tracking-[-0.03em]">
          <img src="/favicon.svg" alt="" className="h-[26px] w-[26px]" />
          zuis
        </div>
        <h1 className="text-base font-semibold">{title}</h1>
        {intro && <p className="text-sm text-muted-fg">{intro}</p>}
        {children}
        {error && (
          <p role="alert" className="text-sm text-status-blocked">
            {error}
          </p>
        )}
      </form>
    </main>
  )
}

export const FIELD = 'h-9 rounded-md border border-border bg-background px-2'
