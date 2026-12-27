import { describe, expect, it } from 'vitest'
import { createApi } from '@/api/client'
import { ApiError } from '@/api/client'
import { createMock } from '@/mock/server'

const setup = (options = {}) => {
  const mock = createMock({ delay: 0, ...options })
  return { mock, api: createApi(mock.fetch, 'http://zuis.test') }
}

describe('the API of runtimes', () => {
  it('lists where bots can run', async () => {
    const { api } = setup()
    expect((await api.runtimes()).map((r) => [r.name, r.available, r.sandboxed])).toEqual([
      ['local', true, false],
      ['docker', true, true],
    ])
  })

  it('makes a bot in docker, with a volume and no known user until it starts', async () => {
    const { api, mock } = setup()
    const bot = await api.createBot('box-one', 'claude', 'docker')
    expect([bot.runtime, bot.sandboxed, bot.run_as.uid]).toEqual(['docker', true, null])
    expect(bot.volume).toMatch(/^zuis-box-/)
    await api.start('box-one', {})
    expect(mock.bot('box-one').run_as.uid).toBe(1000)
  })

  it('makes a local bot when no runtime is named', async () => {
    const { api } = setup()
    const bot = await api.createBot('plain', 'claude')
    expect([bot.runtime, bot.sandboxed, bot.volume]).toEqual(['local', false, null])
  })

  it('is refused with runtime_unavailable when docker cannot be used', async () => {
    const { api } = setup({
      runtimes: [
        { name: 'local', available: true, sandboxed: false, run_as: { uid: 1000, same_user: true, user_namespace: 'none' } },
        { name: 'docker', available: false, reason: 'Docker does not answer', sandboxed: true, run_as: { uid: null, same_user: null, user_namespace: 'none' } },
      ],
    })
    const error = await api.createBot('box-two', 'claude', 'docker').catch((e: unknown) => e)
    expect(error).toBeInstanceOf(ApiError)
    expect([(error as ApiError).status, (error as ApiError).code]).toEqual([503, 'runtime_unavailable'])
  })

  it('names the volume that a remove keeps, and says nothing for a local bot', async () => {
    const { api } = setup()
    const left = await api.remove('sandbox-bot')
    expect(left?.volume?.kept).toBe(true)
    expect(left?.volume?.name).toMatch(/^zuis-box-/)
    expect(await api.remove('docs-bot')).toBeUndefined()
  })

  it('says that a volume that was gone already is not kept', async () => {
    const { api } = setup()
    expect((await api.remove('lost-bot'))?.volume?.kept).toBe(false)
  })

  it('refuses to start a bot that is gone', async () => {
    const { api } = setup()
    const error = await api.start('lost-bot', {}).catch((e: unknown) => e)
    expect([(error as ApiError).status, (error as ApiError).code]).toEqual([409, 'runtime_gone'])
  })
})
