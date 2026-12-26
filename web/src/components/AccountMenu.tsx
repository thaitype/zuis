import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound, LogOut, Menu as MenuIcon, Moon, ScrollText, Settings, Sun, User } from 'lucide-react'
import { Link } from 'react-router'
import { useApi } from '@/api/context'
import { useHealth } from '@/api/hooks'
import { SESSION_KEY } from '@/api/session'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { toggleTheme, useTheme } from '@/lib/theme'
import { cn } from '@/lib/utils'

const ROW = 'h-11 md:h-[34px] px-2 py-0'

/**
 * Where the pages that are not the bots are, and who is signed in. The name is
 * the `sub` that the provider gave, and only a session of single sign-on has
 * one: a password has none, and with auth off there is no one.
 */
export function AccountMenu() {
  const api = useApi()
  const queries = useQueryClient()
  const theme = useTheme()
  const session = useQuery({ queryKey: SESSION_KEY, queryFn: api.session, staleTime: Infinity })
  const health = useHealth()
  const out = useMutation({
    mutationFn: api.logout,
    onSettled: () => {
      // Nothing read under the session stays; the login comes back.
      queries.removeQueries({ predicate: (q) => q.queryKey[0] !== SESSION_KEY[0] })
      void queries.invalidateQueries({ queryKey: SESSION_KEY })
    },
  })

  const csrf = !!session.data?.csrf
  const name = session.data?.via === 'web-oidc' ? (session.data.actor ?? null) : null
  const password = csrf && session.data?.password_set != null
  const icon = name ? null : csrf ? <User className="h-4 w-4" /> : <MenuIcon className="h-4 w-4" />

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          aria-label={name ? `Account menu, ${name}` : 'Account menu'}
          className="flex h-9 max-w-[220px] items-center gap-2 rounded-[10px] px-1 hover:bg-raised aria-expanded:bg-raised focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
        >
          <Face name={name} icon={icon} />
          {name && <span className="truncate pr-1.5 text-sm font-medium max-md:hidden">{name}</span>}
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" collisionPadding={8} className="w-64 rounded-[10px] max-md:w-[calc(100vw-16px)]">
        {name && (
          <>
            <div className="flex items-center gap-2.5 px-2 pt-2 pb-2.5">
              <Face name={name} icon={null} />
              <b className="min-w-0 text-sm leading-snug font-semibold [overflow-wrap:anywhere]">{name}</b>
            </div>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuItem asChild className={ROW}>
          <Link to="/logs">
            <ScrollText className="h-4 w-4" /> Logs
          </Link>
        </DropdownMenuItem>
        <DropdownMenuItem asChild className={ROW}>
          <Link to="/profiles">
            <Settings className="h-4 w-4" /> Profiles
          </Link>
        </DropdownMenuItem>
        {password && (
          <DropdownMenuItem asChild className={ROW}>
            <Link to="/settings">
              <KeyRound className="h-4 w-4" /> Password
            </Link>
          </DropdownMenuItem>
        )}
        <DropdownMenuItem
          className={cn(ROW, 'justify-between')}
          // The menu stays open: the change is seen where it is made.
          onSelect={(e) => {
            e.preventDefault()
            toggleTheme()
          }}
          aria-label={`Theme, now ${theme}`}
        >
          <span className="flex items-center gap-2">
            {theme === 'dark' ? <Moon className="h-4 w-4" /> : <Sun className="h-4 w-4" />} Theme
          </span>
          <span className="flex rounded-md border border-border bg-raised p-0.5 text-xs" aria-hidden="true">
            {(['dark', 'light'] as const).map((t) => (
              <span key={t} className={cn('rounded-[6px] px-2 py-0.5 capitalize', theme === t && 'bg-surface font-semibold shadow-[0_1px_2px_var(--shadow)]')}>
                {t}
              </span>
            ))}
          </span>
        </DropdownMenuItem>
        {csrf && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem className={ROW} disabled={out.isPending} onSelect={() => out.mutate()}>
              <LogOut className="h-4 w-4" /> Sign out
            </DropdownMenuItem>
          </>
        )}
        <DropdownMenuSeparator />
        <div className="px-2 pt-1.5 pb-1 text-[11.5px] text-hint-fg">
          zuis {__ZUIS_VERSION__}
          {health.data?.version ? ` · zuisd ${health.data.version}` : ''}
        </div>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** A circle with the first letter of the name; or the icon. */
function Face({ name, icon }: { name: string | null; icon: React.ReactNode }) {
  return (
    <span
      aria-hidden="true"
      className="inline-flex h-7 w-7 flex-none items-center justify-center rounded-full bg-[color-mix(in_srgb,var(--accent)_22%,var(--surface))] text-xs font-bold text-accent-ink"
    >
      {name ? [...name][0].toUpperCase() : icon}
    </span>
  )
}

