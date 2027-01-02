import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { useApi } from './context'
import type { BotEvent } from './types'

/** Waits before connecting again: 1 s, 2 s, then every 5 s. */
const RECONNECT_MS = [1_000, 2_000, 5_000]

/**
 * Listens for the changes of a bot and reads again what changed: the socket
 * carries no text. Returns whether it is open; while it is not, the page polls.
 */
export function useBotEvents(name: string): boolean {
  const { served } = useApi()
  const client = useQueryClient()
  const [connected, setConnected] = useState(false)

  useEffect(() => {
    if (!served.events || typeof WebSocket === 'undefined') return

    let cancelled = false
    let socket: WebSocket | null = null
    let attempt = 0
    let timer: ReturnType<typeof setTimeout> | undefined
    const reading = new Map<string, { again: boolean }>()

    // One read at a time for each kind. A notice during a read leads to another,
    // so that a change is never left unread, however fast they come.
    async function read(kind: 'screen' | 'transcript' | 'sessions' | 'queue') {
      const running = reading.get(kind)
      if (running) {
        running.again = true
        return
      }
      const state = { again: false }
      reading.set(kind, state)
      do {
        state.again = false
        await client.invalidateQueries({ queryKey: [kind, name] })
      } while (state.again && !cancelled)
      reading.delete(kind)
    }

    function connect() {
      const url = `${window.location.origin.replace(/^http/, 'ws')}/v1/bots/${encodeURIComponent(name)}/events`
      const ws = new WebSocket(url)
      socket = ws
      ws.onopen = () => {
        attempt = 0
        // Once in full: what changed while there was no socket was not told.
        void read('screen')
        void read('transcript')
        void read('sessions')
        void read('queue')
        setConnected(true)
      }
      ws.onmessage = (event) => {
        let channel: BotEvent['channel']
        try {
          channel = (JSON.parse(String(event.data)) as BotEvent).channel
        } catch {
          return
        }
        if (channel === 'terminal') void read('screen')
        if (channel === 'queue') {
          void read('queue')
          // The list shows how many wait.
          void client.invalidateQueries({ queryKey: ['bots'] })
        }
        if (channel !== 'transcript') return
        void read('transcript')
        // A first message and a `/clear` both change the list, where it is open.
        void read('sessions')
      }
      // An error is always followed by a close.
      ws.onclose = () => {
        setConnected(false)
        timer = setTimeout(connect, RECONNECT_MS[Math.min(attempt++, RECONNECT_MS.length - 1)])
      }
    }

    connect()
    return () => {
      cancelled = true
      clearTimeout(timer)
      if (socket) {
        socket.onopen = socket.onmessage = socket.onclose = null
        socket.close()
      }
      setConnected(false)
    }
  }, [served.events, name, client])

  return connected
}
