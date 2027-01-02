/** Words for people. The API's values stay as they are; unknown ones are shown raw. */
const AGENTS = new Map([
  ['claude-code', 'Claude Code'],
  ['grok', 'Grok'],
])
const SOURCES = new Map([
  ['builtin', 'built-in'],
  ['config', 'config.toml'],
])

export const agentLabel = (kind: string): string => AGENTS.get(kind) ?? kind
export const sourceLabel = (source: string): string => SOURCES.get(source) ?? source
