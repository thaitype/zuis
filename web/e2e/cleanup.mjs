// No Herdr server or zuisd of a test outlives its run.
//
// A test's temporary folder under /tmp holds a record, `owner`: the run that
// made it, its Herdr session and each zuisd and browser it started. SIGINT, SIGTERM and
// SIGHUP stop what the record names and remove the folder. Nothing can run
// after SIGKILL, so the next run does it for every folder whose run is dead.
// A server is reached only through the config home inside that folder, never
// by the name of its session alone. The Rust tests read and write the same
// record (crates/zuis-server/tests/common/guard.rs).
import { spawnSync } from 'node:child_process'
import { appendFileSync, existsSync, lstatSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'

const RECORD = 'owner'
const atExit = []
let watching = false

/** Runs `undo` if the process is told to end, the last one added first. It must not be async. Returns a function that takes it back. */
export function onSignal(undo) {
  if (!watching) {
    watching = true
    for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
      const end = () => {
        // A second signal waits: nothing else runs while this does.
        for (const each of [...atExit].reverse()) {
          try {
            each()
          } catch (error) {
            console.error(error)
          }
        }
        // Without a listener the signal ends the process in its usual way.
        process.removeAllListeners(signal)
        process.kill(process.pid, signal)
      }
      process.on(signal, end)
    }
  }
  atExit.push(undo)
  return () => {
    const at = atExit.indexOf(undo)
    if (at >= 0) atExit.splice(at, 1)
  }
}

export const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms)

export function findHerdr() {
  if (process.env.HERDR_BIN) return process.env.HERDR_BIN
  return (process.env.PATH ?? '').split(':').map((d) => path.join(d, 'herdr')).find(existsSync)
}

// The state and the start time of a process, or nothing when there is no such
// process. With the start time, a pid used again is not taken for the old one.
function look(pid) {
  const ps = spawnSync('ps', ['-o', 'stat=,lstart=', '-p', String(pid)], { env: { ...process.env, LC_ALL: 'C', TZ: 'UTC' }, encoding: 'utf8' })
  if (ps.error) throw ps.error
  const [state, ...started] = ps.stdout.trim().split(/\s+/)
  return state ? { state, started: started.join(' ') } : undefined
}

function runs({ pid, started }) {
  const now = look(pid)
  return now !== undefined && !now.state.startsWith('Z') && now.started === started
}

const line = (key, pid) => `${key} ${pid} ${look(pid)?.started ?? ''}\n`

/** Writes the record of `base`. `home` and `config` are the Herdr server's HOME and XDG_CONFIG_HOME, relative to `base`. */
export function own(base, { session, home, config }) {
  writeFileSync(path.join(base, RECORD), `${line('run', process.pid)}session ${session}\nhome ${home}\nconfig ${config}\n`)
}

/** Notes a process that has to end before `base` goes: its zuisd, or a browser with its profile there. */
export function ownChild(base, pid) {
  appendFileSync(path.join(base, RECORD), line('child', pid))
}

function read(base) {
  let text
  try {
    text = readFileSync(path.join(base, RECORD), 'utf8')
  } catch {
    return
  }
  const record = { children: [] }
  const named = (value) => {
    const [pid, ...started] = value.split(' ')
    return /^\d+$/.test(pid) ? { pid: Number(pid), started: started.join(' ') } : undefined
  }
  const inside = (value) => (value.split('/').every((part) => part && part !== '.' && part !== '..') ? path.join(base, value) : undefined)
  for (const entry of text.split('\n').filter(Boolean)) {
    const [key, ...rest] = entry.split(' ')
    const value = rest.join(' ')
    if (key === 'run') record.run = named(value)
    else if (key === 'session') record.session = value
    else if (key === 'home') record.home = inside(value)
    else if (key === 'config') record.config = inside(value)
    else if (key === 'child' && named(value)) record.children.push(named(value))
    else return
  }
  if (record.run && record.session && record.home && record.config) return record
}

/** Stops the noted processes and then the Herdr server of `base`. True when no server answers any more, so the folder may go. */
export function stop(base) {
  const record = read(base)
  if (!record) return false
  for (const child of record.children) {
    for (const [signal, waits] of [['SIGTERM', 100], ['SIGKILL', 20]]) {
      if (!runs(child)) break
      try {
        process.kill(child.pid, signal)
      } catch {
        break
      }
      for (let i = 0; i < waits && runs(child); i++) pause(100)
    }
  }
  const herdr = findHerdr()
  if (!herdr) return false
  const env = { PATH: '/usr/local/bin:/usr/bin:/bin', HOME: record.home, XDG_CONFIG_HOME: record.config }
  const ask = (...args) => spawnSync(herdr, ['--session', record.session, ...args], { env, stdio: 'ignore' }).status === 0
  if (ask('server', 'stop')) return true
  // A server that was only just started may not listen yet.
  pause(500)
  return ask('server', 'stop') || !ask('workspace', 'list')
}

export const remove = (base) => rmSync(base, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 })

/** Cleans up after runs that ended without doing so. */
export function sweep() {
  for (const name of readdirSync('/tmp')) {
    if (!name.startsWith('zt.')) continue
    const base = path.join('/tmp', name)
    try {
      // Only a real folder of this user: a link is not followed.
      const found = lstatSync(base)
      if (!found.isDirectory() || found.uid !== process.getuid()) continue
      const record = read(base)
      if (record && !runs(record.run) && stop(base)) remove(base)
    } catch (error) {
      console.error(`could not clean up ${base}: ${error.message}`)
    }
  }
}
