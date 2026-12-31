// Assemble portable archives or a signed component feed. No uploads or tags.
import { execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { fileDigest as digest } from './linux-bundle.mjs'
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
import { archives, linuxDistributions, linuxRequirements } from './portable.mjs'
import { engineEntries } from './engine-images.mjs'
const json = (f) => JSON.parse(readFileSync(f, 'utf8'))
const [file, path, flag, ...extra] = process.argv.slice(2)
if (!file || !path || extra.length || (flag && !['--rehearse', '--if-due'].includes(flag)))
  throw Error('node tools/release.mjs recipe.json NEW_DIR [--rehearse | --if-due]')
const output = resolve(path),
  cfg = json(file),
  rehearsal = flag === '--rehearse'
const portable = cfg.distribution === 'portable'
const linuxOnly = portable && cfg.platforms?.length === 1 && cfg.platforms[0] === 'linux'
if (cfg.platforms !== undefined) {
  assert.ok(portable && Array.isArray(cfg.platforms) && (linuxOnly ||
    (cfg.platforms.length === 2 && cfg.platforms[0] === 'linux' && cfg.platforms[1] === 'windows')),
    'expected portable platforms ["linux"] or ["linux","windows"]')
  if (linuxOnly) assert.ok(cfg.entries.every(e => e.target.os === 'linux'), 'unexpected non-Linux entry')
}
assert.ok(cfg.distribution === undefined || portable, 'unknown distribution mode')
if (portable) {
  assert.ok(!cfg.publicKey && !cfg.testSeed && !cfg.previous && !cfg.renewOnly &&
    !process.env.FASTLLM_SIGNING_SEED_FILE, 'portable packages do not use component signing settings')
  assert.ok(cfg.linuxPortable, 'portable distribution requires the Linux bundle recipe')
}
const bin = resolve(
  process.env.FASTLLM_HUB_SERVER ||
    'target/release/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''),
)
const run = (...args) => execFileSync(bin, args.map(String), { encoding: 'utf8', windowsHide: true }).trim()
const channel = cfg.channel
assert.ok(['stable', 'preview'].includes(channel))
if (cfg.engineBuilds) {
  assert.ok(!cfg.renewOnly && Array.isArray(cfg.engineBuilds) && cfg.engineBuilds.length)
  cfg.entries = [...(cfg.entries ?? []), ...cfg.engineBuilds.flatMap(engineEntries)]
}
assert.ok(Array.isArray(cfg.entries) && (cfg.renewOnly ? !cfg.entries.length : cfg.entries.length))
const days = cfg.ttlDays ?? (channel === 'stable' ? 90 : 14)
assert.ok(Number.isSafeInteger(days) && days > 0 && days <= 365)
const expires = Math.floor(Date.now() / 1000) + days * 86400
const prev = cfg.previous ? resolve(cfg.previous) : null
const prevFeed = prev && join(prev, 'catalog.json')
if (rehearsal) {
  assert.ok(channel === 'preview' && !prev, 'rehearsal uses a single isolated preview feed')
  assert.ok(!process.env.FASTLLM_SIGNING_SEED_FILE, 'unset the production signing seed before rehearsing')
}
if (cfg.renewOnly) {
  assert.ok(prev && !rehearsal && !cfg.agentArchives?.length && cfg.minimumSequence > 0)
  assert.match(cfg.lastPublishedSha256, /^[a-f0-9]{64}$/)
}
if (flag === '--if-due') {
  assert.ok(cfg.renewOnly && days > 7, 'use a renewal recipe with ttlDays > 7')
  assert.equal(digest(prevFeed), cfg.lastPublishedSha256)
  const last = json(prevFeed)
  if (last.expires > Date.now() / 1000 + 7 * 86400) {
    run('verify', prevFeed, channel, cfg.publicKey, join(prev, 'catalog.sig'), cfg.minimumSequence)
    console.log(JSON.stringify({ channel, status: 'not due', expires: last.expires }))
    process.exit(0)
  }
}
if (!rehearsal) {
  if (!portable) assert.ok(
    cfg.publicKey && process.env.FASTLLM_SIGNING_SEED_FILE,
    'provide a pinned public key and an external signing seed file',
  )
  assert.ok(cfg.reviewedNotices && lstatSync(cfg.reviewedNotices).isFile(), 'attach reviewed third-party notices')
  const notices = readFileSync(cfg.reviewedNotices, 'utf8')
  assert.ok(notices.trim(), 'empty third-party notices')
  assert.ok(!/^(?:INTERNAL ONLY\. )?UNREVIEWED\b/im.test(notices), 'notices still marked as a draft')
  if (portable && notices.includes('THIRD_PARTY_SOURCES.tar.gz')) {
    assert.ok(cfg.correspondingSource && lstatSync(cfg.correspondingSource).isFile() &&
      statSync(cfg.correspondingSource).size > 0, 'attach the source archive referenced by the notices')
  }
  assert.equal(
    execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }).trim(),
    '',
    'commit reviewed sources before packaging',
  )
  if (prev) {
    assert.ok(!existsSync(join(prev, 'INCOMPLETE')) && !existsSync(join(prev, 'REHEARSAL.txt')))
    if (!cfg.renewOnly) run('verify', prevFeed, channel, cfg.publicKey, join(prev, 'catalog.sig'), cfg.minimumSequence || 1)
    else assert.equal(digest(cfg.reviewedNotices), digest(join(prev, 'THIRD_PARTY_NOTICES.txt')))
  } else
    assert.equal(
      cfg.initialRelease,
      true,
      'pass previous signed directory to preserve sequence and unchanged packages',
    )
}
assert.ok(!existsSync(output), 'select an empty new destination')
const temp = mkdtempSync(join(tmpdir(), 'fastllm-pack-'))
const catalog = join(portable ? temp : output, 'catalog.json'),
  signature = join(output, 'catalog.sig')
const seed = portable ? null : rehearsal
  ? (cfg.testSeed ? resolve(cfg.testSeed) : join(temp, 'seed'))
  : resolve(process.env.FASTLLM_SIGNING_SEED_FILE)
const work = portable ? temp : output
try {
  if (seed && rehearsal && !cfg.testSeed) writeFileSync(seed, randomBytes(32).toString('hex'), { flag: 'wx', mode: 0o600 })
  if (!rehearsal) assert.ok(!cfg.testSeed)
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
        if (seed) assert.notEqual(digest(item), digest(seed), 'signing material must remain outside the package')
        for (const marker of [
          '-----BEGIN PRIVATE KEY-----',
          '-----BEGIN OPENSSH PRIVATE KEY-----',
          'C:\\Users\\',
          'C:/Users/',
          '/home/' + (process.env.USER || 'builder') + '/',
          '/root/.cargo/',
        ]) {
          assert.ok(!data.includes(marker), 'review local path or private material in ' + name)
        }
      }
      assert.match(
        name,
        /^(?:models\.json|(?:fastq4|fastnano|fastmuse|fastdsv41|fasthy4flash|fastqwenimage|fasth3image|fasth3|fastmagi2|fastnomas|fastagent|fastllm-hub(?:-desktop)?|fastllm-gateway)(?:\.exe)?|lib[A-Za-z0-9_-]+\.so(?:\.\d+)*|[A-Za-z0-9_-]+\.dll)$/,
      )
      const base = e.base && join(e.base, name)
      const artifact = JSON.parse(
        run('pack', resolve(item), work, ...(base && existsSync(base) ? [resolve(base)] : [])),
      )
      assert.equal(artifact.content.sha256, digest(item))
      list.push(artifact)
    }
    const descriptor = join(temp, i + '.json')
    const libraries = target.os === 'linux' && (kind === 'engine' || kind === 'runtime')
      ? linuxRequirements(e, cfg.entries, prevFeed && json(prevFeed), rehearsal) : []
    writeFileSync(
      descriptor,
      JSON.stringify({
        id,
        kind,
        version,
        source,
        requires,
        system_libraries: libraries,
        protocol: { min: 1, max: 1 },
        target,
        files: list,
      }),
    )
    packages.push(descriptor)
  }
  if (cfg.renewOnly)
    run('renew', prevFeed, channel, cfg.publicKey, join(prev, 'catalog.sig'), cfg.minimumSequence, cfg.lastPublishedSha256, expires, catalog)
  else run('compose', prevFeed || '-', channel, expires, catalog, ...packages)
  const feed = json(catalog)
  // Carry all unchanged blobs forward. A GitHub release is a complete snapshot.
  for (const p of feed.packages)
    for (const f of p.files)
      for (const blob of [f.full, ...f.deltas.map((d) => d.patch)]) {
        const to = join(work, blob.sha256)
        if (!existsSync(to) && prev) copyFileSync(join(prev, blob.sha256), to)
        assert.equal(statSync(to).size, blob.bytes)
        assert.equal(digest(to), blob.sha256)
      }
  if (portable || (cfg.publicKey && (!rehearsal || cfg.testSeed))) {
    const key = portable ? null : readFileSync(cfg.publicKey, 'utf8').trim()
    archives({ cfg, feed, output, temp, objects: work, key, rehearsal })
    if (!rehearsal && !cfg.renewOnly && channel === 'stable') {
      const linux = linuxDistributions(cfg.linuxPortable).map(({ dir }) => dir + '.tar.gz')
      for (const name of linuxOnly ? linux : ['fastllm-hub-windows-x64.zip', ...linux])
        assert.ok(feed.downloads?.[name], 'stable requires the portable entry point ' + name)
      if (cfg.entries.some((p) => p.files.some((f) => basename(f) === 'fastllm-hub')) || !prev) {
        const agent = json('src/studio/agents.json').find((a) => a.id === 'fastagent')
        const [version, sha] = agent.versions[0]
        assert.equal(feed.downloads['fastagent-' + version + '-linux-x86_64.tar.gz']?.sha256, sha,
          'stable requires the current FastAgent Studio bundle')
      }
    }
    writeFileSync(catalog, JSON.stringify(feed, null, 2) + '\n')
  } else assert.ok(!cfg.agentArchives?.length && !cfg.testSeed, 'provide the rehearsal public key')
  if (portable) {
    run('check', catalog)
    const version = json('package.json').version
    assert.ok(feed.packages.filter((p) => p.kind === 'application').every((p) => p.version === version),
      'portable Hub version differs from package.json')
    for (const { dir } of linuxDistributions(cfg.linuxPortable))
      assert.ok(feed.downloads?.[dir + '.tar.gz'], 'missing portable archive ' + dir)
    writeFileSync(join(output, 'portable.json'), JSON.stringify({
      schema: 1, channel, version, downloads: feed.downloads,
    }, null, 2) + '\n', { flag: 'wx' })
  } else {
    const key = run('sign', catalog, channel, seed, signature)
    if (!rehearsal || cfg.testSeed) assert.equal(key, readFileSync(cfg.publicKey, 'utf8').trim())
    const pk = join(output, 'public.key')
    writeFileSync(pk, key + '\n')
    run('verify', catalog, channel, pk, signature, feed.sequence)
    for (const p of feed.packages)
      run('stage', catalog, channel, pk, signature, feed.sequence, p.id, output, join(temp, 'staged-' + p.id))
  }
  if (rehearsal)
    writeFileSync(
      join(output, 'REHEARSAL.txt'),
      'LOCAL REHEARSAL ONLY. Do not publish.\n',
    )
  else {
    copyFileSync(cfg.reviewedNotices, join(output, 'THIRD_PARTY_NOTICES.txt'))
    if (portable && cfg.correspondingSource)
      copyFileSync(cfg.correspondingSource, join(output, 'THIRD_PARTY_SOURCES.tar.gz'))
  }
  const assets = readdirSync(output).sort()
  writeFileSync(
    join(output, 'SHA256SUMS'),
    assets.map((n) => digest(join(output, n)) + '  ' + n + '\n').join(''),
  )
  console.log(
    JSON.stringify({
      channel,
      ...(portable ? { distribution: 'portable', version: json('package.json').version } : {
        sequence: feed.sequence,
        expires: new Date(feed.expires * 1000).toISOString(),
        catalogSha256: digest(catalog),
      }),
      downloads: Object.keys(feed.downloads ?? {}),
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
