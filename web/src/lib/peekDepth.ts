export const MIN_LINES = 30
export const STEP_LINES = 200
/** The most `GET /v1/bots/{name}/screen` takes. */
export const MAX_LINES = 1000

/** One step deeper for each time the top is reached; back to the start at the bottom. */
export function nextDepth(current: number, at: 'top' | 'bottom'): number {
  return at === 'top' ? Math.min(current + STEP_LINES, MAX_LINES) : MIN_LINES
}
