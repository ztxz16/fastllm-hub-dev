// Mirror the exact assets of a signed GitHub release. No signing key is needed.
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
if (!input || !key || extra.length || (mode && mode !== '--push'))
  throw Error('node tools/mirror.mjs SIGNED_DIR TRUSTED_PUBLIC_KEY [--push]')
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
const raw = read(src('catalog.json'))
const { channel, sequence, packages, downloads = {} } = JSON.parse(raw)
assert.ok(['stable', 'preview'].includes(channel))
assert.ok(Number.isSafeInteger(sequence) && sequence > 0)
const verify = (dir) => execFileSync(
  hub,
  ['verify', join(dir, 'catalog.json'), channel, resolve(key), join(dir, 'catalog.sig'), String(sequence)],
  { windowsHide: true },
)
verify(input)
assert.ok(read(src('public.key')).trim() === read(key).trim(), 'public key mismatch')
const objects = new Map()
for (const p of packages)
  for (const f of p.files)
    for (const b of [f.full, ...f.deltas.map((d) => d.patch)]) objects.set(b.sha256, b.bytes)
const metadata = ['catalog.json', 'catalog.sig', 'public.key', 'THIRD_PARTY_NOTICES.txt', 'SHA256SUMS']
assert.deepEqual(files, [...metadata, ...objects.keys(), ...Object.keys(downloads)].sort(), 'unexpected or missing release assets')

const work = mkdtempSync(join(tmpdir(), 'hub-mirror-'))
const git = (...args) => execFileSync('git', args, {
  cwd: work, windowsHide: true, encoding: 'utf8', env: { ...process.env, GIT_LFS_SKIP_SMUDGE: '1' },
}).trim()
try {
  if (mode) git('clone', '--depth=1', '--single-branch', '--branch', 'master', remote, '.')
  else git('init', '-b', 'master')
  git('lfs', 'install', '--local')
  const dest = join(work, channel)
  const dst = (name) => join(dest, name)
  if (existsSync(dest)) {
    assert.ok(lstatSync(dest).isDirectory() && lstatSync(dst('catalog.json')).isFile())
    const previous = JSON.parse(read(dst('catalog.json')))
    assert.ok(previous.channel === channel && Number.isSafeInteger(previous.sequence))
    assert.ok(
      sequence > previous.sequence ||
        (sequence === previous.sequence && raw === read(dst('catalog.json')) &&
          read(src('SHA256SUMS')) === read(dst('SHA256SUMS'))),
      'refusing older or conflicting mirror snapshot',
    )
    // Only the selected channel in this disposable clone is replaced.
    git('rm', '-r', '--', channel)
  }
  mkdirSync(dest)
  // Hash-named objects have no file extensions. Keep signed metadata byte-exact
  // even on Windows, and store only the compressed objects in LFS.
  writeFileSync(
    dst('.gitattributes'),
    '* -text -filter -diff -merge\n' + ['?'.repeat(64), '*.zip', '*.tar.gz'].map((pattern) => pattern + ' filter=lfs diff=lfs merge=lfs -text\n').join(''),
  )
  let sums = ''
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
    sums += digest + '  ' + name + '\n'
  }
  assert.ok(sums === read(dst('SHA256SUMS')), 'release checksums differ')
  assert.ok(raw === read(dst('catalog.json')), 'catalog changed during staging')
  assert.equal(read(dst('public.key')).trim(), read(key).trim())
  verify(dest)
  git('add', '-f', '--', channel)
  for (const name of [...objects.keys(), ...Object.keys(downloads)]) {
    const pointer = git('show', ':' + channel + '/' + name)
    assert.ok(pointer.includes('oid sha256:' + (downloads[name]?.sha256 ?? name) + '\n'), 'Git LFS pointer mismatch')
  }
  let status = 'verified locally'
  if (mode) {
    if (git('diff', '--cached', '--name-only')) {
      git('commit', '-m', 'Mirror FastLLM Hub ' + channel + ' #' + sequence)
      git('push', 'origin', 'HEAD:refs/heads/master')
      status = 'pushed'
    } else status = 'already mirrored'
  }
  console.log(JSON.stringify({ channel, sequence, assets: files.length, status }))
} finally {
  rmSync(work, { recursive: true, force: true })
}
