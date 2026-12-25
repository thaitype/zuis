import { useQuery } from '@tanstack/react-query'
import { useLocation } from 'react-router'
import { useApi } from '@/api/context'

/** Which ways in are on, and the link of single sign-on that comes back to this page. */
export function useWays() {
  const api = useApi()
  // While it is not known the password is offered, as it was before: a zuisd
  // that does not tell is a zuisd with the password.
  const status = useQuery({ queryKey: ['auth-status'], queryFn: api.authStatus, retry: false })
  const ways = status.data?.ways ?? ['password']
  // Back to the page the browser was on, which is a path of this site.
  const here = useLocation()
  const back = `${here.pathname}${here.search}`
  return {
    password: ways.includes('password'),
    sso: ways.includes('oidc'),
    href: `/v1/auth/oidc/start?return=${encodeURIComponent(back)}`,
  }
}
