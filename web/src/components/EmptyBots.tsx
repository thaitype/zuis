import { Button } from '@/components/ui/button'

export function EmptyBots({ onAdd }: { onAdd: () => void }) {
  return (
    <div className="flex flex-col items-center gap-3 px-4 py-8 text-center">
      <p className="text-base font-semibold">No bots yet</p>
      <p className="text-sm text-muted-fg">Create a bot and zuis starts it for you.</p>
      <Button onClick={onAdd}>Add bot</Button>
    </div>
  )
}
