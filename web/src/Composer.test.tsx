// The composer beside a running turn, and the questions that cancel what waits.
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { Composer } from '@/components/Composer'
import { StopBotConfirm, SwitchSessionConfirm } from '@/components/queue/Stops'

afterEach(() => {
  cleanup()
  localStorage.clear()
})

function compose(more: { onInterrupt?: () => void; interrupting?: boolean; queued?: boolean } = {}) {
  const onSend = vi.fn(async () => {})
  render(<Composer name="helper" sending={false} onSend={onSend} {...more} />)
  return onSend
}

const write = (text: string) => fireEvent.change(screen.getByRole('textbox', { name: 'Message' }), { target: { value: text } })
const button = (name: string) => screen.queryByRole('button', { name })

describe('the composer while a turn runs', () => {
  it('has the stop beside Send, with an empty box and with text', async () => {
    const onInterrupt = vi.fn()
    const onSend = compose({ onInterrupt })
    expect(button('Send')).toHaveProperty('disabled', true)
    write('and then the docs')
    fireEvent.click(button('Stop this turn')!)
    expect(onInterrupt).toHaveBeenCalledOnce()
    expect(onSend).not.toHaveBeenCalled()
    fireEvent.click(button('Send')!)
    await waitFor(() => expect(onSend).toHaveBeenCalledWith('and then the docs'))
    expect(onInterrupt).toHaveBeenCalledOnce()
  })

  it('does not ask for a second stop while the first is not answered', () => {
    const onInterrupt = vi.fn()
    compose({ onInterrupt, interrupting: true })
    fireEvent.click(button('Stop this turn')!)
    expect(onInterrupt).not.toHaveBeenCalled()
  })

  it('has no stop when there is no turn to stop', () => {
    compose()
    expect(button('Stop this turn')).toBeNull()
  })

  it('says what follows a stop when messages wait', () => {
    compose({ onInterrupt: () => {}, queued: true })
    expect(button('Stop this turn')!.title).toBe('Stops this turn. The next waiting message is sent after it.')
    cleanup()
    compose({ onInterrupt: () => {} })
    expect(button('Stop this turn')!.title).toBe('Stop this turn')
  })

  it('has no Expand button: the box grows by itself', () => {
    compose()
    expect(button('Expand prompt')).toBeNull()
  })
})

describe('the questions that cancel what waits', () => {
  const asked = () => ({ open: true, name: 'helper', onConfirm: vi.fn(), onClose: vi.fn() })
  const text = () => screen.getByRole('alertdialog').textContent

  it('Stop bot says how many, and nothing about none', () => {
    const props = asked()
    render(<StopBotConfirm {...props} waiting={3} />)
    expect(text()).toContain('This will stop helper. You can start it again at any time.3 waiting messages are cancelled. Their text stays in Logs.')
    fireEvent.click(button('Stop bot')!)
    expect(props.onConfirm).toHaveBeenCalledOnce()
    cleanup()
    render(<StopBotConfirm {...asked()} waiting={1} />)
    expect(text()).toContain('1 waiting message is cancelled. Its text stays in Logs.')
    cleanup()
    render(<StopBotConfirm {...asked()} waiting={0} />)
    expect(text()).not.toContain('cancelled')
  })

  it('a switch of session says it too', () => {
    const props = asked()
    render(<SwitchSessionConfirm {...props} session="fix the tests" waiting={2} />)
    expect(text()).toContain('helper is stopped and started again with "fix the tests".2 waiting messages are cancelled.')
    fireEvent.click(button('Switch')!)
    expect(props.onConfirm).toHaveBeenCalledOnce()
  })
})
