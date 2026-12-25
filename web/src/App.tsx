import { useEffect } from 'react'
import { Navigate, Outlet, Route, Routes, useMatch } from 'react-router'
import { AuthGate } from '@/components/AuthGate'
import { SignOut } from '@/components/SignOut'
import { TopBar } from '@/components/TopBar'
import { useIsDesktop } from '@/lib/useMediaQuery'
import { BotsDetail } from '@/pages/BotsDetail'
import { BotsIndex } from '@/pages/BotsIndex'
import { BotsLayout } from '@/pages/BotsLayout'
import { Profiles } from '@/pages/Profiles'

function Layout() {
  const bot = useMatch('/bots/:name')?.params.name
  const profiles = useMatch('/profiles')
  const desktop = useIsDesktop()
  useEffect(() => {
    const page = bot ?? (profiles ? 'Profiles' : 'Bots')
    document.title = `${page} · zuis`
  }, [bot, profiles])

  return (
    <div className="flex h-dvh flex-col bg-background text-foreground">
      {/* On a phone an open bot has its own header with a way back. */}
      {(desktop || !bot) && (
        <TopBar>
          <SignOut />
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
        <Route path="/profiles" element={<Profiles />} />
        <Route path="*" element={<Navigate replace to="/bots" />} />
      </Route>
    </Routes>
  )
}
