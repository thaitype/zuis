import { Button } from '@/components/ui/button'

/** The button of single sign-on. */
export function SsoButton({ href, quiet }: { href: string; quiet?: boolean }) {
  return (
    <Button asChild variant={quiet ? 'outline' : 'default'}>
      <a href={href}>Sign in with SSO</a>
    </Button>
  )
}
