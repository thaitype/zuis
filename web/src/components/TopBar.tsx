import { Moon, Settings, Sun } from 'lucide-react'
import { Link } from 'react-router'
import { Button } from '@/components/ui/button'
import { toggleTheme, useTheme } from '@/lib/theme'

export function TopBar() {
  const theme = useTheme()
  return (
    <header className="flex h-12 flex-none items-center justify-between border-b border-border bg-surface px-4">
      <Link to="/bots" className="font-semibold tracking-tight hover:text-accent">
        zuis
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
      </div>
    </header>
  )
}
