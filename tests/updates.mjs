import test from 'node:test'
import assert from 'node:assert/strict'
import { createHash, randomBytes } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync, mkdtempSync, rmSync, mkdirSync, copyFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'

test('signed offline upgrade, pin, corruption, replay, expiry and rollback', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'hub-update-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const file = (name) => join(dir, name)
  const hub = resolve(
    process.env.FASTLLM_HUB_SERVER ||
      'target/debug/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''),
  )
  const run = (...args) =>
    execFileSync(hub, args, {
      encoding: 'utf8',
      cwd: dir,
      stdio: 'pipe',
      env: { ...process.env, FASTLLM_HUB_HOME: file('home') },
    }).trim()
  const update = (...args) => run('update', ...args)
  const original = JSON.parse(readFileSync('src/studio/models.json', 'utf8'))
  const seed = file('seed')
  writeFileSync(seed, randomBytes(32).toString('hex'), { mode: 0o600 })
  mkdirSync(file('objects'))
  const publish = (seq, ver, extra = '') => {
    original[0].intro = 'edition ' + ver + extra
    writeFileSync(file('models.json'), JSON.stringify(original))
    const artifact = JSON.parse(run('pack', 'models.json', 'objects'))
    const entry = {
      id: 'models',
      version: ver,
      kind: 'models',
      source: 'a'.repeat(40),
      target: { os: 'linux', arch: 'x86_64', backend: 'cpu', cpu: 'baseline', sm: 0, driver: 0 },
      protocol: { min: 1, max: 1 },
      requires: [],
      files: [artifact],
    }
    const catalog = {
      schema: 1,
      channel: 'preview',
      sequence: seq,
      expires: Math.floor(Date.now() / 1000) + 3600,
      packages: [entry],
    }
    const data = JSON.stringify(catalog)
    writeFileSync(file('catalog.json'), data)
    rmSync(file('catalog.sig'), { force: true })
    const key = run('sign', 'catalog.json', 'preview', 'seed', 'catalog.sig')
    writeFileSync(file('public.key'), key)
    return {
      data,
      signature: readFileSync(file('catalog.sig')),
      blob: file('objects/' + artifact.full.sha256),
    }
  }
  const one = publish(1, '0.1.0')
  const feed = file('feed')
  mkdirSync(feed)
  for (const name of ['catalog.json', 'catalog.sig', 'public.key']) copyFileSync(file(name), join(feed, name))
  const hash = JSON.parse(one.data).packages[0].files[0].full.sha256
  copyFileSync(one.blob, join(feed, hash))
  writeFileSync(join(feed, 'THIRD_PARTY_NOTICES.txt'), 'fixture\n')
  writeFileSync(join(feed, 'SHA256SUMS'), readdirSync(feed).sort().map((name) =>
    createHash('sha256').update(readFileSync(join(feed, name))).digest('hex') + '  ' + name + '\n',
  ).join(''))
  const mirror = () => execFileSync(process.execPath, ['tools/mirror.mjs', feed, file('public.key')], {
    env: { ...process.env, FASTLLM_HUB_SERVER: hub }, stdio: 'pipe', encoding: 'utf8',
  })
  assert.equal(JSON.parse(mirror()).status, 'verified locally')
  writeFileSync(join(feed, 'REHEARSAL.txt'), 'test')
  assert.throws(mirror, /refusing REHEARSAL/)
  rmSync(join(feed, 'REHEARSAL.txt'))
  writeFileSync(join(feed, hash), 'corrupt')
  assert.throws(mirror, /corrupt release object/)
  update('init', 'stable', 'public.key')
  const status = () => JSON.parse(update('status'))
  assert.equal(status().github, 'ztxz16/fastllm-hub')
  assert.equal(status().modelscope, 'huangyuyang/fastllm-hub')
  update('init', 'preview', 'public.key', 'example/release')
  assert.equal(status().modelscope, null)
  update('init', 'preview', 'public.key', 'example/release', 'example/mirror')
  assert.equal(status().modelscope, 'example/mirror')
  assert.throws(() => update('init', 'preview', 'public.key', 'a/../b'))
  update('offline', 'preview', 'public.key', dir)
  assert.equal(status().github, null)
  assert.equal(status().modelscope, null)
  assert.throws(() => update('install', 'models'))
  writeFileSync(file('catalog.json'), one.data + ' ')
  assert.throws(() => update('check'))
  writeFileSync(file('catalog.json'), one.data)
  const checked = JSON.parse(update('check')).result
  assert.equal(checked.origin, '离线目录')
  assert.equal(checked.available[0].name, 'models')
  update('install', 'models')
  const current = () => JSON.parse(readFileSync(update('path', 'models'), 'utf8'))[0].intro
  assert.equal(current(), 'edition 0.1.0')
  update('pin', 'models')
  publish(1, '0.2.0')
  assert.throws(() => update('check'))
  const two = publish(2, '0.2.0')
  update('check')
  assert.throws(() => update('install', 'models'))
  update('unpin', 'models')
  const valid = readFileSync(two.blob)
  writeFileSync(two.blob, Buffer.alloc(valid.length))
  assert.throws(() => update('install', 'models'))
  assert.equal(current(), 'edition 0.1.0')
  writeFileSync(two.blob, valid)
  update('install', 'models')
  assert.equal(current(), 'edition 0.2.0')
  // Repair must retain 0.1.0 as the rollback target.
  writeFileSync(update('path', 'models'), 'corrupt')
  assert.throws(() => update('path', 'models'))
  update('install', 'models')
  assert.equal(current(), 'edition 0.2.0')
  writeFileSync(file('catalog.json'), one.data)
  writeFileSync(file('catalog.sig'), one.signature)
  assert.throws(() => update('check'))
  update('pin', 'models')
  assert.throws(() => update('rollback', 'models'))
  update('unpin', 'models')
  update('rollback', 'models')
  assert.equal(current(), 'edition 0.1.0')
  assert.throws(() => run('verify', 'catalog.json', 'stable', 'public.key', 'catalog.sig', '1'))
  writeFileSync(file('expired.json'), JSON.stringify({ ...JSON.parse(one.data), expires: 1 }))
  assert.throws(() => run('sign', 'expired.json', 'preview', 'seed', 'expired.sig'))
})
