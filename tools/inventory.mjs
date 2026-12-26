// Review input only. The lockfiles cover build dependencies and optional targets too.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync } from 'node:fs'
import { resolve, join, basename } from 'node:path'
import { createHash } from 'node:crypto'
import assert from 'node:assert/strict'
const [destination, ...roots] = process.argv.slice(2)
if (!destination) throw Error('node tools/inventory.mjs NEW_DIRECTORY [REPOSITORY ...]')
assert(!existsSync(destination))
mkdirSync(destination, { recursive: true })
const summary = {
  schema: 1,
  scope: 'Build, optional and runtime dependencies. Review distribution terms manually.',
  repositories: [],
  rust: [],
  npm: [],
}
const texts = new Map()
function capture(file) {
  const bytes = readFileSync(file)
  const digest = createHash('sha256').update(bytes).digest('hex')
  if (!texts.has(digest)) texts.set(digest, bytes.toString('utf8'))
  return digest
}
for (const repo of [process.cwd(), ...roots]) {
  const name = basename(resolve(repo))
  const git = (...args) =>
    execFileSync('git', ['-C', repo, ...args], { encoding: 'utf8', maxBuffer: 8 * 1024 * 1024 }).trim()
  const files = git('ls-files', '--cached', '--others', '--exclude-standard', '-z')
    .split('\0')
    .filter(Boolean)
  const notices = files.filter((f) => /(^|\/)(license|notice|copying|copyright|third[-_]party)([.\-_][\w.\-]+)?$/i.test(f))
  summary.repositories.push({
    name,
    base: git('rev-parse', 'HEAD'),
    modified: !!git('status', '--porcelain'),
    notices: notices.map((file) => ({ file, text: capture(join(repo, file)) })),
  })
  for (const lock of files.filter((f) => /(^|\/)Cargo.lock$/.test(f))) {
    const path = join(repo, lock)
    const registry = process.env.CARGO_HOME && join(process.env.CARGO_HOME, 'registry', 'src')
    const registries =
      registry && existsSync(registry) ? readdirSync(registry).map((f) => join(registry, f)) : []
    for (const raw of readFileSync(path, 'utf8').split('[[package]]').slice(1)) {
      const field = (k) => raw.match(new RegExp('^' + k + ' = "([^"]+)"', 'm'))?.[1]
      if (!field('source')) continue
      const mod = field('name'),
        version = field('version'),
        dir = registries
          .map((r) => join(r, mod + '-' + version))
          .find((d) => existsSync(join(d, 'Cargo.toml')))
      const pkg = dir ? readFileSync(join(dir, 'Cargo.toml'), 'utf8') : ''
      const license = pkg.match(/^license = "([^"]+)"/m)?.[1] ?? null
      summary.rust.push({ repo: name, lock, name: mod, version, checksum: field('checksum'), license })
    }
  }
  if (files.includes('package-lock.json')) {
    for (const [name, v] of Object.entries(
      JSON.parse(readFileSync(join(repo, 'package-lock.json'), 'utf8')).packages,
    )) {
      if (!name) continue
      summary.npm.push({
        name: name.split('node_modules/').at(-1),
        version: v.version,
        dev: !!v.dev,
        license: v.license ?? null,
        integrity: v.integrity,
      })
    }
  }
}
writeFileSync(join(destination, 'inventory.json'), JSON.stringify(summary, null, 2) + '\n')
writeFileSync(
  join(destination, 'repository-notices.txt'),
  Array.from(texts, ([hash, s]) => 'SHA256 ' + hash + '\n\n' + s + '\n').join('\n'),
)
console.log(
  'repositories',
  summary.repositories.length,
  'notice texts',
  texts.size,
  'Rust',
  summary.rust.length,
  'npm',
  summary.npm.length,
)
