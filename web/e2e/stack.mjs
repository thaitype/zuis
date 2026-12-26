// A Herdr session, a stand-in agent and a zuisd of the test's own: everything
// lives under one temporary directory, so no server of the user is touched.
import { spawn, spawnSync } from 'node:child_process'
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { createInterface } from 'node:readline'

const repo = path.resolve(import.meta.dirname, '../..')

function findHerdr() {
  if (process.env.HERDR_BIN) return process.env.HERDR_BIN
  const found = (process.env.PATH ?? '').split(':').map((d) => path.join(d, 'herdr')).find(existsSync)
  if (!found) throw new Error('herdr is needed: put it on PATH or set HERDR_BIN')
  return found
}

/** Builds the UI and then zuisd, so that the daemon under test holds this UI. */
export function build() {
  for (const [command, args] of [
    ['pnpm', ['--filter', 'web', 'build']],
    ['cargo', ['build', '--quiet', '-p', 'zuis-server']],
  ]) {
    const run = spawnSync(command, args, { cwd: repo, stdio: ['ignore', 'ignore', 'inherit'] })
    if (run.status !== 0) throw new Error(`${command} ${args.join(' ')} failed`)
  }
}

/** `env` adds variables for zuisd; `listen` is the port it asks for (0: any). */
export function createStack({ env: more = {}, listen = 0 } = {}) {
  const herdr = findHerdr()
  // Under /tmp: a socket path may only be about 100 bytes long.
  const base = mkdtempSync('/tmp/zt.')
  const session = `zuis-try-${path.basename(base).slice(3)}`
  const env = {
    PATH: `${path.dirname(herdr)}:/usr/local/bin:/usr/bin:/bin`,
    TERM: 'xterm-256color',
    LANG: 'C.UTF-8',
    SHELL: '/bin/bash',
  }
  for (const [key, name] of Object.entries({
    HOME: 'h',
    XDG_CONFIG_HOME: 'c',
    XDG_RUNTIME_DIR: 'r',
    XDG_STATE_HOME: 's',
    XDG_DATA_HOME: 'd',
  })) {
    env[key] = path.join(base, name)
    mkdirSync(env[key], { mode: 0o700 })
  }
  mkdirSync(path.join(base, 'c/herdr'))
  writeFileSync(
    path.join(base, 'c/herdr/config.toml'),
    '[update]\nversion_check = false\nmanifest_check = false\n[terminal]\ndefault_shell = "/bin/bash"\n',
  )
  const standIn = path.join(base, 'claude')
  copyFileSync(path.join(import.meta.dirname, 'stand-in.py'), standIn)
  chmodSync(standIn, 0o755)
  const grok = path.join(base, 'grok')
  copyFileSync(path.join(import.meta.dirname, 'stand-in-grok.py'), grok)
  chmodSync(grok, 0o755)

  let daemon
  let port = listen
  const log = []

  const stack = {
    base,
    standIn,
    grok,
    log,
    url: '',
    bots: path.join(base, 'h/.zuis/node/bots'),
    read: (name) => (existsSync(path.join(base, name)) ? readFileSync(path.join(base, name), 'utf8') : ''),
    async startDaemon() {
      daemon = spawn(path.join(repo, 'target/debug/zuisd'), ['--listen', `127.0.0.1:${port}`, '--herdr-session', session], { env: { ...env, ...more } })
      daemon.stderr.on('data', (d) => log.push(String(d)))
      const line = await new Promise((ok, fail) => {
        createInterface({ input: daemon.stdout }).once('line', ok)
        daemon.once('exit', (code) => fail(new Error(`zuisd left with ${code}: ${log.join('')}`)))
      })
      stack.url = line.replace('zuisd listening on ', '').trim()
      // The same port again after a restart, as the open page asks there.
      port = new URL(stack.url).port
    },
    async stopDaemon() {
      if (!daemon || daemon.exitCode !== null) return
      const left = new Promise((ok) => daemon.once('exit', ok))
      daemon.kill('SIGTERM')
      await left
    },
    stopHerdr() {
      spawnSync(herdr, ['--session', session, 'server', 'stop'], { env })
    },
    /** A server of the same session, ended by `stopHerdr`. */
    startHerdr() {
      spawn(herdr, ['--session', session, 'server'], { env, stdio: 'ignore' }).unref()
    },
    async close() {
      await stack.stopDaemon()
      stack.stopHerdr()
      rmSync(base, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })
    },
  }
  return stack
}
