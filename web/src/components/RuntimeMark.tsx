import { ShieldCheck, ShieldOff } from 'lucide-react'
import type { BotInfo } from '@/api/types'
import { runtimeName, runtimeWords } from '@/lib/runtime'
import { cn } from '@/lib/utils'

/** The shield that says whether a runtime keeps the agent from the rest of the machine. */
export function SandboxIcon({ sandboxed, className }: { sandboxed: boolean; className?: string }) {
  const Icon = sandboxed ? ShieldCheck : ShieldOff
  return <Icon aria-hidden="true" className={cn('h-3 w-3 flex-none', className)} />
}

/** The runtime in a list row: the shield and its name. The words are in the tooltip. */
export function RuntimeMark({ bot }: { bot: Pick<BotInfo, 'runtime' | 'sandboxed'> }) {
  return (
    <span data-testid="runtime-mark" title={runtimeWords(bot)} className="inline-flex items-center gap-1">
      <SandboxIcon sandboxed={bot.sandboxed} />
      {runtimeName(bot)}
    </span>
  )
}
