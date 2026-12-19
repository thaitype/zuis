import type { ToolCall, Turn } from '@/api/pending'

export interface ToolGroup {
  tools: ToolCall[]
  started: string | null | undefined
  /** `null` while nothing has followed the tool calls. */
  ended: string | null | undefined
  live: boolean
}

export type DisplayItem =
  | { kind: 'turn'; key: string; turn: Turn }
  | { kind: 'group'; key: string; group: ToolGroup }

const isToolsOnly = (turn: Turn) => turn.role === 'agent' && turn.tools.length > 0 && !turn.text

/** Runs of tool calls with no text between them become one folded line. */
export function buildDisplayItems(list: readonly [number, Turn][]): DisplayItem[] {
  const items: DisplayItem[] = []
  for (let i = 0; i < list.length; ) {
    const [index, turn] = list[i]
    if (!isToolsOnly(turn)) {
      items.push({ kind: 'turn', key: `turn-${index}`, turn })
      i++
      continue
    }
    const tools: ToolCall[] = []
    let j = i
    for (; j < list.length && isToolsOnly(list[j][1]); j++) tools.push(...list[j][1].tools)
    const next = list[j]?.[1]
    items.push({
      kind: 'group',
      key: `group-${index}`,
      group: { tools, started: turn.timestamp, ended: next?.timestamp, live: next === undefined },
    })
    i = j
  }
  return items
}

export function formatDuration(ms: number): string {
  const seconds = Math.round(ms / 1000)
  if (seconds < 60) return `Worked for ${seconds}s`
  return `Worked for ${Math.floor(seconds / 60)}m ${seconds % 60}s`
}

export function toolsSummary(tools: readonly ToolCall[]): string {
  if (tools.length === 1) return tools[0].name
  const names = [...new Set(tools.map((t) => t.name))]
  const more = names.length > 3 ? `, +${names.length - 3} more` : ''
  return `${tools.length} tools · ${names.slice(0, 3).join(', ')}${more}`
}

export function groupHeader(group: ToolGroup, working: boolean): string {
  if (group.live && working) return 'Working…'
  const summary = toolsSummary(group.tools)
  if (!group.started || !group.ended) return summary
  const ms = Date.parse(group.ended) - Date.parse(group.started)
  return Number.isNaN(ms) ? summary : `${formatDuration(ms)} · ${summary}`
}
