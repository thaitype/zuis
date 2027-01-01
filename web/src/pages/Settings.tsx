import { AutoTrust } from '@/components/settings/AutoTrust'
import { Profiles } from '@/components/settings/Profiles'
import { SignIn } from '@/components/settings/SignIn'

/** For everybody, however they are signed in; only the sign-in part depends on it. */
export function Settings() {
  return (
    <main className="min-h-0 flex-1 overflow-y-auto p-4">
      <div className="mx-auto max-w-3xl pb-4">
        <h1 className="text-base font-semibold">Settings</h1>
        <AutoTrust />
        <Profiles />
        <SignIn />
      </div>
    </main>
  )
}
