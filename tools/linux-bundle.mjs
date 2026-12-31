// Offline Linux distribution. Never copy a live Hub data or Agent home into a release.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  chmodSync,
  closeSync,
  copyFileSync,
  cpSync,
  linkSync,
  lstatSync,
  mkdirSync,
  openSync,
  readFileSync,
  readSync,
  statSync,
  readdirSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'
import { zstdDecompressSync } from 'node:zlib'

export function fileDigest(file) {
  const hash = createHash('sha256')
  const buf = Buffer.allocUnsafe(1024 * 1024)
  const fd = openSync(file, 'r')
  try {
    for (let n; (n = readSync(fd, buf, 0, buf.length, null));) hash.update(buf.subarray(0, n))
    return hash.digest('hex')
  } finally {
    closeSync(fd)
  }
}

const json = (p) => JSON.parse(readFileSync(p, 'utf8'))
function directory(path, mode = 0o755) {
  mkdirSync(path, { recursive: true })
  chmodSync(path, mode)
  return path
}

function copy(from, to, mode = 0o644) {
  assert.ok(lstatSync(from).isFile(), 'expected a regular file: ' + from)
  copyFileSync(from, to)
  chmodSync(to, mode)
}

function agents(folder, options, output, temp) {
  const pins = json('src/studio/agents.json')
  const root = directory(join(folder, 'agents'), 0o711)
  directory(join(root, 'jobs'), 0o711)
  const cache = directory(join(root, 'cache'), 0o711)
  const node = directory(join(root, 'node'))
  const bin = directory(join(node, 'bin'))
  const src = resolve(options.node)
  const exe = join(bin, 'node')
  copy(join(src, 'bin/node'), exe, 0o755)
  assert.equal(fileDigest(exe), options.nodeSha256, 'wrong Node.js binary')
  assert.equal(readFileSync(exe).subarray(0, 4).toString('hex'), '7f454c46')
  const npm = 'lib/node_modules/npm'
  const npmRoot = directory(join(root, 'installer'))
  cpSync(join(src, npm), join(npmRoot, 'npm'), { recursive: true, verbatimSymlinks: true })
  copy(join(src, 'LICENSE'), join(node, 'LICENSE'))
  const env = {
    PATH: bin + ':/usr/bin:/bin',
    HOME: directory(join(temp, 'npm-home'), 0o700),
    npm_config_update_notifier: 'false',
    npm_config_logs_max: '0',
  }
  const [major, minor] = execFileSync(exe, ['-p', 'process.versions.node'], { env, encoding: 'utf8' })
    .split('.')
    .map(Number)
  assert.ok(major > 22 || (major === 22 && minor >= 16), 'Node.js 22.16+ required')
  const base = directory(join(root, 'packages'))
  for (const agent of pins) {
    const [version, integrity] = agent.versions[0]
    const pkg = directory(join(directory(join(base, agent.id)), version))
    if (agent.id === 'fastagent') {
      const name = 'fastagent-' + version + '-linux-x86_64.tar.gz'
      const file = join(output, name)
      assert.equal(fileDigest(file), integrity, 'FastAgent package does not match the pinned version')
      copy(file, join(cache, name))
      const target = directory(join(pkg, 'bin'))
      for (const [i, entry] of ['studio', 'studio-box.sh'].entries()) {
        const data = execFileSync('tar', ['-xOf', file, name.slice(0, -7) + '/bin/' + entry], {
          maxBuffer: 64 << 20,
        })
        assert.equal(createHash('sha256').update(data).digest('hex'), agent.files[version][i])
        writeFileSync(join(target, entry), data, { mode: 0o755, flag: 'wx' })
        chmodSync(join(target, entry), 0o755)
      }
      continue
    }
    // Reconstruct from the reviewed lockfile, never take installed node_modules, .npmrc or user data.
    const file = join(options.locks, agent.id, version, 'package-lock.json')
    assert.equal(fileDigest(file), options.lockSha256[agent.id], 'wrong lockfile for ' + agent.id)
    const lock = json(file)
    const requested = version + (agent.suffix || '')
    const key = 'node_modules/' + agent.package
    assert.equal(lock.packages[key].integrity, integrity)
    assert.equal(lock.packages[key].version, requested)
    assert.deepEqual(lock.packages[''].dependencies, { [agent.package]: requested })
    for (const [id, item] of Object.entries(lock.packages)) {
      if (!id) continue
      assert.ok(
        id.startsWith('node_modules/') &&
          !id.includes('..') &&
          /^https:\/\/registry\.npmjs\.org\/[\w@./+%-]+$/.test(item.resolved) &&
          /^sha512-/.test(item.integrity),
        'unsupported npm lock entry ' + id,
      )
    }
    writeFileSync(join(pkg, 'package.json'), JSON.stringify({ dependencies: lock.packages[''].dependencies }))
    copy(file, join(pkg, 'package-lock.json'))
    execFileSync(
      exe,
      [
        join(npmRoot, 'npm/bin/npm-cli.js'),
        'ci',
        '--ignore-scripts',
        '--no-audit',
        '--no-fund',
        '--omit=dev',
        ...(options.npmCache ? ['--offline', '--cache', resolve(options.npmCache)] : []),
      ],
      { cwd: pkg, env, stdio: 'inherit' },
    )
    assert.ok(statSync(join(pkg, key, agent.entry)).size > 0, 'missing ' + agent.id)
    // Keep the runtime and its licenses, omit build-time source maps.
    for (const entry of readdirSync(pkg, { recursive: true, withFileTypes: true })) {
      if (entry.isFile() && /\.(?:[cm]?js|css|d\.ts)\.map$/.test(entry.name))
        unlinkSync(join(entry.parentPath, entry.name))
    }
  }
}

function engineSet(root, objects, feed, sm, libraries) {
  const engines = [
    'fastq4',
    'fastnano',
    'fastmuse',
    // The DeepSeek Hub launch protocol is currently implemented only for SM120.
    ...(sm === 120 ? ['fastdsv41'] : []),
    'fasthy4flash',
    ...json('src/studio/plugins.json')
      .filter((p) => p.engine !== 'fastmagi2' || sm >= 80)
      .map((p) => p.engine),
  ]
  const shared = directory(join(root, 'lib'))
  const written = new Map()
  const restore = (dir, f, exec) => {
    const path = join(dir, f.file)
    if (written.has(path)) {
      assert.equal(written.get(path), f.content.sha256, 'runtime library collision ' + f.file)
      return
    }
    // Keep loader paths private to each SM. Tar preserves hard links for identical runtime files.
    if (dir === shared) {
      const source = libraries.get(f.content.sha256)
      if (source) {
        linkSync(source, path)
        written.set(path, f.content.sha256)
        return
      }
      libraries.set(f.content.sha256, path)
    }
    const bytes = zstdDecompressSync(readFileSync(join(objects, f.full.sha256)), {
      maxOutputLength: f.content.bytes,
    })
    assert.equal(bytes.length, f.content.bytes)
    assert.equal(createHash('sha256').update(bytes).digest('hex'), f.content.sha256)
    assert.equal(bytes.subarray(0, 4).toString('hex'), '7f454c46', f.file)
    writeFileSync(path, bytes, { flag: 'wx' })
    chmodSync(path, exec ? 0o755 : dir === shared ? 0o444 : 0o644)
    written.set(path, f.content.sha256)
  }
  const selected = []
  const builds = {}
  const runtimes = {}
  for (const id of engines) {
    const matches = feed.packages.filter(
      (p) =>
        p.kind === 'engine' &&
        p.target.os === 'linux' &&
        p.target.arch === 'x86_64' &&
        p.target.cpu === 'baseline' &&
        p.target.backend === 'cuda' &&
        p.target.sm === sm &&
        p.files.some((f) => f.file === id),
    )
    assert.equal(matches.length, 1, 'expected one Linux package for ' + id + ' on SM' + sm)
    const p = matches[0]
    const dir = directory(join(root, id))
    for (const f of p.files) restore(dir, f, f.file === id)
    for (const dep of p.requires) {
      const lib = feed.packages.find((q) => q.kind === 'runtime' && q.id === dep)
      assert.ok(lib && lib.target.os === p.target.os && lib.target.arch === p.target.arch &&
        (!lib.target.sm || lib.target.sm === sm), 'missing or incompatible runtime ' + dep)
      for (const f of lib.files) {
        restore(shared, f, false)
        runtimes[f.file] = f.content
      }
    }
    selected.push(p.id)
    builds[id] = {
      package: p.id,
      version: p.version,
      source: p.source,
      files: Object.fromEntries(p.files.map((f) => [f.file, f.content])),
    }
  }
  for (const file of written.keys()) {
    const needed = execFileSync('readelf', ['-Wd', '--', file], {
      encoding: 'utf8',
      env: { ...process.env, LC_ALL: 'C' },
    })
    for (const [, lib] of needed.matchAll(/\(NEEDED\).*?\[([^\]]+)\]/g)) {
      if (/^(?:lib(?:c|m|dl|pthread|rt|resolv|stdc\+\+|gcc_s|z|cuda)\.so\.|ld-linux)/.test(lib)) continue
      assert.ok(
        written.has(join(dirname(file), lib)) || written.has(join(shared, lib)),
        'missing ' + lib + ' for ' + basename(file),
      )
    }
  }
  writeFileSync(join(root, '.portable'), JSON.stringify({ sm, packages: selected, builds, runtimes }) + '\n')
}

export function linuxBundle({ folder, output, objects = output, feed, temp, options, archive }) {
  assert.equal(process.platform, 'linux', 'assemble the full Linux distribution on Linux')
  const root = directory(join(folder, 'engines'))
  const libraries = new Map()
  for (const sm of options.sms)
    engineSet(directory(join(root, 'sm' + sm)), objects, feed, sm, libraries)
  writeFileSync(join(root, '.portable'), JSON.stringify({
    schema: 2, sms: options.sms, models: options.modelsVersion ?? json('package.json').version,
    hub: json('package.json').version,
    fastagent: json('src/studio/agents.json').find(a => a.id === 'fastagent').versions[0][0],
  }) + '\n')
  agents(folder, options, output, temp)
  // The isolated Agent user must be able to traverse packages even with a restrictive build umask.
  chmodSync(folder, 0o755)
  chmodSync(join(folder, 'fastllm-hub'), 0o755)
  execFileSync('chmod', [
    '-R',
    'u+rwX,go+rX,go-w',
    join(folder, 'agents/node'),
    join(folder, 'agents/installer'),
    join(folder, 'agents/packages'),
  ])
  execFileSync('tar', [
    '--sort=name',
    '--mtime=@0',
    '--owner=0',
    '--group=0',
    '--numeric-owner',
    '--exclude=.git',
    '-I',
    'xz -T8 -6 --block-size=96MiB',
    '-cf',
    resolve(archive),
    '-C',
    temp,
    basename(folder),
  ])
}
