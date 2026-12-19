// Writes the package part of THIRD-PARTY-NOTICES.md from what a build of the web
// UI holds. `--check` fails instead of writing when the file is out of date.
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import path from 'node:path'
import { build } from 'vite'

const web = path.resolve(import.meta.dirname, '..')
const file = path.resolve(web, '../THIRD-PARTY-NOTICES.md')
const HEADING = '## Packages in the web UI'

/** Package name to its directory. */
const found = new Map()

function add(name, from = web) {
  // Looked up the way Node does, as not every package lets its package.json be resolved.
  for (let dir = from; ; dir = path.dirname(dir)) {
    const at = path.join(dir, 'node_modules', name)
    if (existsSync(path.join(at, 'package.json'))) {
      const real = realpathSync(at)
      found.set(`${name}\n${real}`, { name, dir: real })
      return real
    }
    if (dir === path.dirname(dir)) throw new Error(`cannot find the package ${name}`)
  }
}

const output = await build({ root: web, logLevel: 'error', build: { write: false } })
for (const chunk of [output].flat().flatMap((o) => o.output)) {
  for (const id of chunk.moduleIds ?? []) {
    // Helpers the build tools put in: `\0vite/…`, `\0rolldown/…`.
    const helper = /^\0(vite|rolldown)\//.exec(id)?.[1]
    if (helper) {
      const vite = add('vite')
      if (helper === 'rolldown') add('rolldown', vite)
      continue
    }
    const at = id.lastIndexOf('node_modules/')
    if (at < 0) {
      if (id.startsWith('\0')) throw new Error(`a helper of an unknown tool is in the build: ${id.slice(1)}`)
      continue
    }
    const parts = id.slice(at + 'node_modules/'.length).split('/')
    const name = parts[0].startsWith('@') ? `${parts[0]}/${parts[1]}` : parts[0]
    const dir = id.slice(id.indexOf('/'), at) + `node_modules/${name}`
    found.set(`${name}\n${realpathSync(dir)}`, { name, dir: realpathSync(dir) })
  }
}

// Styles are not modules of the build: they are what the style sheet names.
const styles = readFileSync(path.join(web, 'src/index.css'), 'utf8')
for (const [, name] of styles.matchAll(/@(?:import|plugin) "([^./"][^"]*)"/g)) add(name)

const EMAIL = /\s*[<(]?[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}[>)]?/g

const mit = (holder) => {
  const shadcn = readFileSync(file, 'utf8')
  const from = shadcn.indexOf('Permission is hereby granted')
  const to = shadcn.indexOf('SOFTWARE.\n```', from)
  return `MIT License\n\nCopyright (c) ${holder}\n\n${shadcn.slice(from, to)}SOFTWARE.`
}

const groups = new Map()
const createPackage = createRequire(import.meta.url)
const list = [...found.values()]
  .map(({ name, dir }) => ({ name, dir, meta: createPackage(path.join(dir, 'package.json')) }))
  .sort((a, b) => (`${a.name} ${a.meta.version}` < `${b.name} ${b.meta.version}` ? -1 : 1))

for (const { name, dir, meta } of list) {
  let text = readdirSync(dir)
    .filter((f) => /^(licen[cs]e|copying|notice)/i.test(f))
    .sort()
    .map((f) => readFileSync(path.join(dir, f), 'utf8').replaceAll('\r\n', '\n').trim())
    .join('\n\n')
  // Vite's file goes on to list what Vite bundles for itself, none of which is here.
  if (name === 'vite') text = text.split('# Licenses of bundled dependencies')[0].replace('# Vite core license', '').trim()
  let note = ''
  if (!text) {
    const holder = typeof meta.author === 'string' ? meta.author : meta.author?.name
    if (meta.license !== 'MIT' || !holder) throw new Error(`${name} has no license file: add it by hand to this script`)
    text = mit(holder)
    note = `The package has no license file. Its \`package.json\` says MIT, author ${holder.replace(EMAIL, '')}. The standard MIT text:`
  }
  text = text.replace(EMAIL, '')
  const key = note + text.split(/\s+/).join(' ')
  if (!groups.has(key)) groups.set(key, { text, note, license: meta.license, who: [] })
  groups.get(key).who.push(`${name} ${meta.version}`)
}

const lines = [
  HEADING,
  '',
  'The built web UI (`web/dist`) holds code or styles from these packages. Packages that share one license text are listed together. Email addresses are left out of the texts. This part is written by `pnpm --filter web notices`.',
  '',
]
for (const { text, note, license, who } of groups.values()) {
  const more = who.length > 1 ? ` and ${who.length - 1} more` : ''
  const fence = text.includes('```') ? '````' : '```'
  lines.push(`### ${license}: ${who[0]}${more}`, '', ...who.map((w) => `- ${w}`), '')
  if (note) lines.push(note, '')
  lines.push(fence, text, fence, '')
}

const old = readFileSync(file, 'utf8')
const next = old.slice(0, old.indexOf(HEADING)) + lines.join('\n')

if (!process.argv.includes('--check')) {
  writeFileSync(file, next)
  console.log(`${list.length} packages listed`)
} else if (next !== old) {
  const entries = (s) => new Set(s.slice(s.indexOf(HEADING)).match(/^- .+$/gm))
  const [had, has] = [entries(old), entries(next)]
  for (const e of has) if (!had.has(e)) console.error(`not listed: ${e.slice(2)}`)
  for (const e of had) if (!has.has(e)) console.error(`listed but not in the build: ${e.slice(2)}`)
  console.error('THIRD-PARTY-NOTICES.md is out of date: run `pnpm --filter web notices`')
  process.exit(1)
}
