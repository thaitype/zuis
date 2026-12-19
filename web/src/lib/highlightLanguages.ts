import { Prism } from 'prism-react-renderer'
import { useEffect, useState } from 'react'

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

/** The language to highlight with, or `null` for plain text (also while it loads). */
export function useLanguage(tag: string): string | null {
  const wanted = tag.toLowerCase()
  const id = BUNDLED[wanted] ?? ALIASES[wanted] ?? wanted
  const [, setVersion] = useState(0)

  useEffect(() => {
    const load = LOADERS[id]
    if (!load || loaded.has(id)) return
    let live = true
    // The grammar files add themselves to the global `Prism`.
    ;(globalThis as { Prism?: unknown }).Prism = Prism
    void load().then(() => {
      loaded.add(id)
      if (live) setVersion((v) => v + 1)
    })
    return () => {
      live = false
    }
  }, [id])

  return BUNDLED[wanted] || loaded.has(id) ? id : null
}
