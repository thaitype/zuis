// The main flows, through the web UI that zuisd serves, against a
// real Herdr and a stand-in agent. `pnpm --filter web e2e`. SHOTS=<dir> keeps
// pictures of the steps.
import assert from 'node:assert/strict'
import { existsSync, mkdirSync, readFileSync } from 'node:fs'
import path from 'node:path'
import { openBrowser, sleep, until } from './browser.mjs'
import { build, createStack } from './stack.mjs'

build()
const stack = createStack()
let page
let step = 'start'
const shots = process.env.SHOTS
if (shots) mkdirSync(shots, { recursive: true })

async function begin(name) {
  step = name
  console.log(`- ${name}`)
}

const status = () => page.js(`document.querySelector('header [data-status]')?.textContent ?? ''`)
async function isStatus(want, timeout) {
  let seen
  await until(async () => (seen = await status()) === want, `status ${want}`, timeout).catch(() => {
    throw new Error(`timed out waiting for status ${want}; the last one seen was ${seen}`)
  })
}
const isReason = async (want) =>
  assert.equal(await page.js(`document.querySelector('header [data-status]').title`), want)
const bodyHas = (text) => page.js(`document.body.innerText.includes(${JSON.stringify(text)})`)
const see = (text, timeout) => until(() => bodyHas(text), `the text ${JSON.stringify(text)}`, timeout)
// xterm writes some spaces as non-breaking ones.
const textOf = (selector) => `document.querySelector('${selector}')?.textContent.replaceAll('\\u00a0', ' ')`
const screenHas = (text, selector = '[data-testid=terminal]') =>
  until(() => page.js(`${textOf(selector)}?.includes(${JSON.stringify(text)})`), `${text} on the screen`)

/** Counts the reads of a screen or a transcript that the page makes from here on. */
const countReads = () =>
  page.js(`(() => {
    const real = window.fetch
    window.reads = 0
    window.turns = 0
    window.fetch = (request, init) => {
      const url = String(request.url ?? request)
      if (url.includes('/screen')) window.reads++
      if (url.includes('/transcript')) window.turns++
      return real(request, init)
    }
  })()`)
const reads = () => page.js('window.reads')
const transcriptHas = (text) => screenHas(text, '[data-testid=transcript]')
const sendDisabled = () => page.js(`document.querySelector('[data-testid=send]')?.disabled`)

/** Sends from the composer and checks the agent got exactly `want`. */
async function send(text, want = text) {
  const before = stack.read('input').length
  // The page may hear of an emptied queue a little late. Until it does, the
  // button is the split one, and a click aimed at it can miss the plain one.
  await until(() => page.js(`!document.querySelector('[aria-label="Other ways to send"]')`), 'the plain Send button')
  await page.click('textarea[aria-label=Message]')
  await page.type(text)
  await page.click('[data-testid=send]')
  const got = () => stack.read('input').slice(before).replace(/\x1b\[20[01]~/g, '').replaceAll('\r', '\n')
  await until(() => got() === `${want}\n`, `the agent to get the message (${got().length} of ${want.length + 1} characters)`).catch(async (e) => {
    // Whether the click missed, or zuisd took the message and did not type it.
    console.log(await page.js(`(async () => JSON.stringify({ box: document.querySelector('textarea[aria-label=Message]')?.value, log: (await (await fetch('/v1/logs?before=latest&limit=3')).json()).entries.map((x) => [x.text, x.state]) }))()`))
    throw e
  })
  await until(() => page.js(`document.querySelector('textarea[aria-label=Message]')?.value !== ${JSON.stringify(text)}`), 'the box to clear')
}

async function menu(item) {
  await page.click('[aria-label="Bot menu"]')
  await page.click(`=${item}`)
}
const confirm = () => page.click('[role=alertdialog] button:last-of-type')

/** Stops the open bot, and checks that its agent left when asked to. */
async function stop() {
  const exits = () => stack.read('exits').split('\n').length
  const before = exits()
  await menu('Stop bot')
  await confirm()
  // zuisd waits 20 s for the agent before it closes the pane itself.
  await isStatus('stopped', 40_000)
  assert.equal(exits(), before + 1, 'the agent did not obey /exit: zuisd closed its pane')
}

async function addBot(name, profile) {
  await page.click('[aria-label="Add bot"]')
  await page.click('[role=dialog] input')
  await page.type(name)
  await until(() => page.js(`!!document.querySelector('[role=dialog] option[value=${profile}]')`), 'the profile in the list')
  await page.choose('[role=dialog] select', profile)
  await page.click('=Create')
  await until(() => page.js(`location.pathname === '/bots/${name}'`), `the page of ${name}`)
}

async function addProfile(name, command, kind) {
  await page.click('=Add profile')
  if (kind) await page.choose('[role=dialog] select', kind)
  await page.click('[role=dialog] input')
  await page.type(name)
  await page.click('[role=dialog] input.font-mono')
  await page.type(command)
  await page.click('=Save profile')
  await until(() => page.js(`!document.querySelector('[role=dialog]')`), 'the dialog to close')
  await see(name)
}

/** Down to Yes and Enter, with the key bar. */
async function trust() {
  await isStatus('blocked')
  await screenHas('❯ No, exit')
  // The key bar is what there is with capture off.
  if (await page.js(`!document.querySelector('[aria-label="Send Down key"]')`)) {
    await page.click('[aria-label="Toggle keyboard capture"]')
  }
  await page.click('[aria-label="Send Down key"]')
  await screenHas('❯ Yes')
  await page.click('[aria-label="Send Enter key"]')
  await isStatus('idle')
  // Once answered, a bot goes back to its transcript.
  await page.click('=terminal')
}

try {
  await stack.startDaemon()
  page = await openBrowser(path.join(stack.base, 'browser'))
  await page.size(1280, 800)

  await begin('0: set the password with the code zuisd printed, and sign in')
  await page.goto(`${stack.url}/bots`)
  await see('Set a password')
  if (shots) await page.shot(`${shots}/login-1-setup.png`)
  const code = await until(() => /The setup code is (\w{8});/.exec(stack.log.join(''))?.[1], 'the setup code on standard error')
  const focus = (selector, index = 0) => page.js(`document.querySelectorAll(${JSON.stringify(selector)})[${index}].focus()`)
  console.log(`  setup code printed by zuisd: ${code}`)
  const password = 'an e2e password, long enough'
  await focus('input[autocomplete=off]')
  await page.type(code.toLowerCase())
  await focus('input[autocomplete=new-password]', 0)
  await page.type(password)
  await focus('input[autocomplete=new-password]', 1)
  await page.type(password)
  if (shots) await page.shot(`${shots}/login-2-setup-filled.png`)
  await page.click('=Set the password and sign in')
  await see('No bots yet')
  if (shots) await page.shot(`${shots}/login-3-signed-in.png`)

  // Sign out ends this browser's session; the password signs in again.
  await begin('0: sign out, and sign in again with the password')
  await page.click('[aria-label^="Account menu"]')
  await page.click('=Sign out')
  await see('Sign in')
  assert.equal(await page.js(`fetch('/v1/bots').then((r) => r.status)`), 401, 'no session, no bots')
  if (shots) await page.shot(`${shots}/login-4-signed-out.png`)
  await focus('input[type=password]')
  await page.type(password)
  await page.click('button[type=submit]')
  await see('No bots yet')
  if (shots) await page.shot(`${shots}/login-5-signed-in-again.png`)

  await begin('add a profile for the stand-in, and one that cannot start')
  await page.goto(`${stack.url}/settings`)
  await addProfile('stand-in', stack.standIn)
  await addProfile('broken', '/nonexistent/claude')

  await begin('1-4: add a bot, answer the trust question')
  await page.goto(`${stack.url}/bots`)
  await see('No bots yet')
  assert.equal(
    await page.js(`fetch(document.querySelector('link[rel=icon]').href).then((r) => r.status + ' ' + r.headers.get('content-type'))`),
    '200 image/svg+xml',
    'zuisd serves the icon',
  )
  await addBot('claude-1', 'stand-in')
  await isStatus('blocked')
  assert.ok(existsSync(path.join(stack.bots, 'claude-1/CLAUDE.md')), 'the home has CLAUDE.md')
  assert.equal(await page.js(`document.querySelector('[aria-label=View] [aria-pressed=true]').textContent`), 'terminal')
  await page.click('textarea[aria-label=Message]')
  await page.type('hi')
  assert.equal(await sendDisabled(), false, 'a blocked bot can be written to')
  if (shots) await page.shot(`${shots}/trust.png`)
  await trust()
  await page.js(`document.querySelector('textarea[aria-label=Message]').select(); document.execCommand('delete')`)

  await begin('5-6: messages arrive as typed')
  await send('Reply with the word PONG only.')
  await screenHas('● got: Reply with the word PONG only.')
  await send('first line\nsecond line\nthird line')
  await send('ตอบว่า PONG เท่านั้น')
  await send('x'.repeat(20_000))
  // The control characters go; what is left of the sequence is plain text.
  await send('before\x1b[201~after\x03', 'before[201~after')

  await begin('the composer grows with its text to 40% of the page, and is two lines again after a send')
  await page.size(1280, 800)
  const box = 'document.querySelector("textarea[aria-label=Message]")'
  // Not there for a moment after a new load.
  const height = () => page.js(`${box}?.clientHeight ?? 0`)
  const isHeight = (fits, what) => until(async () => fits(await height()), `the composer ${what}`)
  const twoLines = await height()
  const long = Array.from({ length: 30 }, (_, i) => `line ${i + 1}`).join('\n')
  await page.click('textarea[aria-label=Message]')
  await page.type('one\ntwo\nthree\nfour\nfive')
  await isHeight((h) => h > twoLines * 2 && h < 320, 'to hold five lines')
  await page.js(`${box}.select(); document.execCommand('delete')`)
  await isHeight((h) => h === twoLines, 'to be two lines when emptied')
  await send(long)
  await isHeight((h) => h === twoLines, 'to be two lines after a send')
  // From the history, and then from the draft that a new page finds.
  await page.click('[aria-label=More]')
  await page.click('=History')
  await page.click('[role=dialog] li button')
  await isHeight((h) => h === 320, 'to grow to 40% for a text from the history')
  assert.ok(await page.js(`${box}.scrollHeight > ${box}.clientHeight`), 'and to scroll beyond that')
  await page.goto(await page.js('location.href'))
  await isHeight((h) => h === 320, 'to grow for a kept draft')
  await page.js(`${box}.select(); document.execCommand('delete')`)
  await isHeight((h) => h === twoLines, 'to be two lines when emptied again')

  await begin('live: the screen changes on the page without being asked for')
  await countReads()
  await send('later')
  await screenHas('● waiting')
  await sleep(1000)
  const quiet = await reads()
  await sleep(3000)
  assert.equal(await reads(), quiet, 'no reads while nothing changes')
  await screenHas('● done later')
  assert.ok((await reads()) > quiet, 'read when it changed')

  await begin('history: earlier output holds still, and more comes at the top')
  await send('rows')
  await screenHas('row 600')
  const history = '[data-testid=history]'
  // Over the text, with the pane as large as the box: nothing is there to
  // scroll, so the wheel opens what came before, and scrolls in it.
  const overText = () =>
    page.js(`(() => { const r = document.querySelector('[data-testid=terminal] .overflow-auto').getBoundingClientRect(); return [r.x + 200, r.y + r.height / 2] })()`)
  const historyTop = () => page.js(`document.querySelector('${history}')?.scrollTop ?? null`)
  await until(
    async () => page.js(`(() => { const b = document.querySelector('[data-testid=terminal] .overflow-auto'); return b.scrollHeight <= b.clientHeight })()`),
    'the pane to fit the box',
  )
  // A wheel turns in large steps, a trackpad in many small ones.
  for (const [delta, turns] of [[-100, 3], [-4, 30]]) {
    const [x, y] = await overText()
    for (let i = 0; i < turns; i++) await page.wheel(x, y, delta)
    await screenHas('row 450', history)
    await sleep(500)
    const from = await historyTop()
    for (let i = 0; i < turns; i++) await page.wheel(x, y, delta)
    await until(async () => (await historyTop()) < from, `the history to scroll up by ${delta}`)
    for (let i = 0; i < 60 && (await historyTop()) !== null; i++) {
      await page.wheel(x, y, 400)
      await sleep(50)
    }
    await until(async () => (await historyTop()) === null, 'the live screen again at the bottom')
    await screenHas('? for shortcuts')
  }

  // A phone, opened on a pane that a taller window had sized: one swipe down
  // opens what came before.
  await page.size(1280, 1100)
  await until(() => page.js(`document.querySelector('[data-testid=terminal] .xterm-screen').offsetHeight > 700`), 'a tall pane')
  await page.size(390, 844, true)
  await page.goto(await page.js('location.href'))
  await page.click('=terminal')
  await until(() => page.js(`document.querySelector('[data-testid=terminal] .xterm-screen')?.offsetWidth < 400`), 'the narrow pane')
  await sleep(1500)
  assert.equal(
    await page.js(`(() => { const b = document.querySelector('[data-testid=terminal] .overflow-auto'); return b.scrollHeight - b.clientHeight })()`),
    0,
    'nothing to scroll past the last row',
  )
  const [x, y] = await overText()
  await page.swipe(x, y, 250)
  await screenHas('row 450', history)
  await page.click('=Back to live')
  await page.size(1280, 800)
  await until(() => page.js(`document.querySelector('[data-testid=terminal] .xterm-screen').offsetWidth > 600`), 'the wide pane')

  await page.click('=Earlier output')
  await screenHas('row 450', history)
  assert.equal(await page.js(`${textOf(history)}.includes('row 250')`), false, '200 rows at first')
  // The first row of the history that is in view.
  const at = () => page.js(`(() => {
    const view = document.querySelector('${history}').getBoundingClientRect()
    const rows = [...document.querySelectorAll('${history} .xterm-rows > div')]
    return rows.find((r) => r.getBoundingClientRect().bottom > view.top + 2)?.textContent.replaceAll('\\u00a0', ' ').trim()
  })()`)
  await sleep(500)
  await page.js(`document.querySelector('${history}').scrollTop = 0`)
  const top = await at()
  assert.ok(/^row 4\d\d$/.test(top), `200 rows back: ${top}`)
  await screenHas('row 250', history)
  await sleep(500)
  assert.equal(await at(), top, 'the place was kept')
  if (shots) await page.shot(`${shots}/history.png`)
  await page.click('=Back to live')
  await screenHas('? for shortcuts')

  // Shift+Tab is how Claude Code changes its permission mode.
  await page.click('[aria-label="Send BackTab key"]')
  await until(() => stack.read('input').endsWith('\x1b[Z'), 'Shift+Tab to reach the agent')
  await send('after Shift+Tab')

  // xterm paints black of its own, which would hide the colour of the theme.
  const painted = await page.js(`[...document.querySelectorAll('[data-testid=terminal] .xterm, [data-testid=terminal] .xterm *')]
    .filter((e) => !e.closest('.xterm-rows, .xterm-helpers, .xterm-selection, .scrollbar') && getComputedStyle(e).backgroundColor !== 'rgba(0, 0, 0, 0)')
    .map((e) => e.className + ' ' + getComputedStyle(e).backgroundColor)`)
  assert.deepEqual(painted, [], 'the terminal shows the colour of the theme')

  await begin('resize: the pane takes the size of the box, and again when the window changes')
  // What the program in the pane is told its terminal is, against what the box holds.
  const fitted = () =>
    page.js(`(() => {
      const xterm = document.querySelector('[data-testid=terminal] .xterm-screen')
      const box = xterm.closest('.overflow-auto')
      const [cols, rows] = ${JSON.stringify(stack.read('size'))}.split('x').map(Number)
      return { cols, rows, zoom: Number(xterm.closest('.w-max').style.zoom || 1), width: box.clientWidth - 16, height: box.clientHeight,
        screenWidth: xterm.offsetWidth, screenHeight: xterm.offsetHeight }
    })()`)
  const fills = async () => {
    const f = await fitted()
    const cell = { w: f.screenWidth / f.cols, h: f.screenHeight / f.rows }
    // The xterm is as large as the pane, and no more cells would fit.
    const full = (used, room, one) => used <= room + 1 && room - used < one + 1
    return f.zoom === 1 && full(f.screenWidth, f.width, cell.w) && full(f.screenHeight, f.height, cell.h) && f
  }
  const wide = await until(fills, 'the pane to fill the box')
  if (shots) await page.shot(`${shots}/resize-wide.png`)
  await page.size(900, 600)
  const narrow = await until(async () => {
    const f = await fills()
    return f && f.cols < wide.cols && f.rows < wide.rows && f
  }, 'a smaller pane for a smaller window')
  if (shots) await page.shot(`${shots}/resize-narrow.png`)
  await page.size(1280, 800)
  await until(async () => (await fills())?.cols > narrow.cols, 'the wide pane again')

  // A phone has the columns it needs, and nothing to scroll sideways.
  await page.size(390, 844, true)
  const phone = await until(async () => {
    const f = await fills()
    return f && f.cols < narrow.cols && f
  }, 'a pane as narrow as a phone')
  const sideways = () => page.js(`(() => { const b = document.querySelector('[data-testid=terminal] .overflow-auto'); return b.scrollWidth - b.clientWidth })()`)
  assert.ok((await sideways()) <= 0, `no sideways scroll at ${phone.cols} columns`)
  console.log('  phone:', phone.cols, 'x', phone.rows)
  if (shots) await page.shot(`${shots}/resize-phone.png`)
  await page.size(1280, 800)
  await until(async () => (await fills())?.cols > narrow.cols, 'the wide pane after the phone')

  await begin('keyboard capture: keys typed at the terminal reach the agent, the composer keeps its own')
  await page.click('[aria-label="Toggle keyboard capture"]')
  await page.click('[data-testid=terminal] .xterm-screen')
  await see('Capturing…')
  await page.press('a')
  await page.press('b')
  await page.press('Backspace', { keyCode: 8 })
  await page.press('Enter', { keyCode: 13, text: '\r' })
  await until(() => stack.read('input').endsWith('ab\x7f\r'), 'the four keys as typed')
  if (shots) await page.shot(`${shots}/capture.png`)
  // A new line, not a send: Alt+Enter as the pane gets it.
  for (const held of [{ shift: true }, { alt: true }]) {
    const typed = stack.read('input').length
    await page.press('Enter', { keyCode: 13, text: '\r', ...held })
    await until(() => stack.read('input').length > typed, 'the key to arrive')
    await sleep(500)
    assert.equal(stack.read('input').slice(typed), '\x1b\r', `Enter with ${Object.keys(held)[0]}`)
  }
  await page.press('z', { ctrl: true })
  await see('would suspend')
  assert.equal(stack.read('input').includes('\x1a'), false, 'Ctrl+Z was not typed')
  const before = stack.read('input')
  await page.click('textarea[aria-label=Message]')
  await page.press('h')
  await page.press('i')
  assert.equal(await page.js(`document.querySelector('textarea[aria-label=Message]').value`), 'hi')
  await sleep(1000)
  assert.equal(stack.read('input'), before, 'nothing typed in the composer reaches the pane')
  await page.js(`document.querySelector('textarea[aria-label=Message]').select(); document.execCommand('delete')`)
  await page.click('[aria-label="Toggle keyboard capture"]')

  await begin('the bot list: dragged shut, hidden from the menu, and no line above the composer')
  const listWidth = () => page.js(`document.querySelector('[data-panel-id="bots-list"]').getBoundingClientRect().width`)
  const shown = () => until(async () => (await listWidth()) > 150, 'the bot list')
  const hidden = () => until(async () => (await listWidth()) < 1, 'the bot list to be hidden')
  const lineAboveComposer = () => page.js(`getComputedStyle(document.querySelector('[data-testid=composer-dock]')).borderTopWidth`)
  await shown()
  // Filled in, the box takes the room it takes when empty: its clear button is there either way.
  const placeholderFits = () =>
    page.js(`(() => {
      const box = document.querySelector('input[aria-label="Search bots"]')
      const set = (v) => Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(box, v)
      set(box.placeholder)
      const fits = box.scrollWidth <= box.clientWidth
      set('')
      return fits
    })()`)
  for (const [width, height] of [[1280, 800], [900, 800]]) {
    await page.size(width, height)
    await sleep(300)
    console.log('  list:', Math.round(await listWidth()), 'px at', width)
    assert.ok(await placeholderFits(), `the search hint is cut at ${width}`)
  }
  await page.size(1280, 800)
  assert.equal(await lineAboveComposer(), '0px', 'above the composer, under the terminal')
  const [hx, hy] = await page.js(`(() => { const r = document.querySelector('[role=separator]').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2] })()`)
  await page.drag([hx, hy], [20, hy])
  await hidden()
  if (shots) await page.shot(`${shots}/panel-hidden.png`)
  const clear = () =>
    page.js(`(() => {
      const button = document.querySelector('button[aria-label="Show bot panel"]').getBoundingClientRect()
      return [...document.querySelectorAll('[data-testid=terminal] .xterm-screen, [data-testid=composer-dock] > *')]
        // Not what is not drawn, such as the place of an empty queue: it has no box.
        .filter((e) => e.getClientRects().length)
        .every((e) => e.getBoundingClientRect().left >= button.right)
    })()`)
  assert.ok(await clear(), 'the button covers the terminal or the composer')
  await page.click('[aria-label="Show bot panel"]')
  await shown()
  // Back at its smallest width, which the drag went through.
  console.log('  list after a drag:', Math.round(await listWidth()), 'px')
  assert.ok(await placeholderFits(), 'the search hint is cut at the smallest width')
  await menu('Hide bot panel')
  await hidden()
  await menu('Show bot panel')
  await shown()
  await page.click('=transcript')
  assert.equal(await lineAboveComposer(), '0px', 'above the composer, under the transcript')
  if (shots) await page.shot(`${shots}/panel-transcript.png`)
  await page.click('=terminal')
  if (shots) await page.shot(`${shots}/panel-terminal.png`)
  const bot = await page.js('location.href')
  await page.size(390, 844, true)
  await page.goto(new URL('/bots', bot).href)
  await until(() => page.js(`!!document.querySelector('input[aria-label="Search bots"]')`), 'the list of a phone')
  assert.ok(await placeholderFits(), 'the search hint is cut on a phone')
  if (shots) await page.shot(`${shots}/list-phone.png`)
  await page.size(1280, 800)
  await page.goto(bot)
  await isStatus('idle')

  await begin('7: a permission form, from the Transcript tab')
  await page.click('=transcript')
  await transcriptHas('got: after Shift+Tab')
  await send('ask permission')
  await isStatus('blocked')
  await screenHas('Do you want to proceed?')
  await page.click('textarea[aria-label=Message]')
  await page.type('no')
  await see('Waits for your permission')
  const atForm = stack.read('input')
  await page.click('[data-testid=send]')
  await until(() => page.js(`!!document.querySelector('[aria-label=Queue] [title="no"]')`), 'the message in the queue')
  await sleep(1000)
  assert.equal(stack.read('input'), atForm, 'nothing is typed at a permission form')
  const tag = () => page.js(`document.querySelector('[data-testid=bot-row][data-status=blocked] .status-tag')?.textContent ?? ''`)
  await until(async () => (await tag()) === 'permission', 'the list to say what the bot waits for')
  await page.click('[aria-label="Send Enter key"]')
  await transcriptHas('made')
  await until(() => stack.read('input').slice(atForm.length).includes('no'), 'the waiting message, after the answer')
  await isStatus('idle')

  await begin('the transcript: it grows without being asked for, and the session is listed')
  await countReads()
  const answers = () => page.js(`${textOf('[data-testid=transcript]')}.split('done later').length - 1`)
  const earlier = await answers()
  await send('later')
  await sleep(1000)
  const settled = await page.js('window.turns')
  await sleep(3000)
  assert.equal(await page.js('window.turns'), settled, 'no transcript reads while nothing is written')
  await until(async () => (await answers()) === earlier + 1, 'the answer in the transcript')
  const atBottom = () =>
    page.js(`(() => { const el = document.querySelector('[data-testid=transcript]'); return el.scrollHeight - el.scrollTop - el.clientHeight < 8 })()`)
  await until(atBottom, 'the newest turn in view')
  if (shots) await page.shot(`${shots}/transcript.png`)
  await page.click('[aria-label=Sessions]')
  // Named by the first thing said in it.
  await see('Reply with the word PONG only.')
  await sleep(500)
  assert.ok(await atBottom(), 'still at the newest turn beside the sessions')
  if (shots) await page.shot(`${shots}/sessions.png`)
  await page.click('[aria-label=Sessions]')

  await begin('7b: a send while working waits, and follows a stopped turn')
  await page.click('=terminal')
  await send('work')
  await isStatus('working')
  const pulse = () =>
    page.js(`getComputedStyle(document.querySelector('[data-testid=bot-row][data-status=working] .status-dot') ?? document.body).animationName`)
  await until(async () => (await pulse()) === 'status-pulse', 'the dot of the working row to pulse')
  await page.lessMotion(true)
  assert.equal(await pulse(), 'none', 'no pulse for those who ask for less motion')
  await page.lessMotion(false)
  await page.click('textarea[aria-label=Message]')
  await page.type('too soon')
  await page.click('[data-testid=send]')
  await until(() => page.js(`!!document.querySelector('[aria-label=Queue] [title="too soon"]')`), 'the message in the queue')
  await page.click('[aria-label="Stop this turn"]')
  await until(() => stack.read('input').includes('too soon'), 'the waiting message, after the stop')
  await until(() => page.js(`!document.querySelector('[aria-label=Queue]')`), 'the queue to be gone')
  await isStatus('idle')

  await begin('the queue: messages wait behind a turn, are moved and deleted, and then typed in order')
  const queueUp = async (...texts) => {
    for (const text of texts) {
      await page.click('textarea[aria-label=Message]')
      await page.type(text)
      await page.click('[data-testid=send]')
      await until(() => page.js(`document.querySelector('textarea[aria-label=Message]').value === ''`), 'the box to clear')
    }
  }
  const waiting = () => page.js(`[...document.querySelectorAll('[aria-label=Queue] li:not(:has(.text-status-working)) span[title]:not([title^=person])')].map((e) => e.title)`)
  const isWaiting = async (want) => {
    let seen
    await until(async () => (seen = await waiting()).join() === want.join(), `the queue ${want}`).catch(() => {
      throw new Error(`the queue is ${seen}, not ${want}`)
    })
  }
  const inRow = (text, name) =>
    page.js(`[...document.querySelectorAll('[aria-label=Queue] li')].find((li) => li.querySelector('span[title="${text}"]')).querySelector('[aria-label="${name}"]').click()`)
  const given = stack.read('input').length
  await send('hold')
  await isStatus('working')
  await queueUp('queued first', 'queued second', 'queued third')
  await isWaiting(['queued first', 'queued second', 'queued third'])
  await see('3 waiting')
  const across = (selector) =>
    page.js(`(() => { const r = document.querySelector('${selector}').getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)] })()`)
  const dock = '[data-testid=composer-dock] textarea[aria-label=Message]'
  const composer = await page.js(`(() => { const r = document.querySelector('${dock}').closest('.border').getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)] })()`)
  assert.deepEqual(await across('[aria-label=Queue]'), composer, 'the queue is as wide as the composer')
  await inRow('queued third', 'Move up')
  await isWaiting(['queued first', 'queued third', 'queued second'])
  await inRow('queued second', 'Delete')
  await isWaiting(['queued first', 'queued third'])
  if (shots) await page.shot(`${shots}/queue.png`)
  // Stopping the turn lets the queue go on.
  await page.click('[aria-label="Stop this turn"]')
  const sinceQueue = () => stack.read('input').slice(given)
  await until(() => sinceQueue().includes('queued third'), 'the queue to be typed', 60_000)
  assert.ok(sinceQueue().indexOf('queued first') < sinceQueue().indexOf('queued third'), 'in the order of the queue')
  assert.ok(!sinceQueue().includes('queued second'), 'the deleted one is not typed')
  await until(() => page.js(`!document.querySelector('[aria-label=Queue]')`), 'the queue to be gone')
  await isStatus('idle', 40_000)
  await send('hold')
  await isStatus('working')
  await queueUp('never one', 'never two')
  await isWaiting(['never one', 'never two'])
  await menu('Stop bot')
  await see('2 waiting messages are cancelled. Their text stays in Logs.')
  await page.click('=Cancel')
  // The same two in Logs, where a reader further down is not moved when a third comes.
  const botPage = await page.js('location.href')
  await page.size(1280, 420)
  await page.goto(`${stack.url}/logs?bot=claude-1`)
  await see('Waiting now · 2')
  const firstRowBelow = () =>
    page.js(`(() => { const r = document.querySelector('[data-testid=log-list] > [data-id]:not([data-id^="-"])'); return Math.round(r.getBoundingClientRect().top) })()`)
  const scrolled = () => page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop`)
  const waitingRow = (text) => `[...document.querySelectorAll('[data-id^="-"]')].find((r) => r.innerText.includes('${text}'))`
  // A waiting row is opened with the page a little down: nothing moves.
  await page.js(`(() => { document.querySelector('[data-testid=log-scroll]').scrollTop = 40 })()`)
  await sleep(500)
  const scrollWas = await scrolled()
  assert.ok(scrollWas > 4, 'the page is scrolled')
  const rowTop = () => page.js(`Math.round(${waitingRow('never two')}.getBoundingClientRect().top)`)
  const wasAt = await rowTop()
  await page.js(`${waitingRow('never two')}.click()`)
  await until(() => page.js(`${waitingRow('never two')}.getAttribute('aria-expanded') === 'true'`), 'the waiting row open')
  await sleep(500)
  assert.deepEqual([await scrolled(), await rowTop()], [scrollWas, wasAt], 'a click scrolls nothing')
  await page.js(`${waitingRow('never two')}.click()`)
  // A reader past the waiting ones keeps the rows when a third comes.
  await page.js(`(() => { const el = document.querySelector('[data-testid=log-scroll]'); const b = document.querySelector('[aria-label="Waiting now"]'); el.scrollTop += b.getBoundingClientRect().bottom - el.getBoundingClientRect().top + 10 })()`)
  await sleep(500)
  const rowWas = await firstRowBelow()
  await page.js(`(async () => {
    const session = await (await fetch('/v1/auth/session')).json()
    await fetch('/v1/bots/claude-1/messages', { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Zuis-CSRF': session.csrf ?? '' }, body: JSON.stringify({ text: 'never three' }) })
  })()`)
  await until(() => page.js(`document.body.innerText.includes('Waiting now · 3')`), 'the third in the waiting ones', 20_000)
  assert.equal(await firstRowBelow(), rowWas, 'the rows did not move under the reader')
  if (shots) await page.shot(`${shots}/logs-waiting.png`)
  await page.size(1280, 800)
  await page.goto(botPage)
  await isWaiting(['never one', 'never two', 'never three'])
  await page.click('=Delete all…')
  await page.click('[role=alertdialog] button:last-of-type')
  await until(() => page.js(`!document.querySelector('[aria-label=Queue]')`), 'the queue to be gone')
  await page.goto(`${stack.url}/logs?bot=claude-1&state=cancelled`)
  await see('never three')
  await see('cancelled')
  assert.ok(!(await page.js(`document.body.innerText.includes('Waiting now')`)), 'nothing waits any more')
  await page.goto(botPage)
  await page.click('[aria-label="Stop this turn"]')
  await isStatus('idle', 40_000)
  assert.ok(!sinceQueue().includes('never'), 'nothing deleted is typed')

  await begin('steer into a turn, from beside Send, past a message that waits')
  /** Sends `text` the way of the menu beside Send: 2 is Steer, 3 is Send now. */
  const other = async (item, text) => {
    await page.click('textarea[aria-label=Message]')
    await page.type(text)
    await page.click('[aria-label="Other ways to send"]')
    await page.click(`[role=menuitem]:nth-child(${item})`)
    await until(() => page.js(`document.querySelector('textarea[aria-label=Message]').value === ''`), 'the box to clear')
  }
  let mark = stack.read('input').length
  const typedSince = () => stack.read('input').slice(mark)
  const times = (text) => typedSince().split(text).length - 1
  await send('hold')
  await isStatus('working')
  await queueUp('waits its turn')
  await isWaiting(['waits its turn'])
  await other(2, 'steered in')
  await until(() => times('steered in') === 1, 'the steered one, typed at once')
  await sleep(1000)
  assert.equal(await status(), 'working', 'the turn goes on')
  assert.equal(times('waits its turn'), 0, 'what waits is not typed')
  await isWaiting(['waits its turn'])

  await begin('send now: the turn is ended, this one is typed first, then the one that waits')
  await other(3, 'goes at once')
  await until(() => times('waits its turn') === 1, 'the waiting one, after the other', 60_000)
  assert.ok(typedSince().indexOf('goes at once') < typedSince().indexOf('waits its turn'), 'Send now goes first')
  await isStatus('idle', 40_000)
  await until(() => page.js(`!document.querySelector('[aria-label=Queue]')`), 'the queue to be gone')
  assert.deepEqual(['steered in', 'goes at once', 'waits its turn'].map(times), [1, 1, 1], 'each once')

  await begin('send now at a permission form: nothing is typed, and it is first in the queue')
  await send('ask permission')
  await isStatus('blocked')
  await screenHas('Do you want to proceed?')
  await queueUp('came before')
  await isWaiting(['came before'])
  mark = stack.read('input').length
  await other(3, 'jumps the line')
  await isWaiting(['jumps the line', 'came before'])
  await sleep(1500)
  assert.equal(typedSince(), '', 'nothing is typed and no key pressed at a permission form')
  await page.click('[aria-label="Send Enter key"]')
  await until(() => times('came before') === 1, 'both, after the answer', 60_000)
  assert.ok(typedSince().indexOf('jumps the line') < typedSince().indexOf('came before'), 'in the order of the queue')
  assert.equal(times('jumps the line'), 1, 'once')
  await isStatus('idle', 40_000)
  await until(() => page.js(`!document.querySelector('[aria-label=Queue]')`), 'the queue to be gone')

  await begin('8-10: stop, continue the same conversation')
  await stop()
  await see('Start the bot to send messages.')
  await page.click('=Continue')
  await isStatus('idle')
  const starts = stack.read('argv').trim().split('\n')
  const id = /--session-id (\S+)/.exec(starts[0])[1]
  assert.ok(starts.at(-1).includes(`--resume ${id}`), `resumed: ${starts.at(-1)}`)

  await begin('4b: pick an earlier session, running and stopped')
  // The list names a session by the first thing said in it.
  const older = 'Reply with the word PONG only.'
  const newer = 'a second conversation'
  const pickerHas = (name) => `[...document.querySelectorAll('button[title]')].find((b) => b.textContent.includes(${JSON.stringify(name)}))`
  const pick = async (name) => {
    await until(() => page.js(`!!(${pickerHas(name)})`), `the session ${name}`)
    await page.js(`${pickerHas(name)}.click()`)
  }
  const lastStart = () => stack.read('argv').trim().split('\n').at(-1)
  await stop()
  await page.click('=Start')
  await isStatus('idle')
  const second = /--session-id (\S+)/.exec(lastStart())[1]
  await send(newer)
  await page.click('=transcript')
  await transcriptHas(`got: ${newer}`)
  await page.click('[aria-label=Sessions]')
  await pick(older)
  await confirm()
  await until(() => lastStart().includes(`--resume ${id}`), 'a start on the older session', 40_000)
  await isStatus('idle')
  await transcriptHas('got: after Shift+Tab')
  assert.equal(await page.js(`${textOf('[data-testid=transcript]')}.includes(${JSON.stringify(newer)})`), false, 'only the picked session')
  assert.equal(await page.js(`document.querySelector('[data-testid=session-id]').textContent`), id)
  // Stopped, there is nothing to lose: no question, on a phone too.
  await stop()
  await page.size(390, 844)
  await sleep(500)
  await page.click('[aria-label=Sessions]')
  if (shots) await page.shot(`${shots}/picker.png`)
  await pick(newer)
  assert.equal(await page.js(`!!document.querySelector('[role=alertdialog]')`), false, 'asked about a stopped bot')
  await until(() => lastStart().includes(`--resume ${second}`), 'a start on the newer session', 40_000)
  await isStatus('idle')
  await transcriptHas(`got: ${newer}`)
  await page.size(1280, 800)
  await sleep(500)
  await page.click('[aria-label=Sessions]')
  await page.click('=terminal')

  await begin('a burst of turns, more than one window: none is lost')
  await page.click('=transcript')
  await send('burst')
  await transcriptHas('burst over')
  const numbers = (kind) => page.js(`(${textOf('[data-testid=transcript]')}.match(/old ${kind} \\d+\\./g) ?? []).map((t) => parseInt(t.split(' ')[2]))`)
  const all = Array.from({ length: 92 }, (_, i) => i + 1)
  await until(async () => (await numbers('question')).length === 92, 'every question')
  assert.deepEqual(await numbers('question'), all)
  assert.deepEqual(await numbers('reply'), all)
  if (shots) await page.shot(`${shots}/burst.png`)
  await page.click('=terminal')

  await begin('11: zuisd restarts')
  await countReads()
  await stack.stopDaemon()
  await see('zuisd cannot be reached', 30_000).catch(() => console.log('  (the page does not say that zuisd is down)'))
  const down = await reads()
  await until(async () => (await reads()) >= down + 2, 'polling while the socket is down', 10_000)
  await stack.startDaemon()
  await isStatus('idle')
  // Connected again within the longest wait, the page stops polling.
  await sleep(7000)
  const back = await reads()
  await sleep(3000)
  assert.equal(await reads(), back, 'no reads once the socket is back')
  await send('after the restart')

  await begin('12: the agent exits')
  await send('/exit')
  await isStatus('stopped')
  await isReason('not_running')
  await see('Start the bot to send messages.')
  assert.equal(await page.js(`!!document.querySelector('[aria-label="Keys"]') || !!document.querySelector('textarea[aria-label=Message]')`), false)
  await page.click('=Continue')
  await isStatus('idle')

  await begin('13: Herdr restarts')
  const typed = stack.read('input').length
  stack.stopHerdr()
  await isStatus('stopped', 40_000)
  await isReason('missing')
  stack.startHerdr()
  // The restored pane holds a plain shell.
  await until(async () => (await page.js(`document.querySelector('header [data-status]').title`)) === 'not_running', 'reason not_running', 40_000)
  assert.equal(stack.read('input').length, typed, 'nothing was typed')
  await page.click('=Continue')
  await isStatus('idle', 40_000)

  await begin('14: a second bot, and one never started')
  await addBot('claude-2', 'stand-in')
  await trust()
  await send('hello')
  await stop()
  await page.click('=Continue')
  await isStatus('idle')
  await addBot('claude-3', 'broken')
  await see('Starting…')
  await see('the agent exited while starting', 60_000)
  await isStatus('created')
  assert.equal(await page.js(`[...document.querySelectorAll('button')].find((b) => b.textContent === 'Continue').disabled`), true)

  await begin('4c: a team with two bots, and a write made from an old one')
  const teams = () => page.js(`fetch('/v1/teams').then((r) => r.json())`)
  const members = async () => (await teams()).teams.map((t) => [t.name, t.members])
  const dialog = () => page.js(`document.querySelector('[role=alertdialog]')?.innerText ?? ''`)
  const manage = async () => {
    await page.click('[aria-label="List options"]')
    await page.click('=Manage teams…')
    await until(async () => (await dialog()).includes('Manage teams'), 'the dialog')
  }
  const tick = (label) => page.click(`[aria-label="${label}"]`)
  await manage()
  await page.click('=+ New team')
  await page.click('[aria-label="Team name"]')
  await page.type('Builders')
  await tick('claude-1 in Builders')
  await tick('claude-2 in Builders')
  await page.click('=Save')
  await until(async () => !(await dialog()), 'the dialog to close')
  assert.deepEqual(await members(), [['Builders', ['claude-1', 'claude-2']]])
  const header = () => page.js(`[...document.querySelectorAll('button[aria-expanded]')].find((b) => b.textContent.includes('Builders'))?.textContent`)
  await until(async () => (await header()) === 'Builders2', 'the group in the list')

  // Changed elsewhere while the dialog is open.
  await manage()
  const now = await teams()
  const elsewhere = { ...now, teams: [...now.teams, { id: 'other', name: 'Elsewhere', members: [] }] }
  // A write from a page needs the CSRF value of its session.
  const csrf = await page.js(`fetch('/v1/auth/session').then((r) => r.json()).then((j) => j.csrf)`)
  assert.equal(
    await page.js(`fetch('/v1/teams', { method: 'PUT', headers: { 'Content-Type': 'application/json', 'X-Zuis-CSRF': ${JSON.stringify(csrf)} }, body: ${JSON.stringify(JSON.stringify(elsewhere))} }).then((r) => r.status)`),
    200,
  )
  assert.equal((await teams()).rev, now.rev + 1, 'the other write landed')
  await tick('claude-2 in Builders')
  await page.click('=Save')
  await until(async () => (await dialog()).includes('Someone changed the teams'), 'the message')
  await until(async () => (await dialog()).includes('Elsewhere'), 'the newer teams')
  if (shots) await page.shot(`${shots}/teams-stale.png`)
  assert.deepEqual(await members(), [['Builders', ['claude-1', 'claude-2']], ['Elsewhere', []]], 'nothing was written over')
  await page.click('[aria-label=Close]')
  await until(async () => !(await dialog()), 'the dialog to close')

  await begin('16: remove, the home stays')
  await page.click('a[href="/bots/claude-1"]')
  await isStatus('idle')
  await menu('Remove…')
  await confirm()
  await until(() => page.js(`location.pathname === '/bots' && !document.querySelector('a[href="/bots/claude-1"]')`), 'the bot to go')
  assert.ok(existsSync(path.join(stack.bots, 'claude-1/CLAUDE.md')), 'the home was kept')
  assert.deepEqual(await members(), [['Builders', ['claude-2']], ['Elsewhere', []]], 'it left its team')
  await until(async () => (await header()) === 'Builders1', 'the group without it')
  if (shots) await page.shot(`${shots}/teams.png`)

  await begin('grok: add a bot, which asks to trust its folder')
  await page.goto(`${stack.url}/settings`)
  await addProfile('stand-in-grok', stack.grok, 'grok')
  await page.goto(`${stack.url}/bots`)
  await addBot('grok-1', 'stand-in-grok')
  await isStatus('blocked')
  await screenHas('Do you trust the contents of this directory?')
  const row = () => page.js(`document.querySelector('a[href="/bots/grok-1"]').innerText`)
  // The profile and the runtime are under the name only when asked for, in the list options.
  assert.doesNotMatch(await row(), /stand-in-grok|local/)
  for (const item of ['Show profile', 'Show runtime']) {
    await page.click('[aria-label="List options"]')
    await page.click(`=${item}`)
    await page.press('Escape', { keyCode: 27 })
  }
  assert.match(await row(), /stand-in-grok\s*·\s*local[\s\S]*blocked/)
  // Nothing is saved yet: that is no error.
  await page.click('=transcript')
  await see('Nothing here yet.')
  await page.click('[aria-label=Sessions]')
  await see('No sessions yet.')
  await page.click('[aria-label=Sessions]')
  await page.click('=terminal')
  if (shots) await page.shot(`${shots}/grok-trust.png`)
  if (await page.js(`!document.querySelector('[aria-label="Send Enter key"]')`)) await page.click('[aria-label="Toggle keyboard capture"]')
  await page.click('[aria-label="Send Enter key"]')
  await isStatus('idle')

  await begin('grok: send, working, and the transcript')
  const argv = () => stack.read('grok-argv').trim().split('\n')
  const first = argv()[0].replace('-s ', '')
  const say = async (text) => {
    await page.click('textarea[aria-label=Message]')
    await page.type(text)
    await page.click('[data-testid=send]')
    // zuisd answers a `/new` only once it knows the new conversation.
    await until(() => page.js(`document.querySelector('textarea[aria-label=Message]')?.value !== ${JSON.stringify(text)}`), 'the box to clear')
  }
  await page.click('=transcript')
  await say('work')
  await isStatus('working')
  await isStatus('idle', 20_000)
  await transcriptHas('heard: work')

  await begin('grok: Interrupt ends a long turn')
  await say('long work')
  await isStatus('working')
  await page.click('[aria-label="Stop this turn"]')
  await isStatus('idle', 15_000)
  assert.ok(stack.read('grok-input').includes('\x03'), 'Ctrl+C at the pane')

  await begin('grok: a permission card blocks it')
  await say('ask permission')
  await isStatus('blocked')
  await screenHas('(●) Yes, proceed')
  await page.click('[aria-label="Send Enter key"]')
  await isStatus('idle')

  await begin('grok: Ctrl+Z is typed, with no notice')
  await page.click('=terminal')
  await page.click('[aria-label="Toggle keyboard capture"]')
  await page.click('[data-testid=terminal] .xterm-screen')
  await see('Capturing…')
  await page.press('z', { ctrl: true })
  await until(() => stack.read('grok-input').includes('\x1a'), 'Ctrl+Z at the pane')
  await sleep(500)
  assert.equal(await bodyHas('would suspend'), false)
  await page.press('Enter', { keyCode: 13, text: '\r' })
  await page.click('[aria-label="Toggle keyboard capture"]')
  await isStatus('idle')

  await begin('grok: another conversation, and back to the first')
  await page.click('=transcript')
  await say('/new')
  await until(async () => !(await page.js(textOf('[data-testid=transcript]'))).includes('heard: work'), 'an empty conversation')
  await isStatus('idle', 20_000)
  // A message this close behind `/new` waits in the queue, and goes by itself.
  await say('second talk')
  await isStatus('working')
  await isStatus('idle', 20_000)
  await transcriptHas('heard: second talk')
  await page.click('[aria-label=Sessions]')
  const rows = () => page.js(`[...document.querySelectorAll('button[title]')].filter((b) => /^[0-9a-f-]{36}$/.test(b.title)).map((b) => b.innerText)`)
  await until(async () => (await rows()).length === 2, 'both conversations')
  if (shots) await page.shot(`${shots}/grok-transcript-1280.png`)
  await page.js(`document.querySelector('button[title="${first}"]').click()`)
  await confirm()
  await until(() => argv().at(-1) === `-r ${first}`, 'the first conversation resumed', 60_000)
  await isStatus('idle', 40_000)
  await transcriptHas('heard: work')
  await page.click('[aria-label=Sessions]')
  assert.ok(stack.read('grok-input').includes('/quit'), 'asked to leave')

  await begin('grok: details, and a phone')
  await menu('Details')
  await see('stand-in-grok · Grok')
  if (shots) await page.shot(`${shots}/grok-details-1280.png`)
  // Escape closes what the menu opened, and the focus goes back to its button.
  const inDialog = () => page.js(`!!document.activeElement.closest('[role=dialog]')`)
  await until(inDialog, 'the focus in the dialog')
  await page.press('Escape', { keyCode: 27 })
  await until(() => page.js(`!document.querySelector('[role=dialog]')`), 'Escape to close the details')
  await until(() => page.js(`document.activeElement.getAttribute('aria-label') === 'Bot menu'`), 'the focus back on the menu')
  await page.click('=terminal')
  if (shots) await page.shot(`${shots}/grok-terminal-1280.png`)
  await page.size(390, 844, true)
  await sleep(1500)
  await isStatus('idle')
  await screenHas('minimal · /help')
  if (shots) await page.shot(`${shots}/grok-terminal-390.png`)
  await page.click('=transcript')
  await transcriptHas('heard: work')
  if (shots) await page.shot(`${shots}/grok-transcript-390.png`)
  await menu('Details')
  if (shots) await page.shot(`${shots}/grok-details-390.png`)
  await page.click('[aria-label=Close]')
  await page.size(1280, 800)

  await begin('grok: a store that cannot be read says so')
  await say('spoil')
  await see('unsupported Grok session format', 20_000)
  assert.equal(await bodyHas('Nothing here yet.'), false)
  if (shots) await page.shot(`${shots}/grok-unreadable.png`)

  await begin('Settings: auto trust on')
  await page.goto(`${stack.url}/settings`)
  const autoTrust = () => page.js(`document.querySelector('[role=switch]').getAttribute('aria-checked')`)
  await until(() => page.js(`document.querySelector('[role=switch]:not([disabled])') !== null`), 'the switch')
  assert.equal(await autoTrust(), 'false', 'off by default')
  await page.click('[role=switch]')
  await see('now use it after their next start')
  assert.equal(await autoTrust(), 'true')
  if (shots) await page.shot(`${shots}/settings-trust-on.png`)

  await begin('Settings: edit a profile, and its permission mode stays')
  // The page has no field for the mode, so the profile is made through the API.
  await page.js(`fetch('/v1/auth/session').then((r) => r.json()).then((s) => fetch('/v1/profiles', {
    method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Zuis-CSRF': s.csrf },
    body: JSON.stringify({ name: 'planner', kind: 'claude-code', command: ${JSON.stringify(stack.standIn)}, permission_mode: 'plan' }),
  }))`)
  await page.goto(`${stack.url}/settings`)
  await see('planner')
  const planner = () => page.js(`fetch('/v1/profiles').then((r) => r.json()).then((l) => l.items.find((p) => p.name === 'planner'))`)
  await page.js(`[...document.querySelectorAll('main li')].find((li) => li.querySelector('b').textContent === 'planner').querySelector('button').click()`)
  await see('Permission mode: plan')
  await page.click('[role=dialog] input:not([type=radio])')
  await page.type('Plans first')
  await page.click('=Save profile')
  await see('Saved planner. No bot uses it yet.')
  const edited = await planner()
  assert.deepEqual([edited.description, edited.permission_mode], ['Plans first', 'plan'])

  await begin('Settings: duplicate it, and start a bot of the copy with its command')
  await page.click('[aria-label="More for planner"]')
  await page.click('[role=menu] [role=menuitem]')
  await see('Copied from planner. zuis does not show it.')
  await page.click('=Create profile')
  await until(() => page.js(`!document.querySelector('[role=dialog]')`), 'the dialog to close')
  await see('planner-copy')
  await page.goto(`${stack.url}/bots`)
  await addBot('planned-1', 'planner-copy')
  await isStatus('blocked')
  await screenHas('❯ No, exit')
  const claudeFile = path.join(stack.base, 'h/.claude.json')
  const trusted = () => JSON.parse(readFileSync(claudeFile, 'utf8')).projects[path.join(stack.bots, 'planned-1')]
  assert.deepEqual(trusted(), { hasTrustDialogAccepted: true }, 'zuisd recorded the trust before the start')

  await begin('Settings: auto trust off, and what was given stays')
  await page.goto(`${stack.url}/settings`)
  await until(async () => (await autoTrust()) === 'true', 'the switch as it was left')
  await page.click('[role=switch]')
  await see('Folders that are trusted stay trusted.')
  assert.equal(await autoTrust(), 'false')
  assert.deepEqual(trusted(), { hasTrustDialogAccepted: true })

  // While zuisd is down the browser itself reports each request that fails.
  const errors = page.errors.filter((e) => !String(e).includes('Failed to load resource'))
  assert.deepEqual(errors, [], 'no errors in the page')
  await sleep(100)
  console.log('OK')
} catch (error) {
  console.error(`FAILED at: ${step}\n${error.stack}`)
  if (page) {
    console.error(await page.js(`location.pathname + '\\n' + document.body.innerText.slice(0, 1500)`).catch(() => ''))
    console.error('page errors:', page.errors)
    if (shots) await page.shot(`${shots}/failed.png`).catch(() => {})
  }
  console.error(stack.log.join('').slice(-1500))
  process.exitCode = 1
} finally {
  await page?.close()
  await stack.close()
}
