// Headless Chromium over the DevTools protocol, with real clicks and typing.
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import { onSignal, ownChild } from './cleanup.mjs'

export const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms))

export async function until(probe, what, timeout = 20_000) {
  const end = Date.now() + timeout
  let last
  for (;;) {
    last = await probe()
    if (last) return last
    if (Date.now() > end) throw new Error(`timed out waiting for ${what} (last: ${JSON.stringify(last)})`)
    await sleep(150)
  }
}

function findChromium() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM
  const cache = path.join(homedir(), '.cache/ms-playwright')
  const names = ['chrome-headless-shell', 'headless_shell', 'chrome']
  const walk = (dir, depth) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const at = path.join(dir, entry.name)
      if (entry.isDirectory() && depth < 3) {
        const found = walk(at, depth + 1)
        if (found) return found
      } else if (entry.isFile() && names.includes(entry.name) && statSync(at).mode & 0o111) return at
    }
  }
  const found = existsSync(cache) ? walk(cache, 0) : undefined
  if (!found) throw new Error('Chromium is needed: set CHROMIUM to its path')
  return found
}

export async function openBrowser(profile) {
  // Chromium leaves an empty folder in its TMPDIR at every run. Inside the
  // profile folder it goes when that does.
  mkdirSync(profile, { recursive: true })
  const proc = spawn(findChromium(), ['--headless', '--no-sandbox', '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank'], {
    env: { ...process.env, TMPDIR: profile },
  })
  // Before its profile folder goes, which is often inside a test's own folder.
  const forget = onSignal(() => proc.kill('SIGKILL'))
  proc.on('exit', forget)
  // A killed run leaves the browser running: the next one stops it.
  const folder = path.dirname(profile)
  if (existsSync(path.join(folder, 'owner'))) ownChild(folder, proc.pid)
  let seen = ''
  const endpoint = await new Promise((ok, fail) => {
    proc.stderr.on('data', (d) => {
      seen += d
      const m = /ws:\/\/\S+/.exec(seen)
      if (m) ok(m[0])
    })
    proc.on('exit', () => fail(new Error(`Chromium left: ${seen.slice(-500)}`)))
  })
  // The address is printed before the first tab is sure to be listed.
  const list = `http://127.0.0.1:${new URL(endpoint).port}/json`
  const tab = await until(
    async () => (await (await fetch(list)).json()).find((t) => t.type === 'page')?.webSocketDebuggerUrl,
    'Chromium to have a tab',
    10_000,
  ).catch((error) => {
    proc.kill()
    throw error
  })
  const ws = new WebSocket(tab)
  await new Promise((ok) => (ws.onopen = ok))

  let id = 0
  const waiting = new Map()
  const errors = []
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data)
    if (m.id) waiting.get(m.id)?.(m)
    if (m.method === 'Runtime.exceptionThrown') errors.push(m.params.exceptionDetails.exception?.description?.slice(0, 300))
    if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') errors.push(String(m.params.args[0]?.value).slice(0, 300))
  }
  const send = async (method, params = {}) => {
    const answer = await new Promise((ok) => {
      waiting.set(++id, ok)
      ws.send(JSON.stringify({ id, method, params }))
    })
    if (answer.error) throw new Error(`${method}: ${answer.error.message}`)
    return answer.result
  }
  await send('Runtime.enable')
  await send('Page.enable')

  const js = async (expression) => {
    const answer = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })
    if (answer.exceptionDetails) throw new Error(answer.exceptionDetails.exception?.description ?? 'script failed')
    return answer.result.value
  }

  const page = {
    errors,
    js,
    size: (width, height, mobile = false) =>
      send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile }),
    lessMotion: (on) =>
      send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: on ? 'reduce' : 'no-preference' }] }),
    goto: async (url) => {
      await send('Page.navigate', { url })
      await until(() => js(`document.readyState === 'complete' && !!document.querySelector('#root > *')`).catch(() => false), url)
    },
    /** `=text` picks the button, link or menu item with that text; else a selector. */
    async click(what) {
      const find = `(() => {
        const w = ${JSON.stringify(what)}
        const el = w.startsWith('=')
          ? [...document.querySelectorAll('button,a,[role^=menuitem]')].find((e) => e.textContent.trim() === w.slice(1))
          : document.querySelector(w)
        if (!el || el.disabled) return null
        el.scrollIntoView({ block: 'nearest' })
        const r = el.getBoundingClientRect()
        const at = [r.x + r.width / 2, r.y + r.height / 2]
        // Not while something lies over it.
        return el.contains(document.elementFromPoint(...at)) ? at : null
      })()`
      const [x, y] = await until(() => js(find), `something to click: ${what}`)
      for (const type of ['mousePressed', 'mouseReleased']) {
        await send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 })
      }
      await sleep(100)
    },
    /** One key press, as a keyboard gives it. */
    async press(key, { keyCode = key.toUpperCase().charCodeAt(0), text = key.length === 1 ? key : undefined, ctrl = false, alt = false, shift = false } = {}) {
      const event = { key, windowsVirtualKeyCode: keyCode, modifiers: (alt ? 1 : 0) | (ctrl ? 2 : 0) | (shift ? 8 : 0) }
      const types = text && !ctrl && !alt
      await send('Input.dispatchKeyEvent', { type: types ? 'keyDown' : 'rawKeyDown', ...event, ...(types ? { text } : {}) })
      await send('Input.dispatchKeyEvent', { type: 'keyUp', ...event })
    },
    /** A mouse wheel or a trackpad over a point; up is negative. */
    wheel: (x, y, deltaY) => send('Input.dispatchMouseEvent', { type: 'mouseWheel', x, y, deltaX: 0, deltaY }),
    /** One finger moving down (`dy` > 0) or up from a point. */
    async swipe(x, y, dy) {
      await send('Emulation.setTouchEmulationEnabled', { enabled: true })
      await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] })
      for (let i = 1; i <= 12; i++) await send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y + (dy * i) / 12 }] })
      await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
      await send('Emulation.setTouchEmulationEnabled', { enabled: false })
    },
    /** Types into what has the focus. */
    type: (text) => send('Input.insertText', { text }),
    /** The left button held from one point to another. */
    async drag([x, y], [toX, toY]) {
      const mouse = (type, x, y, buttons) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: 1 })
      await mouse('mouseMoved', x, y, 0)
      await mouse('mousePressed', x, y, 1)
      for (let i = 1; i <= 10; i++) await mouse('mouseMoved', x + ((toX - x) * i) / 10, y + ((toY - y) * i) / 10, 1)
      await mouse('mouseReleased', toX, toY, 0)
      await sleep(100)
    },
    choose: (selector, value) =>
      js(`(() => {
        const el = document.querySelector(${JSON.stringify(selector)})
        Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(el, ${JSON.stringify(value)})
        el.dispatchEvent(new Event('change', { bubbles: true }))
      })()`),
    shot: async (file) => writeFileSync(file, Buffer.from((await send('Page.captureScreenshot')).data, 'base64')),
    async close() {
      const left = new Promise((ok) => proc.on('exit', ok))
      proc.kill()
      await left
    },
  }
  return page
}
