// The browser flow of single sign-on, against a real Hydra in docker.
// `pnpm --filter web e2e:oidc`. SHOTS=<dir> keeps pictures of the steps.
//
// The container is of this run only: it is named zuis-test-<random>, listens
// on random loopback ports, keeps its data in memory and is removed at the end,
// also when the run fails. No other container is looked at.
//
// The login and the consent page are the test's own, a few lines below: they
// show a button each, and accept through Hydra's admin API.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { openBrowser, sleep, until } from './browser.mjs'
import { build, createStack } from './stack.mjs'

const HYDRA_IMAGE = 'oryd/hydra:v2.3.0'
const CLIENT = 'zuis-web'
const SECRET = `web-${randomBytes(12).toString('hex')}`
const AUDIENCE = 'zuis'
const WHO = 'ann@example'

const shots = process.env.SHOTS
if (shots) mkdirSync(shots, { recursive: true })
let step = 'start'
const begin = (name) => {
  step = name
  console.log(`- ${name}`)
}

const docker = (...args) => spawnSync('docker', args, { encoding: 'utf8' })

/** A port that is free now. */
function freePort() {
  return new Promise((ok) => {
    const probe = createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address()
      probe.close(() => ok(port))
    })
  })
}

const name = `zuis-test-${randomBytes(4).toString('hex')}`
let started = false
let accepting
let stack
let page
let secretDir

async function cleanup() {
  await page?.close().catch(() => {})
  await stack?.close().catch(() => {})
  accepting?.close()
  if (secretDir) rmSync(secretDir, { recursive: true, force: true })
  // Only the container of this run, by its own name.
  if (started) docker('rm', '-f', name)
}
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => cleanup().finally(() => process.exit(130)))
}

async function admin(url, method, body) {
  const answer = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  const text = await answer.text()
  assert.ok(answer.ok, `${method} ${url}: ${answer.status} ${text}`)
  return JSON.parse(text)
}

build()
try {
  const [hydraPort, adminPort, loginPort, zuisdPort] = await Promise.all([freePort(), freePort(), freePort(), freePort()])
  const issuer = `http://127.0.0.1:${hydraPort}`
  const adminUrl = `http://127.0.0.1:${adminPort}`
  const home = `http://localhost:${zuisdPort}`

  begin('start Hydra in docker, and the login and consent pages of this test')
  const run = docker(
    'run', '-d', '--name', name,
    '-p', `127.0.0.1:${hydraPort}:4444`, '-p', `127.0.0.1:${adminPort}:4445`,
    '-e', 'DSN=memory',
    '-e', `URLS_SELF_ISSUER=${issuer}`,
    '-e', `URLS_LOGIN=http://127.0.0.1:${loginPort}/login`,
    '-e', `URLS_CONSENT=http://127.0.0.1:${loginPort}/consent`,
    '-e', `SECRETS_SYSTEM=${randomBytes(16).toString('hex')}`,
    HYDRA_IMAGE, 'serve', 'all', '--dev',
  )
  if (run.status !== 0) throw new Error(`docker run: ${run.stderr}`)
  started = true
  console.log(`  container ${name}, issuer ${issuer}`)

  // One button per page; its press accepts the request at Hydra and goes on.
  const page_of = (title, text, challenge, field) =>
    `<!doctype html><meta charset=utf-8><title>${title}</title>
<body style="font:20px sans-serif;margin:4em"><div id=root><h1>${title}</h1><p>${text}</p>
<form method=post><input type=hidden name=${field} value="${challenge}"><button type=submit style="font-size:20px;padding:.4em 1em">${title === 'Test login' ? `Log in as ${WHO}` : 'Allow'}</button></form></div>`
  accepting = createServer(async (req, res) => {
    const url = new URL(req.url, 'http://x')
    const login = url.pathname === '/login'
    const field = login ? 'login_challenge' : 'consent_challenge'
    const kind = login ? 'login' : 'consent'
    try {
      if (req.method === 'GET') {
        const title = login ? 'Test login' : 'Test consent'
        const text = login ? 'The identity provider of this test asks who you are.' : 'The identity provider of this test asks whether zuis may read who you are.'
        res.setHeader('content-type', 'text/html; charset=utf-8').end(page_of(title, text, url.searchParams.get(field), field))
        return
      }
      let form = ''
      for await (const chunk of req) form += chunk
      const challenge = new URLSearchParams(form).get(field)
      const body = login
        ? { subject: WHO, remember: false }
        : { grant_scope: ['openid'], grant_access_token_audience: [AUDIENCE] }
      const accepted = await admin(`${adminUrl}/admin/oauth2/auth/requests/${kind}/accept?${field}=${challenge}`, 'PUT', body)
      res.writeHead(303, { location: accepted.redirect_to }).end()
    } catch (error) {
      res.writeHead(500).end(String(error))
    }
  }).listen(loginPort, '127.0.0.1')

  await until(
    () => fetch(`${issuer}/.well-known/openid-configuration`).then((r) => r.ok, () => false),
    'Hydra to answer',
    60_000,
  )
  await admin(`${adminUrl}/admin/clients`, 'POST', {
    client_id: CLIENT,
    client_secret: SECRET,
    grant_types: ['authorization_code'],
    response_types: ['code'],
    scope: 'openid',
    redirect_uris: [`${home}/v1/auth/oidc/callback`],
    audience: [AUDIENCE],
    token_endpoint_auth_method: 'client_secret_basic',
    access_token_strategy: 'jwt',
  })

  begin('start zuisd with OIDC on and the local ways off')
  // The secret file lives in the directory of the stack, which is made first.
  secretDir = mkdtempSync('/tmp/zt.oidc.')
  const secretFile = path.join(secretDir, 'oidc-secret')
  writeFileSync(secretFile, `${SECRET}\n`, { mode: 0o600 })
  stack = createStack({
    listen: zuisdPort,
    env: {
      ZUIS_AUTH_LOCAL: 'false',
      ZUIS_AUTH_OIDC_ISSUER: issuer,
      ZUIS_AUTH_OIDC_CLIENT_ID: CLIENT,
      ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE: secretFile,
      ZUIS_AUTH_OIDC_AUDIENCE: AUDIENCE,
      ZUIS_PUBLIC_URL: home,
      // The address is plain http on this machine.
      ZUIS_AUTH_ALLOW_INSECURE_HTTP: 'true',
    },
  })
  await stack.startDaemon()
  page = await openBrowser(path.join(stack.base, 'browser'))
  await page.size(1280, 800)

  begin('the login page offers single sign-on and no password')
  await page.goto(`${home}/bots`)
  await until(() => page.js(`document.body.innerText.includes('Sign in with SSO')`), 'the SSO button')
  assert.equal(await page.js(`!!document.querySelector('input[type=password]')`), false, 'no password field')
  assert.equal(await page.js(`fetch('/v1/bots').then((r) => r.status)`), 401, 'no session, no bots')
  if (shots) await page.shot(`${shots}/oidc-1-login-page.png`)

  begin('click Sign in with SSO: the provider asks who, and for consent')
  await page.click('=Sign in with SSO')
  await until(() => page.js(`document.body.innerText.includes('Log in as ${WHO}')`), 'the login page of the provider')
  assert.ok((await page.js('location.href')).startsWith(`http://127.0.0.1:${loginPort}/login`))
  if (shots) await page.shot(`${shots}/oidc-2-provider-login.png`)
  await page.click(`=Log in as ${WHO}`)
  await until(() => page.js(`document.body.innerText.includes('Allow')`), 'the consent page of the provider')
  if (shots) await page.shot(`${shots}/oidc-3-provider-consent.png`)
  await page.click('=Allow')

  begin('back in zuis, signed in as the provider says')
  await until(() => page.js(`location.origin === ${JSON.stringify(home)} && location.pathname === '/bots'`), 'the page of zuis')
  await until(() => page.js(`document.body.innerText.includes('No bots yet')`), 'the bots page')
  const me = await page.js(`fetch('/v1/auth/session').then((r) => r.json())`)
  assert.equal(me.via, 'web-oidc')
  assert.equal(me.actor, WHO)
  // The return path is kept apart from the cookie of the login.
  assert.equal(await page.js(`document.cookie`), '', 'no cookie is readable by the page')
  if (shots) await page.shot(`${shots}/oidc-4-signed-in.png`)

  begin('one write through the UI: add a profile')
  await page.goto(`${home}/profiles`)
  await page.click('=Add profile')
  await page.click('[role=dialog] input')
  await page.type('sso-profile')
  await page.click('[role=dialog] input.font-mono')
  await page.type(stack.standIn)
  await page.click('=Save profile')
  await until(() => page.js(`!document.querySelector('[role=dialog]')`), 'the dialog to close')
  await until(() => page.js(`document.body.innerText.includes('sso-profile')`), 'the profile in the list')
  if (shots) await page.shot(`${shots}/oidc-5-write-done.png`)
  const log = await page.js(`fetch('/v1/auth/log?limit=50').then((r) => r.json())`)
  const row = log.items.find((r) => r.action.startsWith('POST /v1/profiles'))
  assert.ok(row, `the write is in the audit log: ${JSON.stringify(log.items.map((r) => r.action))}`)
  assert.equal(row.via, 'web-oidc')
  assert.equal(row.actor, WHO)
  console.log(`  audit: ${row.action} via ${row.via} by ${row.actor}`)

  begin('sign out: the session is gone, the login page is back')
  await page.click('[aria-label="Sign out"]')
  await until(() => page.js(`document.body.innerText.includes('Sign in with SSO')`), 'the login page')
  assert.equal(await page.js(`fetch('/v1/profiles').then((r) => r.status)`), 401, 'the session is gone')
  if (shots) await page.shot(`${shots}/oidc-6-signed-out.png`)

  const errors = page.errors.filter((e) => !String(e).includes('Failed to load resource'))
  assert.deepEqual(errors, [], 'no errors in the page')
  await sleep(100)
  console.log('OK')
} catch (error) {
  console.error(`FAILED at: ${step}\n${error.stack}`)
  if (page) {
    console.error(await page.js(`location.href + '\\n' + document.body.innerText.slice(0, 1500)`).catch(() => ''))
    console.error('page errors:', page.errors)
    if (shots) await page.shot(`${shots}/failed.png`).catch(() => {})
  }
  if (stack) console.error(stack.log.join('').slice(-1500))
  if (started) console.error(docker('logs', '--tail', '30', name).stderr)
  process.exitCode = 1
} finally {
  await cleanup()
}
