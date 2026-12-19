import { useMutation, useMutationState, useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './client'
import type { StartBot } from './types'
import { useApi } from './context'

// TanStack Query stops these while the tab is hidden.
export const LIST_POLL_MS = 5_000
export const SCREEN_POLL_MS = 2_000
export const TRANSCRIPT_POLL_MS = 2_000
export const HEALTH_POLL_MS = 10_000

/**
 * Whether the changes of a bot are pushed to the page. zuisd has no events route
 * yet, so never, and the screen and the transcript are polled.
 */
function useLive(): boolean {
  return false
}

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

export function useTeams() {
  const api = useApi()
  return useQuery({ queryKey: ['teams'], queryFn: api.teams, refetchInterval: LIST_POLL_MS })
}

export function useSessions(name: string, enabled: boolean) {
  const api = useApi()
  return useQuery({ queryKey: ['sessions', name], queryFn: () => api.sessions(name), enabled })
}

export function useScreen(name: string, lines: number) {
  const api = useApi()
  const live = useLive()
  return useQuery({
    queryKey: ['screen', name, lines],
    queryFn: () => api.screen(name, lines),
    refetchInterval: live ? false : SCREEN_POLL_MS,
    // The old depth stays on screen until the deeper one arrives.
    placeholderData: (previous, query) => (query?.queryKey[1] === name ? previous : undefined),
  })
}

/** The newest turns of a bot's transcript. */
export function useTranscriptTail(name: string, limit: number) {
  const api = useApi()
  const live = useLive()
  return useQuery({
    queryKey: ['transcript', name],
    queryFn: () => api.transcript(name, limit, 0),
    refetchInterval: live ? false : TRANSCRIPT_POLL_MS,
  })
}

/** A change on the server: everything read is asked again at once. */
export function useAction<V, R>(run: (api: Api, value: V) => Promise<R>) {
  const api = useApi()
  const client = useQueryClient()
  return useMutation({ mutationFn: (value: V) => run(api, value), onSettled: () => client.invalidateQueries() })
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
