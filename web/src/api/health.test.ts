import { describe, expect, it } from 'vitest'
import { createMock } from '@/mock/server'
import { createApi, EVERYTHING } from './client'

describe('the health of zuisd', () => {
  it('is read from the engines route, since /v1/health holds no version or engines', async () => {
    const mock = createMock({ delay: 0 })
    const api = createApi(mock.fetch, 'http://zuis.test', EVERYTHING)
    const health = await api.health()
    expect(health.version).toBeTruthy()
    expect(health.engines[0].kind).toBe('herdr')
    expect(mock.calls.some((call) => call.endsWith('/v1/health/engines'))).toBe(true)
    expect(mock.calls.some((call) => call.endsWith('/v1/health'))).toBe(false)
  })
})
