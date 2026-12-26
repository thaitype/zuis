import { useEffect } from 'react'
import { Navigate, Outlet, Route, Routes, useMatch } from 'react-router'
import { AuthGate } from '@/components/AuthGate'
import { AccountMenu } from '@/components/AccountMenu'
import { TopBar } from '@/components/TopBar'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { BotsDetail } from '@/pages/BotsDetail'
import { BotsIndex } from '@/pages/BotsIndex'
import { BotsLayout } from '@/pages/BotsLayout'
import { Logs } from '@/pages/Logs'
import { Profiles } from '@/pages/Profiles'
import { Settings } from '@/pages/Settings'

function Layout() {
  const bot = useMatch('/bots/:name')?.params.name
  const profiles = useMatch('/profiles')
  const settings = useMatch('/settings')
  const logs = useMatch('/logs')
  const desktop = useIsDesktop()
  useEffect(() => {
    const page = bot ?? (profiles ? 'Profiles' : settings ? 'Settings' : logs ? 'Logs' : 'Bots')
    document.title = `${page} · zuis`
  }, [bot, profiles, settings, logs])

  return (
    <div className="flex h-dvh flex-col bg-background text-foreground">
      {/* On a phone an open bot has its own header with a way back. */}
      {(desktop || !bot) && (
        <TopBar>
          <AccountMenu />
        </TopBar>
      )}
      <div className="flex min-h-0 flex-1 flex-col">
        <Outlet />
      </div>
    </div>
  )
}

export function App() {
  return (
    <AuthGate>
      <Pages />
    </AuthGate>
  )
}

function Pages() {
  return (
    <Routes>
      <Route element={<Layout />}>
        <Route path="/bots" element={<BotsLayout />}>
          <Route index element={<BotsIndex />} />
          <Route path=":name" element={<BotsDetail />} />
        </Route>
        <Route path="/logs" element={<Logs />} />
        <Route path="/profiles" element={<Profiles />} />
        <Route path="/settings" element={<Settings />} />
        <Route path="*" element={<Navigate replace to="/bots" />} />
      </Route>
    </Routes>
  )
}
