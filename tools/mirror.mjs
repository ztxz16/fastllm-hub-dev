// Keep standalone archives separate from component inventories.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync, createReadStream, existsSync, lstatSync, mkdirSync, mkdtempSync,
  readFileSync, readdirSync, rmSync, writeFileSync,
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'

const [input, key, mode, ...extra] = process.argv.slice(2)
const portable = key === '--portable'
const components = key === '--components'
const signed = !portable && !components
if (!input || !key || extra.length || (mode && mode !== '--push'))
  throw Error('node tools/mirror.mjs DIRECTORY (--portable | --components | TRUSTED_PUBLIC_KEY) [--push]')
const remote = 'https://www.modelscope.cn/huangyuyang/fastllm-hub.git'
const hub = resolve(
  process.env.FASTLLM_HUB_SERVER ||
    'target/release/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''),
)
const read = (file) => readFileSync(file, 'utf8')
const src = (name) => join(input, name)
const files = readdirSync(input).sort()
for (const name of files) {
  assert.ok(lstatSync(src(name)).isFile(), 'only regular files allowed')
  assert.ok(!['REHEARSAL.txt', 'INCOMPLETE'].includes(name), 'refusing ' + name)
}
const index = portable ? 'portable.json' : 'catalog.json'
const raw = read(src(index))
const { schema, channel, sequence, packages = [], downloads = {}, version } = JSON.parse(raw)
assert.ok(['stable', 'preview'].includes(channel))
const target = portable ? 'portable-' + channel : channel
const versionParts = (value) => {
  assert.match(value, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/)
  return value.split('.').map(BigInt)
}
if (portable) {
  versionParts(version)
  assert.ok(schema === 1 && !packages.length && Object.keys(downloads).length)
  for (const [name, blob] of Object.entries(downloads)) {
    assert.match(name, /^(fastllm-hub-windows-x64\.zip|fastllm-hub-linux-x86_64\.tar\.xz|fastllm-hub-linux-x86_64(?:-sm(?:[7-9]\d|[1-9]\d\d))?\.tar\.gz|fastagent-\d+\.\d+\.\d+-linux-x86_64\.tar\.gz)$/)
    assert.match(blob.sha256, /^[0-9a-f]{64}$/)
    assert.ok(Number.isSafeInteger(blob.bytes) && blob.bytes > 0 && blob.bytes < 2 ** 31)
  }
} else assert.ok(Number.isSafeInteger(sequence) && sequence > 0)
const verify = (dir) => execFileSync(
  hub,
  ['verify', join(dir, 'catalog.json'), channel, resolve(key), join(dir, 'catalog.sig'), String(sequence)],
  { windowsHide: true },
)
if (components) {
  assert(channel === 'stable' && packages.length && !Object.keys(downloads).length)
  assert(Number.isSafeInteger(JSON.parse(raw).expires) && JSON.parse(raw).expires > Date.now() / 1000)
  execFileSync(hub, ['check', src(index)], { windowsHide: true })
} else if (signed) {
  verify(input)
  assert.ok(read(src('public.key')).trim() === read(key).trim(), 'public key mismatch')
}
const objects = new Map()
for (const p of packages)
  for (const f of p.files)
    for (const b of [f.full, ...f.deltas.map((d) => d.patch)]) objects.set(b.sha256, b.bytes)
const metadata = [index, ...(signed ? ['catalog.sig', 'public.key'] : []), 'THIRD_PARTY_NOTICES.txt', 'SHA256SUMS']
const sourceArchive = 'THIRD_PARTY_SOURCES.tar.gz'
if (files.includes(sourceArchive) || read(src('THIRD_PARTY_NOTICES.txt')).includes(sourceArchive))
  metadata.push(sourceArchive)
assert.deepEqual(files, [...metadata, ...objects.keys(), ...Object.keys(downloads)].sort(), 'unexpected or missing release assets')

const work = mkdtempSync(join(tmpdir(), 'hub-mirror-'))
const git = (...args) => execFileSync('git', args, {
  cwd: work, windowsHide: true, encoding: 'utf8', env: { ...process.env, GIT_LFS_SKIP_SMUDGE: '1' },
}).trim()
try {
  if (mode) git('clone', '--depth=1', '--single-branch', '--branch', 'master', remote, '.')
  else git('init', '-b', 'master')
  git('lfs', 'install', '--local')
  const dest = join(work, target)
  const dst = (name) => join(dest, name)
  if (existsSync(dest)) {
    assert.ok(lstatSync(dest).isDirectory() && lstatSync(dst(index)).isFile())
    const previous = JSON.parse(read(dst(index)))
    assert.ok(previous.channel === channel)
    let newer
    if (portable) {
      const old = versionParts(previous.version)
      const parts = versionParts(version)
      const i = parts.findIndex((v, n) => v !== old[n])
      newer = i >= 0 && parts[i] > old[i]
    } else {
      assert.ok(Number.isSafeInteger(previous.sequence))
      newer = sequence > previous.sequence
    }
    assert.ok(
      newer ||
        (raw === read(dst(index)) &&
          read(src('SHA256SUMS')) === read(dst('SHA256SUMS'))),
      'refusing older or conflicting mirror snapshot',
    )
    // Only the selected channel in this disposable clone is replaced.
    git('rm', '-r', '--', target)
  }
  mkdirSync(dest)
  // Hash-named objects have no file extensions. Keep signed metadata byte-exact
  // even on Windows, and store only the compressed objects in LFS.
  writeFileSync(
    dst('.gitattributes'),
    '* -text -filter -diff -merge\n' + ['?'.repeat(64), '*.zip', '*.tar.gz', '*.tar.xz'].map((pattern) => pattern + ' filter=lfs diff=lfs merge=lfs -text\n').join(''),
  )
  let sums = ''
  const lfs = new Map()
  for (const name of files) {
    copyFileSync(src(name), dst(name))
    if (name === 'SHA256SUMS') continue
    const hash = createHash('sha256')
    for await (const chunk of createReadStream(dst(name))) hash.update(chunk)
    const digest = hash.digest('hex')
    if (objects.has(name)) {
      assert.equal(digest, name, 'corrupt release object')
      assert.equal(lstatSync(dst(name)).size, objects.get(name))
    }
    if (downloads[name]) {
      assert.equal(digest, downloads[name].sha256, 'corrupt installer or agent archive')
      assert.equal(lstatSync(dst(name)).size, downloads[name].bytes)
    }
    if (name === sourceArchive || objects.has(name) || downloads[name]) lfs.set(name, digest)
    sums += digest + '  ' + name + '\n'
  }
  assert.ok(sums === read(dst('SHA256SUMS')), 'release checksums differ')
  assert.ok(raw === read(dst(index)), 'catalog changed during staging')
  if (signed) {
    assert.equal(read(dst('public.key')).trim(), read(key).trim())
    verify(dest)
  }
  git('add', '-f', '--', target)
  for (const [name, digest] of lfs) {
    const pointer = git('show', ':' + target + '/' + name)
    assert.ok(pointer.includes('oid sha256:' + digest + '\n'), 'Git LFS pointer mismatch')
  }
  let status = 'verified locally'
  if (mode) {
    if (git('diff', '--cached', '--name-only')) {
      git('commit', '-m', 'Mirror FastLLM Hub ' + target + ' ' + (portable ? version : '#' + sequence))
      git('push', 'origin', 'HEAD:refs/heads/master')
      status = 'pushed'
    } else status = 'already mirrored'
  }
  console.log(JSON.stringify({ channel, sequence, assets: files.length, status }))
} finally {
  rmSync(work, { recursive: true, force: true })
}
