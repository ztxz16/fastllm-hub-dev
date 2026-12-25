// Assemble a self-contained, signed feed. Does not upload files or create tags.
import { execFileSync } from 'node:child_process'
import { createHash, randomBytes } from 'node:crypto'
import { tmpdir } from 'node:os'
import { resolve, join, basename } from 'node:path'
import {
  readFileSync,
  writeFileSync,
  mkdirSync,
  mkdtempSync,
  existsSync,
  statSync,
  lstatSync,
  copyFileSync,
  rmSync,
  readdirSync,
} from 'node:fs'
import assert from 'node:assert/strict'
const json = (f) => JSON.parse(readFileSync(f, 'utf8'))
const digest = (f) => createHash('sha256').update(readFileSync(f)).digest('hex')
const [file, path, flag] = process.argv.slice(2)
if (!file || !path || (flag && flag !== '--rehearse'))
  throw Error('node tools/release.mjs recipe.json NEW_DIR [--rehearse]')
const output = resolve(path),
  cfg = json(file),
  rehearsal = flag === '--rehearse'
const bin = resolve(
  process.env.FASTLLM_HUB_SERVER ||
    'target/release/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''),
)
const run = (...args) => execFileSync(bin, args.map(String), { encoding: 'utf8', windowsHide: true }).trim()
const channel = cfg.channel
assert.ok(['stable', 'preview'].includes(channel))
assert.ok(cfg.entries?.length)
const prev = cfg.previous ? resolve(cfg.previous) : null
const prevFeed = prev && join(prev, 'catalog.json')
if (rehearsal) assert.ok(channel === 'preview' && !prev, 'rehearsal uses a single isolated preview feed')
if (!rehearsal) {
  assert.ok(
    cfg.publicKey && process.env.FASTLLM_SIGNING_SEED_FILE,
    'provide a pinned public key and an external signing seed file',
  )
  assert.ok(
    cfg.reviewedNotices && statSync(cfg.reviewedNotices).isFile(),
    'attach reviewed third-party notices',
  )
  assert.equal(
    execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).trim(),
    '',
    'commit reviewed sources before packaging',
  )
  if (prev) {
    assert.ok(!existsSync(join(prev, 'INCOMPLETE')) && !existsSync(join(prev, 'REHEARSAL.txt')))
    run('verify', prevFeed, channel, cfg.publicKey, join(prev, 'catalog.sig'), cfg.minimumSequence || 1)
  } else
    assert.equal(
      cfg.initialRelease,
      true,
      'pass previous signed directory to preserve sequence and unchanged packages',
    )
}
assert.ok(!existsSync(output), 'select an empty new destination')
const temp = mkdtempSync(join(tmpdir(), 'fastllm-pack-'))
const catalog = join(output, 'catalog.json'),
  signature = join(output, 'catalog.sig')
const seed = rehearsal ? join(temp, 'seed') : resolve(process.env.FASTLLM_SIGNING_SEED_FILE)
try {
  if (rehearsal) writeFileSync(seed, randomBytes(32).toString('hex'), { flag: 'wx', mode: 0o600 })
  mkdirSync(output, { recursive: true })
  const packages = []
  for (const [i, e] of cfg.entries.entries()) {
    const { id, version, kind, target, source, files, requires = [] } = e
    assert.match(source, /^[a-f0-9]{40}$/)
    if (!rehearsal) {
      const git = (...args) => execFileSync('git', ['-C', e.repo, ...args], { encoding: 'utf8' }).trim()
      assert.equal(git('rev-parse', 'HEAD'), source)
      assert.equal(git('status', '--porcelain'), '')
      if (kind === 'engine' && target.os === 'linux') {
        const commands = json(e.compileCommands)
        assert.ok(Array.isArray(commands) && commands.length > 0, 'attach compile_commands.json')
        assert.ok(
          !commands.some((c) => /(?:-march|-mcpu|-mtune)=native\b/.test(c.command || c.arguments.join(' '))),
          'build portable CPU code with -DFASTLLM_PORTABLE=ON',
        )
      }
    }
    const list = []
    for (const item of files) {
      assert.ok(lstatSync(item).isFile())
      const name = basename(item)
      if (!rehearsal) {
        const data = readFileSync(item)
        if (kind !== 'models' && target.os === 'windows') assert.equal(data.subarray(0, 2).toString(), 'MZ')
        if (kind !== 'models' && target.os === 'linux')
          assert.equal(data.subarray(0, 4).toString('hex'), '7f454c46')
        if (kind === 'models') assert.equal(name, 'models.json')
        assert.notEqual(digest(item), digest(seed), 'signing material must remain outside the package')
        for (const marker of [
          '-----BEGIN PRIVATE KEY-----',
          '-----BEGIN OPENSSH PRIVATE KEY-----',
          'C:\\Users\\',
          '/home/' + (process.env.USER || 'builder') + '/',
          '/root/.cargo/',
        ]) {
          assert.ok(!data.includes(marker), 'review local path or private material in ' + name)
        }
      }
      assert.match(
        name,
        /^(?:models\.json|(?:fastq4|fastnano|fastmuse|fastdsv41|fastagent|fastllm-hub(?:-desktop)?|fastllm-gateway)(?:\.exe)?|lib[A-Za-z0-9_-]+\.so(?:\.\d+)*|[A-Za-z0-9_-]+\.dll)$/,
      )
      const base = e.base && join(e.base, name)
      const artifact = JSON.parse(
        run('pack', resolve(item), output, ...(base && existsSync(base) ? [resolve(base)] : [])),
      )
      assert.equal(artifact.content.sha256, digest(item))
      list.push(artifact)
    }
    const descriptor = join(temp, i + '.json')
    writeFileSync(
      descriptor,
      JSON.stringify({
        id,
        kind,
        version,
        source,
        requires,
        protocol: { min: 1, max: 1 },
        target,
        files: list,
      }),
    )
    packages.push(descriptor)
  }
  run(
    'compose',
    prevFeed || '-',
    channel,
    Math.floor(Date.now() / 1000) + (cfg.ttlDays || 14) * 86400,
    catalog,
    ...packages,
  )
  const feed = json(catalog)
  // Carry all unchanged blobs forward. A GitHub release is a complete snapshot.
  for (const p of feed.packages)
    for (const f of p.files)
      for (const blob of [f.full, ...f.deltas.map((d) => d.patch)]) {
        const to = join(output, blob.sha256)
        if (!existsSync(to) && prev) copyFileSync(join(prev, blob.sha256), to)
        assert.equal(statSync(to).size, blob.bytes)
        assert.equal(digest(to), blob.sha256)
      }
  const key = run('sign', catalog, channel, seed, signature)
  if (!rehearsal) assert.equal(key, readFileSync(cfg.publicKey, 'utf8').trim())
  const pk = join(output, 'public.key')
  writeFileSync(pk, key + '\n')
  run('verify', catalog, channel, pk, signature, feed.sequence)
  for (const p of feed.packages)
    run('stage', catalog, channel, pk, signature, feed.sequence, p.id, output, join(temp, 'staged-' + p.id))
  if (rehearsal)
    writeFileSync(
      join(output, 'REHEARSAL.txt'),
      'LOCAL REHEARSAL ONLY. Ephemeral test key. Source IDs are snapshot fingerprints, not release commits. Do not publish.\n',
    )
  else copyFileSync(cfg.reviewedNotices, join(output, 'THIRD_PARTY_NOTICES.txt'))
  const assets = readdirSync(output).sort()
  writeFileSync(
    join(output, 'SHA256SUMS'),
    assets.map((n) => digest(join(output, n)) + '  ' + n + '\n').join(''),
  )
  console.log(
    JSON.stringify({
      channel,
      sequence: feed.sequence,
      packages: feed.packages.map((p) => p.id),
      rehearsal,
      assets: assets.length + 1,
    }),
  )
} catch (e) {
  if (existsSync(output)) writeFileSync(join(output, 'INCOMPLETE'), 'Do not publish.\n')
  throw e
} finally {
  rmSync(temp, { recursive: true, force: true })
}
