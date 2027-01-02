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
import { randomBytes } from 'node:crypto'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { openBrowser, sleep, until } from './browser.mjs'
import { AUDIENCE, admin, browserClient, containerName, docker, freePort, hydraReady, loginPages, startHydra } from './hydra.mjs'
import { onSignal } from './cleanup.mjs'
import { build, createStack } from './stack.mjs'

const CLIENT = 'zuis-web'
const SECRET = `web-${randomBytes(12).toString('hex')}`
const WHO = 'ann@example'

const shots = process.env.SHOTS
if (shots) mkdirSync(shots, { recursive: true })
let step = 'start'
const begin = (name) => {
  step = name
  console.log(`- ${name}`)
}

const name = containerName()
let started = false
let accepting
let stack
let page
let secretDir

// What is outside the stack and the browser, which clean up after themselves on a signal.
function removeOwn() {
  if (secretDir) rmSync(secretDir, { recursive: true, force: true })
  // Only the container of this run, by its own name.
  if (started) docker('rm', '-f', name)
}
onSignal(removeOwn)

async function cleanup() {
  await page?.close().catch(() => {})
  await stack?.close().catch(() => {})
  accepting?.close()
  removeOwn()
}

build()
try {
  const [hydraPort, adminPort, loginPort, zuisdPort, bothPort] = await Promise.all([freePort(), freePort(), freePort(), freePort(), freePort()])
  const home = `http://localhost:${zuisdPort}`
  const both = `http://localhost:${bothPort}`

  begin('start Hydra in docker, and the login and consent pages of this test')
  const { issuer, adminUrl } = await startHydra({ name, hydraPort, adminPort, loginPort })
  started = true
  console.log(`  container ${name}, issuer ${issuer}`)
  accepting = loginPages({ adminUrl, port: loginPort, subject: WHO })
  await hydraReady(issuer)
  await admin(`${adminUrl}/admin/clients`, 'POST', browserClient({ id: CLIENT, secret: SECRET, callback: [home, both].map((h) => `${h}/v1/auth/oidc/callback`) }))

  secretDir = mkdtempSync('/tmp/zt.oidc.')
  const secretFile = path.join(secretDir, 'oidc-secret')
  writeFileSync(secretFile, `${SECRET}\n`, { mode: 0o600 })
  const oidcEnv = (url) => ({
    ZUIS_AUTH_OIDC_ISSUER: issuer,
    ZUIS_AUTH_OIDC_CLIENT_ID: CLIENT,
    ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE: secretFile,
    ZUIS_AUTH_OIDC_AUDIENCE: AUDIENCE,
    ZUIS_PUBLIC_URL: url,
    // The address is plain http on this machine.
    ZUIS_AUTH_ALLOW_INSECURE_HTTP: 'true',
  })

  // OIDC and the password both on, and no password set yet: the page that asks
  // for one must also offer the provider, or nobody can come in that way.
  begin('both ways on, no password set: the gate offers single sign-on, and the setup form behind a link')
  stack = createStack({ listen: bothPort, env: oidcEnv(both) })
  await stack.startDaemon()
  page = await openBrowser(path.join(stack.base, 'browser'))
  await page.size(1280, 800)
  const has = (text) => page.js(`document.body.innerText.includes(${JSON.stringify(text)})`)
  const focus = (selector, index = 0) => page.js(`document.querySelectorAll(${JSON.stringify(selector)})[${index}].focus()`)
  await page.goto(`${both}/bots`)
  await until(() => has('Sign in with SSO'), 'the SSO button on the first page')
  await until(() => has('Set a password instead'), 'the link to the setup form')
  assert.equal(await page.js(`!!document.querySelector('input[autocomplete=off]')`), false, 'no setup code field yet')
  if (shots) await page.shot(`${shots}/oidc-0a-gate-sso-first.png`)
  await page.click('=Set a password instead')
  await until(() => page.js(`!!document.querySelector('input[autocomplete=off]')`), 'the setup form')
  assert.equal(await has('Set a password instead'), false, 'the link is gone once it is used')
  assert.equal(await has('Sign in with SSO'), true, 'the SSO button stays')
  if (shots) await page.shot(`${shots}/oidc-0b-gate-setup-form.png`)

  begin('sign in through the provider, with no password set')
  await page.goto(`${both}/bots`)
  await until(() => has('Sign in with SSO'), 'the SSO button')
  await page.click('=Sign in with SSO')
  await until(() => has(`Log in as ${WHO}`), 'the login page of the provider')
  await page.click(`=Log in as ${WHO}`)
  await until(() => has('Allow'), 'the consent page of the provider')
  await page.click('=Allow')
  await until(() => page.js(`location.origin === ${JSON.stringify(both)} && location.pathname === '/bots'`), 'the page of zuis')
  await until(() => has('No bots yet'), 'the bots page')
  const first = await page.js(`fetch('/v1/auth/session').then((r) => r.json())`)
  assert.deepEqual([first.via, first.actor, first.password_set], ['web-oidc', WHO, false])
  if (shots) await page.shot(`${shots}/oidc-0c-signed-in-no-password.png`)

  begin('Settings: set a password, with no current one and no setup code')
  await page.click('[aria-label^="Account menu"]')
  await page.click('=Settings')
  await until(() => has('Set a password…'), 'the Settings page')
  await page.click('=Set a password…')
  assert.equal(await page.js(`!!document.querySelector('input[autocomplete=current-password]')`), false, 'no current password field')
  const password = 'an sso user password, long enough'
  await focus('input[autocomplete=new-password]', 0)
  await page.type(password)
  await focus('input[autocomplete=new-password]', 1)
  await page.type(password)
  if (shots) await page.shot(`${shots}/oidc-0d-settings-set-password.png`)
  await page.click('button[type=submit]')
  await until(() => has('The password is set'), 'the answer')
  await until(() => has('Change password…'), 'the way to change it, now that a password is there')
  if (shots) await page.shot(`${shots}/oidc-0e-settings-password-set.png`)

  begin('sign out, and sign in with that password')
  await page.click('[aria-label^="Account menu"]')
  await page.click('=Sign out')
  await until(() => page.js(`!!document.querySelector('input[type=password]')`), 'the login with a password')
  await until(() => has('Sign in with SSO'), 'the SSO button on the login too')
  if (shots) await page.shot(`${shots}/oidc-0f-login-after-password.png`)
  await focus('input[type=password]')
  await page.type(password)
  await page.click('button[type=submit]')
  // The login comes back to the page that was open: Settings, which now has a password to change.
  await until(() => has('Change password…'), 'the page that was open, signed in')
  const second = await page.js(`fetch('/v1/auth/session').then((r) => r.json())`)
  assert.deepEqual([second.via, second.password_set], ['web-password', true])
  const audit = await page.js(`fetch('/v1/auth/log?limit=50').then((r) => r.json())`)
  const written = audit.items.find((r) => r.action === 'POST /v1/auth/password')
  assert.ok(written, 'the password write is in the audit log')
  assert.deepEqual([written.via, written.actor], ['web-oidc', WHO])
  console.log(`  audit: ${written.action} via ${written.via} by ${written.actor}`)
  if (shots) await page.shot(`${shots}/oidc-0g-signed-in-with-password.png`)
  await page.close()
  await stack.close()
  page = undefined
  stack = undefined

  begin('start zuisd with OIDC on and the local ways off')
  stack = createStack({
    listen: zuisdPort,
    env: { ...oidcEnv(home), ZUIS_AUTH_LOCAL: 'false' },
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
  await page.goto(`${home}/settings`)
  await until(() => has('Add profile'), 'the Settings page')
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
  await page.click('[aria-label^="Account menu"]')
  await page.click('=Sign out')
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
