import { Moon, Settings, Sun } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link } from 'react-router'
import { Button } from '@/components/ui/button'
import { toggleTheme, useTheme } from '@/lib/theme'

export function TopBar({ children }: { children?: ReactNode }) {
  const theme = useTheme()
  return (
    <header className="brand-line relative flex h-13 flex-none items-center justify-between bg-surface px-3.5">
      <Link to="/bots" className="flex items-center gap-2 text-xl leading-none font-extrabold tracking-[-0.03em]">
        <img src="/favicon.svg" alt="" className="h-[26px] w-[26px]" />
        zuis
        <span className="text-xs font-normal tracking-normal text-muted-fg">{__ZUIS_VERSION__}</span>
      </Link>
      <div className="flex items-center gap-1">
        <Button asChild variant="ghost" size="icon">
          <Link to="/profiles" aria-label="Profiles" title="Profiles">
            <Settings className="h-4 w-4" />
          </Link>
        </Button>
        <Button
          variant="ghost"
          size="icon"
          onClick={toggleTheme}
          aria-label={theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme'}
        >
          {theme === 'dark' ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
        </Button>
        {children}
      </div>
    </header>
  )
}
