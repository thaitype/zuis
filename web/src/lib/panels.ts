// A 1px line from 1024px up with a wider grab area; thicker below, where a line is hard to hit.
const COMMON = 'relative flex-none bg-border transition-colors hover:bg-accent data-[resize-handle-active]:bg-accent'

export const RESIZE_HANDLE = `${COMMON} w-1.5 min-[1024px]:w-px min-[1024px]:after:absolute min-[1024px]:after:inset-y-0 min-[1024px]:after:-inset-x-1 min-[1024px]:after:content-['']`
