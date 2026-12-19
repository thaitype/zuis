import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './client'
import { useApi } from './context'

// TanStack Query stops these while the tab is hidden.
export const LIST_POLL_MS = 5_000
export const SCREEN_POLL_MS = 2_000
export const TRANSCRIPT_POLL_MS = 2_000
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
  return useQuery({
    queryKey: ['screen', name, lines],
    queryFn: () => api.screen(name, lines),
    refetchInterval: SCREEN_POLL_MS,
    // The old depth stays on screen until the deeper one arrives.
    placeholderData: (previous, query) => (query?.queryKey[1] === name ? previous : undefined),
  })
}

/** A change on the server: everything read is asked again at once. */
export function useAction<V, R>(run: (api: Api, value: V) => Promise<R>) {
  const api = useApi()
  const client = useQueryClient()
  return useMutation({ mutationFn: (value: V) => run(api, value), onSettled: () => client.invalidateQueries() })
}
