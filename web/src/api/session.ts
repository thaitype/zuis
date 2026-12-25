import { MutationCache, QueryCache, QueryClient } from '@tanstack/react-query'
import { ApiError } from './client'

/** Who this browser is: the one query the page depends on. */
export const SESSION_KEY = ['session']

/**
 * The client of the queries. A 401 from any read or write means that the
 * session ended: the session is read again, which brings the login back.
 */
export function createQueries(): QueryClient {
  const ended = (error: unknown) => {
    if (error instanceof ApiError && error.status === 401) {
      void client.invalidateQueries({ queryKey: SESSION_KEY })
    }
  }
  const client: QueryClient = new QueryClient({
    // The session query is the one that asks; its own 401 is the answer, not news.
    queryCache: new QueryCache({ onError: (error, query) => query.queryKey[0] !== SESSION_KEY[0] && ended(error) }),
    mutationCache: new MutationCache({ onError: ended }),
    defaultOptions: { queries: { retry: 1 } },
  })
  return client
}
