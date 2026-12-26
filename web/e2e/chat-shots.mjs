// Pictures of the chat with messages from bots, from the mock build, at a phone and a desktop width, dark and light.
// `node e2e/chat-shots.mjs <out dir>`; it builds the page with the mock into a folder of its own.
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

const page = await openBrowser(mkdtempSync(path.join(process.env.SHOTS_TMP ?? tmpdir(), 'zuis-shots-')))
const failures = []
const check = (ok, what) => {
  if (!ok) failures.push(what)
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}`)
}

try {
  for (const [name, width, height, mobile] of [['desktop', 1280, 900, false], ['phone', 390, 900, true]]) {
    await page.size(width, height, mobile)
    for (const theme of ['dark', 'light']) {
      const tag = `${name}-${theme}`
      await page.goto(`${base}/bots`)
      await page.js(`localStorage.setItem('zuis-theme', '${theme}')`)
      await page.goto(`${base}/bots/docs-bot`)
      await until(() => page.js(`document.querySelectorAll('[aria-label^="Message from bot"]').length >= 4`), 'the bot messages')
      await sleep(400)
      const q = (js) => page.js(js)
      check((await q(`document.querySelectorAll('[aria-label="Message from bot planner"]').length`)) === 2, `${tag}: two bubbles from planner`)
      check((await q(`document.querySelectorAll('[aria-label="Message from bot planner"] a[title="Open planner"]').length`)) === 1, `${tag}: one header for the run`)
      check((await q(`!!document.querySelector('a[href="/bots/planner"]')`)), `${tag}: the name links to the bot`)
      check((await q(`document.body.innerText.includes('· removed')`)), `${tag}: a removed bot is marked`)
      check((await q(`document.querySelector('[data-testid=transcript]').innerText.includes('<sender>planner</sender>')`)), `${tag}: the tag a person typed is shown, not turned into a bubble`)
      // The long name is cut and the bubble stays inside the screen.
      const long = await q(`(() => { const a = document.querySelector('[data-testid=transcript] a[href="/bots/release-notes-and-changelog-bot"]'); const b = a.closest('[aria-label^="Message from bot"]'); const t = document.querySelector('[data-testid=transcript]'); return { cut: a.scrollWidth > a.clientWidth, bubble: Math.round(b.getBoundingClientRect().width), area: Math.round(t.getBoundingClientRect().width), pageScroll: document.documentElement.scrollWidth > innerWidth } })()`)
      console.log(tag, JSON.stringify(long))
      check(!long.pageScroll, `${tag}: the page does not scroll sideways`)
      // The widest letters of the longest name, from a bot that was removed.
      const wide = await q(`(() => { const t = [...document.querySelectorAll('[data-testid=transcript] [title$="no longer exists"]')].find((e) => e.title.startsWith('mmmm')); const n = t.firstElementChild; const b = t.closest('[aria-label^="Message from bot"]'); return { cut: n.scrollWidth > n.clientWidth, removedShown: t.textContent.includes('· removed'), inside: n.getBoundingClientRect().right <= b.getBoundingClientRect().right } })()`)
      console.log(tag, 'wide', JSON.stringify(wide))
      check(wide.removedShown && wide.inside, `${tag}: the long name never widens the bubble, and "removed" stays`)
      if (width < 768) check(wide.cut, `${tag}: the long name is really cut with an ellipsis`)
      // The code line scrolls inside the bubble.
      const code = await q(`(() => { const p = document.querySelector('[aria-label="Message from bot planner"] pre'); const b = p.closest('[aria-label]'); return { scrolls: p.scrollWidth > p.clientWidth, inside: p.getBoundingClientRect().right <= b.getBoundingClientRect().right + 1 } })()`)
      console.log(tag, 'code', JSON.stringify(code))
      check(code.inside, `${tag}: the code block stays in the bubble`)
      await q(`document.querySelector('[data-testid=transcript]').scrollTop = document.querySelector('[data-testid=transcript]').scrollHeight`)
      await sleep(200)
      await page.shot(`${out}/${theme}-${width}.png`)
    }
  }
} finally {
  await page.close?.()
  server.close()
}
if (failures.length) {
  console.log(`\n${failures.length} failed`)
  process.exit(1)
}
