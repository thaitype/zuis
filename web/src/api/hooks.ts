import { useMutation, useMutationState, useQuery, useQueryClient } from '@tanstack/react-query'
import { ApiError, type Api } from './client'
import type { StartBot } from './types'
import { useApi } from './context'

// TanStack Query stops these while the tab is hidden.
export const LIST_POLL_MS = 5_000
export const SCREEN_POLL_MS = 2_000
export const TRANSCRIPT_POLL_MS = 2_000
export const QUEUE_POLL_MS = 2_000
export const HEALTH_POLL_MS = 10_000

export function useBots() {
  const api = useApi()
  return useQuery({ queryKey: ['bots'], queryFn: api.bots, refetchInterval: LIST_POLL_MS })
}

export function useHealth() {
  const api = useApi()
  return useQuery({ queryKey: ['health'], queryFn: api.health, refetchInterval: HEALTH_POLL_MS })
}

export function useProfiles() {
  const api = useApi()
  return useQuery({ queryKey: ['profiles'], queryFn: api.profiles })
}

export function useSettings() {
  const api = useApi()
  return useQuery({ queryKey: ['settings'], queryFn: api.settings })
}

/**
 * Where bots can run. Asked each time the Add bot dialog opens, and not
 * retried: a failure is shown with a button to ask again.
 */
export function useRuntimes() {
  const api = useApi()
  return useQuery({ queryKey: ['runtimes'], queryFn: api.runtimes, retry: false, staleTime: 0, gcTime: 0 })
}

export function useTeams() {
  const api = useApi()
  // Not polled: read again after anything done here, and when the window is looked at.
  return useQuery({ queryKey: ['teams'], queryFn: api.teams })
}

export function useSessions(name: string, enabled: boolean) {
  const api = useApi()
  return useQuery({ queryKey: ['sessions', name], queryFn: () => api.sessions(name), enabled })
}

// A bot whose changes are pushed (`live`) is not polled, unless the last read failed.
const poll = (live: boolean, ms: number) => (query: { state: { status: string } }) =>
  live && query.state.status !== 'error' ? false : ms

/** What waits for a bot; read again when zuisd says it changed. */
export function useQueue(name: string, live: boolean) {
  const api = useApi()
  return useQuery({ queryKey: ['queue', name], queryFn: () => api.queue(name), refetchInterval: poll(live, QUEUE_POLL_MS) })
}

/** What the pane shows now. */
export function useScreen(name: string, live: boolean) {
  const api = useApi()
  return useQuery({
    queryKey: ['screen', name],
    queryFn: () => api.screen(name),
    refetchInterval: poll(live, SCREEN_POLL_MS),
  })
}

/** The screen and `lines` rows before it, read once: it is for reading back. */
export function useHistory(name: string, lines: number) {
  const api = useApi()
  return useQuery({
    queryKey: ['history', name, lines],
    queryFn: () => api.screen(name, lines),
    staleTime: Infinity,
    gcTime: 0,
    // The old depth stays on screen until the deeper one arrives.
    placeholderData: (previous) => previous,
  })
}

/** The newest turns of a bot's transcript. */
export function useTranscriptTail(name: string, limit: number, live: boolean) {
  const api = useApi()
  return useQuery({
    queryKey: ['transcript', name],
    queryFn: () => api.transcript(name, limit, 0),
    refetchInterval: poll(live, TRANSCRIPT_POLL_MS),
  })
}

/**
 * The turns from `since` on, asked while there is a hole to fill, and again
 * until it is filled.
 */
export function useTranscriptGap(name: string, session: string | null, since: number | null) {
  const api = useApi()
  return useQuery({
    queryKey: ['transcript-gap', name, session, since],
    queryFn: () => api.transcriptSince(name, since!),
    enabled: since !== null,
    refetchInterval: TRANSCRIPT_POLL_MS,
    gcTime: 0,
  })
}

/** Saves the whole document. Refused as old, the newer one is read. */
export function useUpdateTeams() {
  const api = useApi()
  const client = useQueryClient()
  return useMutation({
    mutationFn: api.putTeams,
    onSuccess: (saved) => client.setQueryData(['teams'], saved),
    onError: (e) => {
      if (e instanceof ApiError && e.code === 'stale_rev') void client.invalidateQueries({ queryKey: ['teams'] })
    },
  })
}

/** A change on the server: everything read is asked again at once. */
export function useAction<V, R>(run: (api: Api, value: V) => Promise<R>) {
  const api = useApi()
  const client = useQueryClient()
  return useMutation({ mutationFn: (value: V) => run(api, value), onSettled: () => client.invalidateQueries() })
}

/**
 * As `useAction`, for a value that holds a command: it is kept nowhere once
 * what asked for it has closed.
 */
export function useSecretAction<V, R>(run: (api: Api, value: V) => Promise<R>) {
  const api = useApi()
  const client = useQueryClient()
  return useMutation({
    mutationFn: (value: V) => run(api, value),
    gcTime: 0,
    onSettled: () => client.invalidateQueries(),
  })
}

/**
 * Starting a bot, seen by every part of the page: zuisd keeps no trace of a
 * start that runs or failed, and it may have been asked for in the Add bot
 * dialog, which is gone by then.
 */
export function useStart(name: string) {
  const api = useApi()
  const client = useQueryClient()
  const mutationKey = ['start', name]
  const { mutate } = useMutation({
    mutationKey,
    mutationFn: (body: StartBot) => api.start(name, body),
    onSettled: () => client.invalidateQueries(),
  })
  const last = useMutationState({ filters: { mutationKey }, select: (m) => m.state }).at(-1)
  return { start: mutate, starting: last?.status === 'pending', error: last?.error ?? null }
}
