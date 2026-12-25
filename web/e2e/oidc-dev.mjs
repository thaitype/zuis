// An identity provider to try single sign-on by hand: `pnpm --filter web dev:oidc`.
//
// It starts Hydra in docker (zuis-test-<random>, loopback only, in memory), a
// login page that asks for a name and no password, and a consent page; it
// registers a client for the browser and one for a machine, and prints the
// variables to start zuisd with, and the ones for `zuis`. It does not start
// zuisd. It runs until Ctrl-C, which removes the container and the secret files.
//
// HYDRA_PUBLIC (default 4444) and LOGIN_PAGE (default 4446) are fixed ports,
// ZUIS_PORT (default 7421) is where zuisd will listen; the admin port is random.
import { randomBytes } from 'node:crypto'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { AUDIENCE, admin, browserClient, containerName, docker, freePort, hydraReady, loginPages, machineClient, startHydra } from './hydra.mjs'

const port = (name, fallback) => {
  const value = Number(process.env[name] ?? fallback)
  if (!Number.isInteger(value) || value < 1 || value > 65535) throw new Error(`${name} is not a port: ${process.env[name]}`)
  return value
}
const hydraPort = port('HYDRA_PUBLIC', 4444)
const loginPort = port('LOGIN_PAGE', 4446)
const zuisdPort = port('ZUIS_PORT', 7421)

const name = containerName()
const dir = mkdtempSync('/tmp/zuis-oidc-dev.') // mode 0700
let started = false
let pages

let left = false
function leave(code) {
  if (left) return
  left = true
  pages?.close()
  // Only the container of this run, by its own name.
  if (started) docker('rm', '-f', name)
  rmSync(dir, { recursive: true, force: true })
  console.log(started ? `\nremoved ${name}` : '')
  process.exit(code)
}
for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => leave(0))

try {
  const adminPort = await freePort()
  const home = `http://localhost:${zuisdPort}`
  const { issuer, adminUrl } = await startHydra({ name, hydraPort, adminPort, loginPort })
  started = true
  pages = loginPages({ adminUrl, port: loginPort })
  pages.on('error', (error) => {
    console.error(`the login page cannot listen on ${loginPort}: ${error.message}`)
    leave(1)
  })
  await hydraReady(issuer)

  const web = { id: 'zuis-web', secret: randomBytes(16).toString('hex') }
  const ci = { id: 'zuis-ci', secret: randomBytes(16).toString('hex') }
  await admin(`${adminUrl}/admin/clients`, 'POST', browserClient({ ...web, callback: `${home}/v1/auth/oidc/callback` }))
  await admin(`${adminUrl}/admin/clients`, 'POST', machineClient(ci))
  const webFile = path.join(dir, 'web-client-secret')
  const ciFile = path.join(dir, 'ci-client-secret')
  writeFileSync(webFile, `${web.secret}\n`, { mode: 0o600 })
  writeFileSync(ciFile, `${ci.secret}\n`, { mode: 0o600 })

  console.log(`Hydra ${name} is ready. Ctrl-C stops it and removes it.

  issuer         ${issuer}
  login page     http://127.0.0.1:${loginPort}  (asks for a name; any name signs in, and is the user)
  admin API      ${adminUrl}  (this machine only)

1. Start zuisd (OIDC on, and the password way on) with:

  ZUIS_AUTH_OIDC_ISSUER=${issuer} \\
  ZUIS_AUTH_OIDC_CLIENT_ID=${web.id} \\
  ZUIS_AUTH_OIDC_CLIENT_SECRET_FILE=${webFile} \\
  ZUIS_AUTH_OIDC_AUDIENCE=${AUDIENCE} \\
  ZUIS_PUBLIC_URL=${home} \\
  ZUIS_AUTH_ALLOW_INSECURE_HTTP=true \\
  zuisd --listen 127.0.0.1:${zuisdPort}

   (add ZUIS_AUTH_LOCAL=false for single sign-on only)

2. Open ${home}/ and press "Sign in with SSO". Use that address, not 127.0.0.1:
   the callback is registered for it.

3. A machine gets its token from the provider (client credentials):

  ZUIS_URL=${home} \\
  ZUIS_CLIENT_ISSUER=oidc \\
  ZUIS_CLIENT_ID=${ci.id} \\
  ZUIS_CLIENT_SECRET_FILE=${ciFile} \\
  zuis ls

The secret files are in ${dir} (mode 0600) and go with the run.`)
  // Keeps the process alive until a signal.
  setInterval(() => {
    // The container going away on its own ends the run, too.
    const running = docker('inspect', '-f', '{{.State.Running}}', name)
    if (running.stdout.trim() !== 'true') {
      console.error(`${name} is no longer running`)
      leave(1)
    }
  }, 5000)
} catch (error) {
  console.error(error.stack)
  if (started) console.error(docker('logs', '--tail', '20', name).stderr)
  leave(1)
}
