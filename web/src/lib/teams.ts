import type { Team, TeamsDoc } from '@/api/pending'
import type { BotInfo } from '@/api/types'
import { activeMs, byActivity, sortBots } from './botList'

export type ListItem = { kind: 'bot'; bot: BotInfo } | { kind: 'team'; team: Team; bots: BotInfo[]; open: boolean }

/** Teams and the bots in no team, in one order. The first team that lists a bot has it. */
export function buildItems(
  bots: readonly BotInfo[],
  doc: TeamsDoc,
  search: string,
  collapsed: ReadonlySet<string>,
): ListItem[] {
  const searching = search.trim() !== ''
  const byName = new Map(bots.map((bot) => [bot.name, bot]))
  const claimed = new Set<string>()
  const entries: { item: ListItem; ms: number | null; name: string }[] = []

  for (const team of doc.teams) {
    const members: BotInfo[] = []
    for (const name of team.members) {
      const bot = byName.get(name)
      if (!bot || claimed.has(name)) continue
      claimed.add(name)
      members.push(bot)
    }
    const listed = sortBots(members, search)
    if (searching && listed.length === 0) continue
    const times = members.map(activeMs).filter((ms): ms is number => ms !== null)
    entries.push({
      item: { kind: 'team', team, bots: listed, open: searching || !collapsed.has(team.id) },
      ms: times.length ? Math.max(...times) : null,
      name: team.name,
    })
  }

  for (const bot of sortBots(bots.filter((b) => !claimed.has(b.name)), search)) {
    entries.push({ item: { kind: 'bot', bot }, ms: activeMs(bot), name: bot.name })
  }
  return entries.sort(byActivity).map((entry) => entry.item)
}
