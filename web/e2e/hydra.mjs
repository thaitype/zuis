// The parts of the OIDC runs that are Hydra's: a container of this run, and
// the login and consent pages that stand in for an identity provider's own.
// Used by oidc.mjs (the e2e) and oidc-dev.mjs (a provider to try by hand).
//
// The container is named zuis-test-<random>, listens on loopback only, keeps
// its data in memory, and is only ever removed by its own name.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { createServer } from 'node:http'
import { until } from './browser.mjs'

export const HYDRA_IMAGE = 'oryd/hydra:v2.3.0'
export const AUDIENCE = 'zuis'

export const docker = (...args) => spawnSync('docker', args, { encoding: 'utf8' })

/** A port that is free now. */
export function freePort() {
  return new Promise((ok) => {
    const probe = createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address()
      probe.close(() => ok(port))
    })
  })
}

export async function admin(url, method, body) {
  const answer = await fetch(url, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })
  const text = await answer.text()
  assert.ok(answer.ok, `${method} ${url}: ${answer.status} ${text}`)
  return JSON.parse(text)
}

export const containerName = () => `zuis-test-${randomBytes(4).toString('hex')}`

/**
 * Starts the container and waits until Hydra answers. The caller removes it
 * (`docker('rm', '-f', name)`) when it is done, also after a failure.
 */
export async function startHydra({ name, hydraPort, adminPort, loginPort }) {
  const issuer = `http://127.0.0.1:${hydraPort}`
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
  return { issuer, adminUrl: `http://127.0.0.1:${adminPort}` }
}

export async function hydraReady(issuer) {
  await until(
    () => fetch(`${issuer}/.well-known/openid-configuration`).then((r) => r.ok, () => false),
    'Hydra to answer',
    60_000,
  )
}

const escape = (text) => String(text).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c])

/**
 * The login and the consent page: one button each, and accepting goes through
 * Hydra's admin API. With `subject` the login is that person; with none it asks
 * for a name (no password) and the name is the subject.
 */
export function loginPages({ adminUrl, port, subject = null }) {
  const page = (title, text, field, challenge, button) => `<!doctype html><meta charset=utf-8><title>${title}</title>
<body style="font:20px sans-serif;margin:4em"><div id=root><h1>${title}</h1><p>${text}</p>
<form method=post><input type=hidden name=${field} value="${escape(challenge)}">
${field === 'login_challenge' && !subject ? '<p><label>Name <input name=name required autofocus autocomplete=off style="font-size:20px"></label></p>' : ''}
<button type=submit style="font-size:20px;padding:.4em 1em">${button}</button></form></div>`
  return createServer(async (req, res) => {
    const url = new URL(req.url, 'http://x')
    const login = url.pathname === '/login'
    const field = login ? 'login_challenge' : 'consent_challenge'
    try {
      if (req.method === 'GET') {
        const html = login
          ? page('Test login', 'The identity provider of this test asks who you are.', field, url.searchParams.get(field), subject ? `Log in as ${subject}` : 'Log in')
          : page('Test consent', 'The identity provider of this test asks whether zuis may read who you are.', field, url.searchParams.get(field), 'Allow')
        res.setHeader('content-type', 'text/html; charset=utf-8').end(html)
        return
      }
      let form = ''
      for await (const chunk of req) form += chunk
      const posted = new URLSearchParams(form)
      const who = subject ?? posted.get('name')?.trim()
      if (login && !who) {
        res.writeHead(400).end('a name is needed')
        return
      }
      const body = login
        ? { subject: who, remember: false }
        : { grant_scope: ['openid'], grant_access_token_audience: [AUDIENCE] }
      const kind = login ? 'login' : 'consent'
      const accepted = await admin(
        `${adminUrl}/admin/oauth2/auth/requests/${kind}/accept?${field}=${encodeURIComponent(posted.get(field))}`,
        'PUT',
        body,
      )
      res.writeHead(303, { location: accepted.redirect_to }).end()
    } catch (error) {
      res.writeHead(500).end(String(error))
    }
  }).listen(port, '127.0.0.1')
}

/** The client of the browser flow. */
export const browserClient = ({ id, secret, callback }) => ({
  client_id: id,
  client_secret: secret,
  grant_types: ['authorization_code'],
  response_types: ['code'],
  scope: 'openid',
  redirect_uris: [callback].flat(),
  audience: [AUDIENCE],
  token_endpoint_auth_method: 'client_secret_basic',
  access_token_strategy: 'jwt',
})

/** The client of a machine: client credentials, JWT tokens. */
export const machineClient = ({ id, secret }) => ({
  client_id: id,
  client_secret: secret,
  grant_types: ['client_credentials'],
  audience: [AUDIENCE],
  token_endpoint_auth_method: 'client_secret_basic',
  access_token_strategy: 'jwt',
})
