import type { BotInfo, RunAs } from '@/api/types'

/** The words for where a bot runs, as zuisd names it. A place we do not know is shown as sent. */
export const runtimeName = (bot: Pick<BotInfo, 'runtime'>): string => bot.runtime

export const isDocker = (bot: Pick<BotInfo, 'runtime'>): boolean => bot.runtime === 'docker'

/** Its container or volume was removed outside zuis, so it cannot start. */
export const isGone = (bot: Pick<BotInfo, 'reason'>): boolean => bot.reason === 'gone'

/** `docker · sandboxed`: the short form, for a tooltip or a screen reader. */
export const runtimeWords = (bot: Pick<BotInfo, 'runtime' | 'sandboxed'>): string =>
  `${bot.runtime} · ${bot.sandboxed ? 'sandboxed' : 'not sandboxed'}`

/** What a bot that is gone lacks: `volume`, `container`, or neither named. */
export const missingWord = (bot: Pick<BotInfo, 'missing'>): string => bot.missing ?? 'container or volume'

/** Who the agent runs as, for the details: the uid, and what is known about it. */
export function runAsText(run: RunAs): { main: string; sub: string } {
  const space = run.user_namespace === 'none' ? '' : `user namespace ${run.user_namespace}`
  if (run.uid === null) {
    const tell = 'zuis could not tell the user from the image'
    return { main: 'unknown', sub: space ? `${tell} · ${space}` : tell }
  }
  const who =
    run.same_user === true
      ? 'The same OS user as zuis'
      : run.same_user === false
        ? 'Not the same OS user as zuis'
        : 'Cannot tell whether it is the same OS user as zuis'
  return { main: `uid ${run.uid}`, sub: space ? `${who} · ${space}` : who }
}

/** What Remove tells the person before it is done. */
export function removeText(bot: Pick<BotInfo, 'name' | 'runtime' | 'volume' | 'missing'>): string {
  if (bot.runtime !== 'docker') return `zuis stops ${bot.name} and removes it from the list. Its home folder is not deleted.`
  const volume = bot.volume ?? 'its volume'
  return bot.missing === 'volume'
    ? `zuis removes ${bot.name} from the list, with what is left of its container. Its volume ${volume} is already gone.`
    : `zuis stops ${bot.name} and removes it from the list, with its container. Its volume ${volume} is kept, with the home folder in it.`
}
