import { ArrowUp, History, MoreVertical, Square } from 'lucide-react'
import { useLayoutEffect, useState, type RefObject, useRef } from 'react'
import { Modal } from '@/components/Modal'
import { SplitSend } from '@/components/queue/SplitSend'
import type { Mode, Ways } from '@/components/queue/ways'
import { Button } from '@/components/ui/button'
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { enterToSend, fullWidth, isImeKey, isSendChord } from '@/lib/composerPrefs'
import { loadDraft, saveDraft } from '@/lib/promptDraft'
import { loadHistory, navNext, navPrev, saveHistory } from '@/lib/promptHistory'
import { cn } from '@/lib/utils'

export function Composer({
  name,
  sending,
  onSend,
  onInterrupt,
  interrupting = false,
  queued = false,
  ways = null,
}: {
  name: string
  sending: boolean
  /** No mode: the bot's default. */
  onSend: (text: string, mode?: Mode) => Promise<unknown>
  /** Set while a turn runs that may be stopped: a button beside Send then ends it. */
  onInterrupt?: () => void
  /** A stop of the turn was asked for and is not answered yet. */
  interrupting?: boolean
  /** Messages wait in the queue, so one of them follows a stopped turn. */
  queued?: boolean
  /** Set when a message would not be typed at once: Send then has its ways. */
  ways?: Ways | null
}) {
  const [text, setText] = useState(() => loadDraft(name))
  const [index, setIndex] = useState<number | null>(null)
  const [history, setHistory] = useState(false)
  const enter = enterToSend.useValue()
  const wide = fullWidth.useValue()
  const canSend = !sending && text.trim() !== ''
  const box = useRef<HTMLTextAreaElement>(null)
  useGrowWithText(box, text)

  const change = (next: string) => {
    setText(next)
    saveDraft(name, next)
  }

  async function send(mode?: Mode) {
    if (!canSend) return
    try {
      await (mode ? onSend(text, mode) : onSend(text))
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
      <div className="rounded-xl border border-border bg-surface p-2">
        <textarea
          ref={box}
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
          // It grows with its text.
          className="max-h-[40vh] w-full resize-none bg-transparent text-sm focus:outline-none"
        />
        <div className="flex items-center justify-end gap-1">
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
          {onInterrupt && (
            <Button
              variant="outline"
              size="icon"
              aria-label="Stop this turn"
              title={queued ? 'Stops this turn. The next waiting message is sent after it.' : 'Stop this turn'}
              className="rounded-full border-status-blocked text-status-blocked"
              disabled={interrupting}
              onClick={onInterrupt}
            >
              <Square className="h-3.5 w-3.5 fill-current" />
            </Button>
          )}
          {ways ? (
            <SplitSend ways={ways} disabled={!canSend} onSend={(mode) => void send(mode)} />
          ) : (
            <Button size="icon" data-testid="send" aria-label="Send" className="rounded-full" disabled={!canSend} onClick={() => void send()}>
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

/** Makes the box as tall as its text. `rows` is the least, and its classes set the most. */
function useGrowWithText(ref: RefObject<HTMLTextAreaElement | null>, text: string) {
  const fit = (el: HTMLTextAreaElement) => {
    // Held while measuring: a box that shrinks for a moment would move the chat.
    const around = el.parentElement!
    around.style.minHeight = `${around.offsetHeight}px`
    el.style.height = 'auto'
    el.style.height = `${el.scrollHeight}px`
    around.style.minHeight = ''
  }
  useLayoutEffect(() => {
    if (ref.current) fit(ref.current)
  }, [ref, text])
  // A box of another width wraps its text anew.
  useLayoutEffect(() => {
    const el = ref.current
    if (!el || typeof ResizeObserver === 'undefined') return
    let width = el.clientWidth
    const sizes = new ResizeObserver(() => {
      if (el.clientWidth === width) return
      width = el.clientWidth
      fit(el)
    })
    sizes.observe(el)
    return () => sizes.disconnect()
  }, [ref])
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
