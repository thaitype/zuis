import type { ReactNode } from 'react'
import { Link, useMatch } from 'react-router'

/** The logo takes back to the bots. On the other pages it is followed by where the page is. */
export function TopBar({ children }: { children?: ReactNode }) {
  const logs = useMatch('/logs')
  const settings = useMatch('/settings')
  const page = logs ? 'Logs' : settings ? 'Settings' : null
  return (
    <header className="brand-line relative flex h-13 flex-none items-center justify-between bg-surface px-3.5">
      <div className="flex min-w-0 items-center gap-2 text-xl leading-none font-extrabold tracking-[-0.03em]">
        <Link to="/bots" className="flex items-center gap-2">
          <img src="/favicon.svg" alt="" className="h-[26px] w-[26px]" />
          zuis
        </Link>
        {page && <span className="text-base font-medium tracking-normal text-muted-fg">/ {page}</span>}
      </div>
      <div className="flex items-center gap-1">{children}</div>
    </header>
  )
}
