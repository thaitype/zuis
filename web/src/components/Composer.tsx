import { ArrowUp, History, Maximize2, Minimize2, MoreVertical, Square } from 'lucide-react'
import { useState } from 'react'
import { Modal } from '@/components/Modal'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { enterToSend, fullWidth, isImeKey, isSendChord } from '@/lib/composerPrefs'
import { loadDraft, saveDraft } from '@/lib/promptDraft'
import { loadHistory, navNext, navPrev, saveHistory } from '@/lib/promptHistory'
import { cn } from '@/lib/utils'

export function Composer({
  name,
  blocker,
  sending,
  onSend,
  onInterrupt,
}: {
  name: string
  /** Why sending is not possible now. */
  blocker: string | null
  sending: boolean
  onSend: (text: string) => Promise<unknown>
  /** Set while the bot works: the button then presses Escape. */
  onInterrupt?: () => void
}) {
  const [text, setText] = useState(() => loadDraft(name))
  const [index, setIndex] = useState<number | null>(null)
  const [expanded, setExpanded] = useState(false)
  const [history, setHistory] = useState(false)
  const enter = enterToSend.useValue()
  const wide = fullWidth.useValue()
  const canSend = !blocker && !sending && text.trim() !== ''

  const change = (next: string) => {
    setText(next)
    saveDraft(name, next)
  }

  async function send() {
    if (!canSend) return
    try {
      await onSend(text)
    } catch {
      return // the text stays; the error is shown by the page
    }
    saveHistory(name, text)
    setIndex(null)
    // A send can take seconds, and what was typed meanwhile stays.
    setText((now) => {
      const rest = now.startsWith(text) ? now.slice(text.length) : now
      saveDraft(name, rest)
      return rest
    })
  }

  return (
    <div className={cn('flex flex-col gap-1', !wide && 'mx-auto w-full max-w-[820px]')}>
      {blocker && <p className="text-xs text-muted-fg">{blocker}</p>}
      <div className="rounded-xl border border-border bg-surface p-2">
        <textarea
          aria-label="Message"
          value={text}
          placeholder="Send a message…"
          rows={2}
          onChange={(e) => {
            setIndex(null)
            change(e.target.value)
          }}
          onKeyDown={(e) => {
            if (isImeKey(e)) return
            if (isSendChord(e) || (enter && e.key === 'Enter' && !e.shiftKey)) {
              e.preventDefault()
              void send()
              return
            }
            // ↑ / ↓ walk the history from an empty box, or while walking it.
            if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && (text === '' || index !== null)) {
              e.preventDefault()
              const step = (e.key === 'ArrowUp' ? navPrev : navNext)(loadHistory(name), index)
              setIndex(step.index)
              change(step.text)
            }
          }}
          className={cn('w-full resize-none bg-transparent text-sm focus:outline-none', expanded && 'h-[min(42vh,360px)]')}
        />
        <div className="flex items-center justify-end gap-1">
          <Button
            variant="ghost"
            size="icon"
            aria-label={expanded ? 'Collapse prompt' : 'Expand prompt'}
            aria-pressed={expanded}
            onClick={() => setExpanded(!expanded)}
          >
            {expanded ? <Minimize2 className="h-3.5 w-3.5" /> : <Maximize2 className="h-3.5 w-3.5" />}
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon" aria-label="More">
                <MoreVertical className="h-4 w-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={() => setHistory(true)}>
                <History className="h-4 w-4" /> History
              </DropdownMenuItem>
              <DropdownMenuCheckboxItem checked={enter} onCheckedChange={(v) => enterToSend.set(v)}>
                Enter to send
              </DropdownMenuCheckboxItem>
              <DropdownMenuCheckboxItem checked={wide} onCheckedChange={(v) => fullWidth.set(v)}>
                Full width
              </DropdownMenuCheckboxItem>
            </DropdownMenuContent>
          </DropdownMenu>
          {onInterrupt && text === '' ? (
            <Button variant="danger" size="icon" aria-label="Interrupt" title="Press Escape" className="rounded-full" onClick={onInterrupt}>
              <Square className="h-4 w-4" />
            </Button>
          ) : (
            <Button size="icon" aria-label="Send" className="rounded-full" disabled={!canSend} onClick={() => void send()}>
              <ArrowUp className="h-4 w-4" />
            </Button>
          )}
        </div>
      </div>
      {history && (
        <Modal title="Prompt history" onClose={() => setHistory(false)}>
          <PromptHistory
            history={loadHistory(name)}
            onPick={(picked) => {
              change(picked)
              setHistory(false)
            }}
          />
        </Modal>
      )}
    </div>
  )
}

function PromptHistory({ history, onPick }: { history: string[]; onPick: (text: string) => void }) {
  if (history.length === 0) return <p className="text-sm text-muted-fg">Prompts you send will show up here.</p>
  return (
    <ul className="flex flex-col gap-2">
      {[...history].reverse().map((prompt, i) => (
        <li key={history.length - i}>
          <button
            type="button"
            className="block w-full whitespace-pre-wrap break-words rounded-md border border-border px-3 py-2 text-left text-sm hover:bg-raised"
            onClick={() => onPick(prompt)}
          >
            {prompt}
          </button>
        </li>
      ))}
    </ul>
  )
}
