export const MIN_CHARS = 12
const MAX_BYTES = 1024

/** What is wrong with a new password, before zuisd is asked. */
export function passwordProblem(password: string, again: string): string | undefined {
  if ([...password].length < MIN_CHARS) return `The password is at least ${MIN_CHARS} characters.`
  if (new TextEncoder().encode(password).length > MAX_BYTES) return `The password is at most ${MAX_BYTES} bytes.`
  if (password !== again) return 'The two passwords differ.'
  return undefined
}
