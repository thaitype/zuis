import { describe, expect, it } from 'vitest'
import { makeBot, makeDockerBot } from '@/mock/fixtures'
import { isDocker, isGone, removeText, runAsText, runtimeWords } from './runtime'

describe('runtime words', () => {
  it('say where a bot runs and whether it is sandboxed', () => {
    expect(runtimeWords(makeDockerBot('a', 'idle', 'ready'))).toBe('docker · sandboxed')
    expect(runtimeWords(makeBot('a', 'idle', 'ready'))).toBe('local · not sandboxed')
    expect(isDocker(makeDockerBot('a', 'idle', 'ready'))).toBe(true)
    expect(isDocker(makeBot('a', 'idle', 'ready'))).toBe(false)
  })

  it('tell a bot that is gone by its reason, not its status', () => {
    expect(isGone(makeDockerBot('a', 'stopped', 'gone'))).toBe(true)
    expect(isGone(makeDockerBot('a', 'stopped', 'stopped'))).toBe(false)
  })
})

describe('who the agent runs as', () => {
  it('is unknown, with the reason, when the image does not say', () => {
    expect(runAsText({ uid: null, same_user: null, user_namespace: 'none' })).toEqual({
      main: 'unknown',
      sub: 'zuis could not tell the user from the image',
    })
    expect(runAsText({ uid: null, same_user: null, user_namespace: 'rootless' }).sub).toBe(
      'zuis could not tell the user from the image · user namespace rootless',
    )
  })
  it('names the uid, and whether it is the user of zuis', () => {
    expect(runAsText({ uid: 1000, same_user: true, user_namespace: 'none' })).toEqual({ main: 'uid 1000', sub: 'The same OS user as zuis' })
    expect(runAsText({ uid: 10001, same_user: false, user_namespace: 'userns-remap' })).toEqual({
      main: 'uid 10001',
      sub: 'Not the same OS user as zuis · user namespace userns-remap',
    })
  })
  it('does not claim to know a same-user answer that is null', () => {
    expect(runAsText({ uid: 10001, same_user: null, user_namespace: 'rootless' }).sub).toBe(
      'Cannot tell whether it is the same OS user as zuis · user namespace rootless',
    )
  })
})

describe('what Remove says', () => {
  it('keeps the home folder of a local bot', () => {
    expect(removeText(makeBot('docs-bot', 'idle', 'ready'))).toBe('zuis stops docs-bot and removes it from the list. Its home folder is not deleted.')
  })
  it('names the volume that a docker bot leaves', () => {
    const bot = makeDockerBot('box-one', 'idle', 'ready')
    expect(removeText(bot)).toContain(`Its volume ${bot.volume} is kept, with the home folder in it.`)
  })
  it('says that a volume that is gone is gone', () => {
    const bot = makeDockerBot('old', 'stopped', 'gone', { missing: 'volume' })
    expect(removeText(bot)).toContain('is already gone')
    expect(removeText(bot)).not.toContain('is kept')
  })
})
