// Pictures of the account menu and the logs page, from the mock build, at a phone and a desktop width.
// `node e2e/logs-shots.mjs <out dir>`; it builds the page with the mock into a folder of its own.
import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, existsSync, statSync } from 'node:fs'
import { createServer } from 'node:http'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { openBrowser, sleep, until } from './browser.mjs'

const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const out = path.resolve(process.argv[2] ?? 'shots')
mkdirSync(out, { recursive: true })
const dist = mkdtempSync(path.join(process.env.SHOTS_TMP ?? tmpdir(), 'zuis-mock-'))
execFileSync('pnpm', ['exec', 'vite', 'build', '--outDir', dist, '--emptyOutDir'], { cwd: web, env: { ...process.env, VITE_API: 'mock' }, stdio: 'inherit' })

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.json': 'application/json' }
const server = createServer((req, res) => {
  const url = new URL(req.url, 'http://x')
  let file = path.join(dist, url.pathname)
  if (!existsSync(file) || !statSync(file).isFile()) file = path.join(dist, 'index.html')
  res.writeHead(200, { 'Content-Type': TYPES[path.extname(file)] ?? 'application/octet-stream' })
  res.end(readFileSync(file))
})
await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
const base = `http://127.0.0.1:${server.address().port}`

const profile = mkdtempSync(path.join(process.env.SHOTS_TMP ?? tmpdir(), 'zuis-shots-'))
const page = await openBrowser(profile)
const failures = []
const check = (ok, what) => {
  if (!ok) failures.push(what)
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`)
}
const text = (sel) => page.js(`document.querySelector(${JSON.stringify(sel)})?.innerText ?? null`)
const count = (sel) => page.js(`document.querySelectorAll(${JSON.stringify(sel)}).length`)
const size = (sel) => page.js(`(() => { const r = document.querySelector(${JSON.stringify(sel)})?.getBoundingClientRect(); return r && [Math.round(r.width), Math.round(r.height)] })()`)
const scroll0 = (top) => page.js(`(() => { const el = document.querySelector('[data-testid=log-scroll]'); el.scrollTop = ${top}; el.dispatchEvent(new Event('scroll')) })()`)

/** A path of the page, as a click on a link would take it: the state of the mock stays. */
const go = async (to) => {
  await page.js(`history.pushState({}, '', ${JSON.stringify(to)}); dispatchEvent(new PopStateEvent('popstate'))`)
  await sleep(250)
}
const rowAt = (id) => page.js(`(() => { const el = document.querySelector('[data-id="${id}"]'); el?.scrollIntoView({ block: 'center' }); return !!el })()`)
const logsReady = () => until(() => page.js(`!!document.querySelector('[data-testid=log-list]')`), 'the log list')

async function states(tag, width) {
  const shot = (name) => page.shot(`${out}/${tag}-${name}.png`)
  const stamps = await page.js(`[...document.querySelectorAll('[data-id]')].slice(0, 6).map((e) => Number(e.dataset.id))`)
  check(stamps.every((v, i) => i === 0 || v < stamps[i - 1]), `${tag}: newest first (${stamps.join(',')})`)
  check((await count('[data-testid=fold]')) > 0, `${tag}: bot-to-bot runs are folded`)
  await shot('logs')
  // A row opened (24 hours, seconds, zone), and one that is uncertain.
  await page.click('[role=button][data-id]')
  await shot('logs-open-row')
  check(/\d\d:\d\d:\d\d/.test(await text('[role=button][aria-expanded=true]')) && !/\b[AP]M\b/.test(await text('[role=button][aria-expanded=true]')), `${tag}: the opened row has the time of 24 hours`)
  await page.click('[role=button][data-id]')
  await rowAt(120)
  await page.click('[data-id="120"]')
  await shot('logs-uncertain-open')
  await page.click('[data-id="120"]')
  // Long text, not opened.
  await rowAt(119)
  await shot('logs-long-text')
  // A run opened.
  await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop = 0`)
  await page.click('[data-testid=fold][aria-expanded=false]')
  await shot('logs-fold-open')
  await page.click('[data-testid=fold][aria-expanded=true]')
  // Fold off, and on again.
  await page.js(`[...document.querySelectorAll('[role=switch]')].find((e) => e.textContent.includes('Fold')).click()`)
  await sleep(200)
  check((await count('[data-testid=fold]')) === 0, `${tag}: fold off shows every message`)
  await shot('logs-fold-off')
  await page.js(`[...document.querySelectorAll('[role=switch]')].find((e) => e.textContent.includes('Fold')).click()`)
  // Bot messages only.
  await page.js(`[...document.querySelectorAll('[role=switch]')].find((e) => e.textContent.includes('Bot messages')).click()`)
  await sleep(300)
  check((await page.js(`location.search`)).includes('sender=person%2Cbot'), `${tag}: Bot messages only is in the address`)
  await shot('logs-bot-only')
  await page.js(`[...document.querySelectorAll('[role=switch]')].find((e) => e.textContent.includes('Bot messages')).click()`)
  // The filter panel, with no filter: all three senders pressed.
  await page.click('[data-filter-button]')
  await shot('logs-filter')
  await page.press('Escape', { keyCode: 27 })
  await sleep(200)
  check((await count('[role=dialog][aria-label=Filters]')) === 0, `${tag}: Escape closes the filter`)
  // "N failed", From bot.
  await page.js(`[...document.querySelectorAll('button')].find((b) => /^\\d+ failed$/.test(b.textContent.trim())).click()`)
  await sleep(300)
  check((await page.js(`location.search`)).includes('state=failed'), `${tag}: N failed sets the state`)
  await shot('logs-failed-filter')
  await go('/logs?from_bot=writer')
  await logsReady()
  await shot('logs-from-bot')
  await go('/logs?bot=planner&q=zzzz')
  await until(() => page.js(`document.body.innerText.includes('No messages match')`), 'no match')
  await shot('logs-no-match')
  // The page of a bot has a Logs button that goes to the logs of that bot.
  await go('/bots/docs-bot')
  await until(() => page.js(`!!document.querySelector('a[href="/logs?bot=docs-bot"]')`), 'the Logs button')
  await shot('bot-page-logs-button')
  await page.click('a[href="/logs?bot=docs-bot"]')
  await logsReady()
  check((await page.js(`location.search`)) === '?bot=docs-bot', `${tag}: the button opens the logs of that bot`)
  await shot('logs-from-bot-page')
  // First load, and older rows loading (the mock holds its answer).
  await go('/bots')
  let release = await page.js(`(window.__release = __zuisMock.holdLogs(), 1)`)
  await go('/logs')
  await until(() => page.js(`!!document.querySelector('[role=status][aria-label="Loading messages"]')`), 'the skeleton')
  await shot('logs-first-load')
  await page.js(`__release()`)
  await logsReady()
  // The footer of the first page, then older rows loading.
  await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop = 1e6`)
  await sleep(300)
  await shot('logs-showing-the-last')
  await page.js(`window.__release = __zuisMock.holdLogs()`)
  await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop = 1e6 - 1; document.querySelector('[data-testid=log-scroll]').dispatchEvent(new Event('scroll'))`)
  await sleep(400)
  await until(() => page.js(`document.body.innerText.includes('Loading older messages')`), 'loading older')
  await shot('logs-loading-older')
  await page.js(`__release()`)
  await until(() => page.js(`!document.body.innerText.includes('Loading older messages')`), 'older loaded')
  // The end of the log.
  for (let i = 0; i < 4; i++) {
    await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop = 1e6`)
    await sleep(400)
  }
  check(await page.js(`document.body.innerText.includes('start of the log')`), `${tag}: the end of the log says so`)
  await shot('logs-end')
  await go('/bots')
  await go('/logs')
  await logsReady()
  // New rows while the reader is down the list: the screen does not move.
  await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop = 600`)
  const before = await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop`)
  await page.js(`__zuisMock.addLog({ bot: 'planner', text: 'a message that came in while reading' })`)
  await until(() => page.js(`[...document.querySelectorAll('button')].some((b) => /new message/.test(b.textContent))`), 'the new messages button', 15_000)
  check((await page.js(`document.querySelector('[data-testid=log-scroll]').scrollTop`)) === before, `${tag}: the screen did not move`)
  await shot('logs-new-messages')
  await page.click('=1 new message')
  await sleep(300)
  check((await text('[data-testid=log-list]')).includes('a message that came in while reading'), `${tag}: the new row came in`)
  // A poll that fails, with the rows still there; then the log is reset.
  await page.js(`__zuisMock.failLogs(502)`)
  await until(() => page.js(`document.body.innerText.includes("Can't reach zuisd")`), 'the poll notice', 15_000)
  check((await count('[role=button][data-id]')) > 0, `${tag}: the rows stay while a poll fails`)
  await shot('logs-poll-failed')
  await page.js(`__zuisMock.failLogs(null)`)
  await until(() => page.js(`!document.body.innerText.includes("Can't reach zuisd")`), 'the poll notice to go', 15_000)
  await page.js(`__zuisMock.resetLogs([])`)
  await until(() => page.js(`document.body.innerText.includes('was reset')`), 'the reset notice', 15_000)
  await shot('logs-reset')
  // The first read fails.
  await go('/bots')
  await page.js(`__zuisMock.failLogs(502)`)
  await go('/logs')
  await until(() => page.js(`document.body.innerText.includes('Could not load messages')`), 'the load failure')
  await shot('logs-load-failed')
  await page.js(`__zuisMock.failLogs(null)`)
  // An empty log.
  await page.click('=Retry')
  await until(() => page.js(`document.body.innerText.includes('No messages yet')`), 'the empty log')
  await shot('logs-empty')
}

try {
  for (const [name, width, height, mobile] of [['desktop', 1280, 800, false], ['phone', 390, 800, true]]) {
    await page.size(width, height, mobile)
    for (const theme of ['dark', 'light']) {
      const tag = `${name}-${theme}`
      // The theme is read when the page starts: it is kept first.
      await page.goto(`${base}/bots`)
      await page.js(`localStorage.setItem('zuis-theme', '${theme}')`)
      for (const as of ['sso', 'password', 'off']) {
        await page.goto(`${base}/bots?as=${as}`)
        await page.click('[aria-label^="Account menu"]')
        await until(() => page.js(`!!document.querySelector('[role=menu]')`), 'the menu')
        await page.shot(`${out}/${tag}-menu-${as}.png`)
        const menu = await text('[role=menu]')
        check(!/Signed in|Auth is off/i.test(menu), `${tag} ${as}: no "Signed in" line`)
        check(menu.trim().split('\n').at(-1).startsWith('zuis '), `${tag} ${as}: the version is last in the menu`)
        if (theme === 'dark') {
          const [w] = await size('[role=menu]')
          check(width < 768 ? w === width - 16 : w === 256, `${tag} ${as}: menu width ${w}`)
          const [, rowHeight] = await size('[role=menuitem]')
          check(width < 768 ? rowHeight === 44 : rowHeight === 34, `${tag} ${as}: row height ${rowHeight}`)
        }
        await page.press('Escape', { keyCode: 27 })
      }
      // The logs, from the menu.
      await page.goto(`${base}/bots?as=sso`)
      await page.click('[aria-label^="Account menu"]')
      await until(() => page.js(`!!document.querySelector('[role=menu]')`), 'the menu')
      await page.click('[role=menu] a[href="/logs"]')
      await until(() => page.js(`!!document.querySelector('[data-testid=log-list]')`), 'the log list')
      check((await text('header')).includes('/ Logs'), `${tag}: "/ Logs" next to the logo`)
      check(!(await text('header')).match(/\d\.\d\.\d/), `${tag}: no version in the bar`)
      await page.shot(`${out}/${tag}-logs.png`)
      if (theme === 'dark') await states(tag, width)
    }
  }
  check(page.errors.length === 0, `no error in the console (${page.errors.join(' | ')})`)
} finally {
  await page.close()
  server.close()
}
if (failures.length) {
  console.error(`${failures.length} failed`)
  process.exit(1)
}
console.log(`pictures in ${out}`)
