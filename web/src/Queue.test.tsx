// The queue and the banner of a bot that is not ready, by what they are given.
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { NotReady } from '@/components/queue/NotReady'
import { Queue, type Waiting } from '@/components/queue/Queue'

afterEach(cleanup)

const message = (id: number, more: Partial<Waiting> = {}): Waiting => ({
  id,
  text: `message ${id}`,
  position: id,
  via: 'web-password',
  actor: null,
  from_bot: null,
  queuedAt: '2027-01-02T12:41:00Z',
  sending: false,
  ...more,
})

function show(rows: Waiting[]) {
  const asked = { onDelete: vi.fn(), onDeleteAll: vi.fn(), onMove: vi.fn() }
  render(<Queue rows={rows} why="sends the first when this turn ends" {...asked} />)
  return asked
}

const rows = () => screen.queryAllByRole('listitem')
const press = (row: number, name: string) => fireEvent.click(within(rows()[row]).getByRole('button', { name }))
const drag = (from: number, to: number) => {
  fireEvent.dragStart(rows()[from])
  fireEvent.dragOver(rows()[to])
  fireEvent.drop(rows()[to])
}

describe('the queue', () => {
  it('does not ask about Delete all again once the queue has run empty', () => {
    const queueOf = (rows: Waiting[]) => <Queue rows={rows} why="" onDelete={() => {}} onDeleteAll={() => {}} onMove={() => {}} />
    const { rerender } = render(queueOf([message(1), message(2)]))
    fireEvent.click(screen.getByRole('button', { name: 'Delete all…' }))
    expect(screen.queryByRole('alertdialog')).toBeTruthy()
    rerender(queueOf([]))
    rerender(queueOf([message(3), message(4)]))
    expect(screen.queryByRole('alertdialog')).toBeNull()
  })

  it('is not there with nothing waiting', () => {
    show([])
    expect(screen.queryByRole('region', { name: 'Queue' })).toBeNull()
  })

  it('lists who sent what, in the order given, with the number', () => {
    show([message(7, { position: 1 }), message(3, { position: 2, from_bot: 'planner' }), message(5, { position: 3, via: 'client-local', actor: 'nightly' })])
    expect(rows().map((r) => r.querySelector('b')?.textContent)).toEqual(['Browser', 'planner', 'nightly'])
    expect(rows()[1].textContent).toContain('message 3')
    expect(screen.getByRole('region').textContent).toContain('3 waiting· sends the first when this turn ends')
  })

  it('folds to one line with the next message', () => {
    show([message(1), message(2)])
    fireEvent.click(screen.getByRole('button', { name: 'Queue' }))
    expect(rows()).toHaveLength(0)
    expect(screen.getByRole('region').textContent).toContain('next: Browser, “message 1”')
    expect(screen.queryByRole('button', { name: 'Delete all…' })).toBeNull()
  })

  it('asks for a delete, and keeps the row until the rows change', () => {
    const asked = show([message(1), message(2)])
    press(1, 'Delete')
    expect(asked.onDelete).toHaveBeenCalledWith(2)
    expect(rows()).toHaveLength(2)
  })

  it('gives the row being typed no control, and does not count it as deleted', () => {
    show([message(1, { sending: true, position: null }), message(2, { position: 1 }), message(3, { position: 2, from_bot: 'planner' })])
    expect(within(rows()[0]).queryAllByRole('button')).toHaveLength(0)
    expect(rows()[0].textContent).toContain('Sending…')
    // Only what waits is counted and numbered, as zuisd does.
    expect(screen.getByRole('region').textContent).toContain('2 waiting')
    expect(rows().map((r) => r.querySelector('.tabular-nums')?.textContent)).toEqual(['', '1', '2'])
    expect(rows()[0].getAttribute('draggable')).toBe('false')
    // Nothing passes it.
    expect(within(rows()[1]).getByRole('button', { name: 'Move up' })).toHaveProperty('disabled', true)
    fireEvent.click(screen.getByRole('button', { name: 'Delete all…' }))
    const question = screen.getByRole('alertdialog')
    expect(question.textContent).toContain('Delete all 2 waiting messages?')
    expect(question.textContent).toContain('1 of them is from a bot or a program. The bot gets none of the 2.')
  })

  it('gives no number when the only row is being typed', () => {
    show([message(1, { sending: true, position: null })])
    expect(screen.getByRole('region').textContent).not.toContain('waiting·')
    fireEvent.click(screen.getByRole('button', { name: 'Queue' }))
    expect(screen.getByRole('region').textContent).not.toContain('next:')
  })

  it('folded, names the first that waits, not the one being typed', () => {
    show([message(1, { sending: true, position: null }), message(2, { position: 1 })])
    fireEvent.click(screen.getByRole('button', { name: 'Queue' }))
    expect(screen.getByRole('region').textContent).toContain('next: Browser, “message 2”')
  })

  it('shows the arrows where nothing can hover', () => {
    show([message(1), message(2)])
    expect(within(rows()[0]).getByRole('button', { name: 'Move up' }).parentElement!.className).toContain('[@media(hover:none)]:opacity-100')
  })

  it('deletes all only after the question', () => {
    const asked = show([message(1), message(2)])
    fireEvent.click(screen.getByRole('button', { name: 'Delete all…' }))
    expect(asked.onDeleteAll).not.toHaveBeenCalled()
    fireEvent.click(within(screen.getByRole('alertdialog')).getByRole('button', { name: 'Delete all' }))
    expect(asked.onDeleteAll).toHaveBeenCalledOnce()
  })

  it('names the message a moved one goes before', () => {
    const asked = show([message(10), message(20), message(30)])
    press(1, 'Move up')
    press(0, 'Move down')
    press(1, 'Move down')
    expect(asked.onMove.mock.calls).toEqual([
      [20, 10],
      [10, 30],
      [20, null],
    ])
  })

  it('moves by dragging, down behind the row and up before it', () => {
    const asked = show([message(10), message(20), message(30)])
    drag(0, 1)
    drag(0, 2)
    drag(2, 0)
    drag(1, 1)
    expect(asked.onMove.mock.calls).toEqual([
      [10, 30],
      [10, null],
      [30, 10],
    ])
  })
})

describe('what a bot waits for', () => {
  const banner = (waitingFor: string, onOpenTerminal?: () => void) => {
    render(
      <MemoryRouter>
        <NotReady waitingFor={waitingFor} agent="Claude Code" home="~/bots/helper" onOpenTerminal={onOpenTerminal} />
      </MemoryRouter>,
    )
    const text = screen.getByRole('status').textContent
    cleanup()
    return text
  }

  it('has its words for each, and those of other for a value it does not know', () => {
    expect(banner('permission')).toContain('Waits for your permission')
    expect(banner('trust')).toContain('Claude Code asks whether you trust ~/bots/helper.')
    expect(banner('sign_in')).toContain('Not signed inSign in to Claude Code')
    expect(banner('picker')).toContain('A menu is open in the terminal')
    expect(banner('draft')).toContain('There is text in the input box')
    expect(banner('other')).toContain('Not ready for a message')
    expect(banner('something_new')).toBe(banner('other'))
  })

  it('offers the terminal only when it is not shown', () => {
    expect(banner('permission')).not.toContain('Open terminal')
    expect(banner('permission', () => {})).toContain('Open terminal')
  })
})
