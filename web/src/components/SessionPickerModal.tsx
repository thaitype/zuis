import type { SessionInfo } from '@/api/types'
import { Modal } from '@/components/Modal'
import { SessionId, SessionList } from '@/components/Sessions'

/** The sessions of one bot, for where there is no room to keep them beside it. */
export function SessionPickerModal({
  sessions,
  currentId,
  onSelect,
  switchDisabled,
  onClose,
}: {
  sessions: SessionInfo[]
  currentId: string | null | undefined
  onSelect: (session: SessionInfo) => void
  switchDisabled: boolean
  onClose: () => void
}) {
  return (
    <Modal title="Sessions" onClose={onClose}>
      <SessionId id={currentId} />
      <SessionList
        sessions={sessions}
        disabled={switchDisabled}
        onPick={(session) => {
          onClose()
          onSelect(session)
        }}
      />
    </Modal>
  )
}
