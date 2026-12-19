export const STEP_LINES = 200
/** The most `GET /v1/bots/{name}/screen` takes. */
export const MAX_LINES = 1000

/** How much history to read after the top is reached: one step more, from none. */
export const nextDepth = (current: number): number => Math.min(current + STEP_LINES, MAX_LINES)
