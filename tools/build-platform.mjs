// Build on the target platform or with a preconfigured musl cross toolchain.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'

const [os, channel, publicKey, ...extra] = process.argv.slice(2)
if (extra.length || !['windows', 'linux'].includes(os) || !['stable', 'preview'].includes(channel))
  throw Error('node tools/build-platform.mjs windows|linux stable|preview [TRUSTED_PUBLIC_KEY]')
const key = publicKey === undefined ? null : readFileSync(publicKey, 'utf8').trim()
if (key !== null) assert.match(key, /^[a-f0-9]{64}$/)
const official = !key && os === 'linux' && channel === 'stable'
const trust = key ? channel + ':' + key : official ? 'fastllm-components-v1:stable' : 'fastllm-portable-v1:' + channel
const windows = os === 'windows'
const target = windows ? 'x86_64-pc-windows-msvc' : 'x86_64-unknown-linux-musl'
const root = resolve('.local', 'build-' + os)
const home = homedir()
const prefixes = [
  [process.cwd(), '/src/hub'],
  [resolve(process.env.CARGO_HOME || join(home, '.cargo')), '/src/cargo'],
  [resolve(process.env.RUSTUP_HOME || join(home, '.rustup')), '/src/rustup'],
  [home, '/src/user'],
].sort(([a], [b]) => a.length - b.length)
const env = { ...process.env }
delete env.FASTLLM_RELEASE_TRUST
env.FASTLLM_PORTABLE_CHANNEL = 'fastllm-portable-v1:' + channel
if (key || official) env.FASTLLM_RELEASE_TRUST = trust
delete env.FASTLLM_SIGNING_SEED_FILE
const existing = env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ?? env.RUSTFLAGS?.split(/\s+/).filter(Boolean) ?? []
env.CARGO_ENCODED_RUSTFLAGS = [
  ...existing,
  ...prefixes.map(([path, label]) => '--remap-path-prefix=' + path + '=' + label),
].join('\x1f')
assert.ok(readFileSync('dist/index.html').length, 'run npm run build first')
const uiVersion = JSON.parse(readFileSync('package.json', 'utf8')).version
const metadata = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--no-deps', '--format-version', '1',
], { env, encoding: 'utf8' }))
for (const name of ['fastllm-hub', 'fastllm-hub-desktop', 'fastllm-gateway']) {
  const pkg = metadata.packages.find((p) => p.name === name)
  assert.equal(pkg?.version, uiVersion, name + ' version differs from package.json')
}
execFileSync('cargo', [
  'build', '--locked', '--release', '--target', target, '--target-dir', root,
  '-p', 'fastllm-hub', '--features', 'fastllm-hub/web',
  ...(windows ? ['-p', 'fastllm-hub-desktop'] : []),
], { env, stdio: 'inherit', windowsHide: true })
for (const name of windows ? ['fastllm-hub.exe', 'fastllm-hub-desktop.exe'] : ['fastllm-hub']) {
  const path = join(root, target, 'release', name)
  const bytes = readFileSync(path)
  assert.ok(bytes.includes(trust), 'missing release channel or key in ' + name)
  for (const [prefix] of prefixes)
    assert.ok(!bytes.includes(prefix) && !bytes.includes(prefix.replaceAll('\\', '/')), 'local build path in ' + name)
  console.log(path)
}
