import { Prism } from 'prism-react-renderer'
import { useEffect, useSyncExternalStore } from 'react'

/** Fence tag to a language prism-react-renderer already has. */
const BUNDLED: Record<string, string> = {
  typescript: 'typescript', ts: 'typescript', tsx: 'tsx', javascript: 'javascript', js: 'javascript', jsx: 'jsx',
  json: 'json', jsonc: 'json', yaml: 'yaml', yml: 'yaml', python: 'python', py: 'python', go: 'go', golang: 'go',
  sql: 'sql', rust: 'rust', rs: 'rust', markdown: 'markdown', md: 'markdown',
}

// Each specifier is a literal so that the build can find the file.
const LOADERS: Record<string, () => Promise<unknown>> = {
  bash: () => import('prismjs/components/prism-bash.js'),
  diff: () => import('prismjs/components/prism-diff.js'),
  toml: () => import('prismjs/components/prism-toml.js'),
  docker: () => import('prismjs/components/prism-docker.js'),
}
const ALIASES: Record<string, string> = { sh: 'bash', shell: 'bash', dockerfile: 'docker' }

const loaded = new Set<string>()
// A store, so that React reads it again: the compiler keeps a plain look at it.
const listeners = new Set<() => void>()
const subscribe = (changed: () => void) => {
  listeners.add(changed)
  return () => void listeners.delete(changed)
}

/** The language to highlight with, or `null` for plain text (also while it loads). */
export function useLanguage(tag: string): string | null {
  const wanted = tag.toLowerCase()
  const id = BUNDLED[wanted] ?? ALIASES[wanted] ?? wanted
  const ready = useSyncExternalStore(subscribe, () => loaded.has(id))

  useEffect(() => {
    const load = LOADERS[id]
    if (!load || loaded.has(id)) return
    // The grammar files add themselves to the global `Prism`.
    ;(globalThis as { Prism?: unknown }).Prism = Prism
    void load().then(() => {
      loaded.add(id)
      listeners.forEach((changed) => changed())
    })
  }, [id])

  return BUNDLED[wanted] || ready ? id : null
}
