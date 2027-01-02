// The questions before something that cancels what waits (@ref CORE-14).
import { Confirm } from '@/components/ui/alert-dialog'

/** Nothing when nothing waits. */
function Cancelled({ waiting }: { waiting: number }) {
  if (!waiting) return null
  const what = waiting === 1 ? '1 waiting message is cancelled. Its' : `${waiting} waiting messages are cancelled. Their`
  return <span className="mt-2 block">{what} text stays in Logs.</span>
}

type Asked = {
  open: boolean
  name: string
  /** How many messages wait now. */
  waiting: number
  onConfirm: () => void
  onClose: () => void
}

export function StopBotConfirm({ name, waiting, ...asked }: Asked) {
  return (
    <Confirm
      {...asked}
      title={`Stop ${name}?`}
      description={
        <>
          This will stop {name}. You can start it again at any time.
          <Cancelled waiting={waiting} />
        </>
      }
      action="Stop bot"
    />
  )
}

/** A switch of session is a stop and a start, so it cancels what waits too. */
export function SwitchSessionConfirm({ name, session, waiting, ...asked }: Asked & { session: string }) {
  return (
    <Confirm
      {...asked}
      title="Switch session?"
      description={
        <>
          {name} is stopped and started again with "{session}".
          <Cancelled waiting={waiting} />
        </>
      }
      action="Switch"
    />
  )
}
