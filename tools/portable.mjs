// Assemble the public entry points from the very same objects used by updates.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { zstdDecompressSync } from 'node:zlib'
import { fileDigest, linuxBundle } from './linux-bundle.mjs'

const digest = (data) => createHash('sha256').update(data).digest('hex')
const describe = (file) => ({ bytes: statSync(file).size, sha256: fileDigest(file) })

// Inspect the versioned Linux bundle without extracting or executing its programs.
export function studioFiles(file, version, media) {
  assert.match(version, /^\d+\.\d+\.\d+$/)
  return ['studio', 'studio-box.sh'].map((name) => {
    const entry = 'fastagent-' + version + '-linux-x86_64/bin/' + name
    const data = execFileSync('tar', ['-xOf', file, entry], { windowsHide: true, maxBuffer: 64 * 1024 * 1024 })
    assert.ok(data.length, 'empty archive member ' + entry)
    if (name === 'studio') {
      assert.ok(data.includes('FASTAGENT_HUB_INSTANCE'), 'missing Hub integration')
      if (media) {
        for (const field of ['FASTPLUGIN_NODE', 'FASTPLUGIN_CONFIG', 'FASTPLUGIN_CLI'])
          assert.ok(data.includes(field), 'missing Studio support for ' + field)
      }
    }
    return digest(data)
  })
}

// Inspect the ELF dynamic section without invoking a binary or using ldd.
export function linuxRequirements(pkg, entries, previous, rehearsal) {
  const supplied = new Set(pkg.files.map((file) => basename(file)))
  for (const id of pkg.requires ?? []) {
    const current = entries.find((p) => p.id === id)
    const names = current?.files.map((f) => basename(f)) ??
      previous?.packages.find((p) => p.id === id)?.files.map((f) => f.file)
    assert.ok(names, 'missing runtime ' + id)
    for (const name of names) supplied.add(name)
  }
  const required = new Set()
  let glibc = 0
  for (const path of pkg.files) {
    const name = basename(path)
    assert.ok(!/^(?:lib(?:cuda|c|m|pthread|dl|rt|resolv)\.so|ld-linux|libnvidia-)/.test(name), 'host-only library ' + name)
    if (rehearsal && readFileSync(path).subarray(0, 4).toString('hex') !== '7f454c46') continue
    const info = execFileSync('readelf', ['-WdV', '--', path], {
      encoding: 'utf8', env: { ...process.env, LC_ALL: 'C' }, windowsHide: true, maxBuffer: 16 * 1024 * 1024,
    })
    for (const [, lib] of info.matchAll(/\(NEEDED\).*?\[([^\]]+)\]/g)) {
      if (!supplied.has(lib) && !/^lib(?:c|m|pthread|dl|rt|resolv)\.so\./.test(lib)) required.add(lib)
    }
    for (const [, minor] of info.matchAll(/Name: GLIBC_2\.(\d+)/g)) glibc = Math.max(glibc, Number(minor))
  }
  if (glibc) required.add('glibc-2.' + glibc + '+')
  return [...required].sort()
}

export function linuxDistributions(options) {
  const prefix = 'fastllm-hub-linux-x86_64'
  if (!options || options.sms === undefined)
    return [{ os: 'linux', dir: prefix, sm: options?.sm }]
  const { sms } = options
  assert.ok(options.sm === undefined && Array.isArray(sms) && sms.length &&
    new Set(sms).size === sms.length, 'specify distinct linuxPortable.sms or a single sm')
  return sms.map((sm) => {
    assert.ok(Number.isSafeInteger(sm) && sm >= 70 && sm <= 999, 'invalid target SM')
    return { os: 'linux', dir: prefix + '-sm' + sm, sm }
  })
}

export function archives({ cfg, feed, output, temp, objects = output, key, rehearsal }) {
  const downloads = (feed.downloads ??= {})
  const asset = (name) => join(output, name)
  const linux = linuxDistributions(cfg.linuxPortable)
  // Reuse previously signed archives when renewing a snapshot.
  for (const [name, blob] of Object.entries(downloads)) {
    if (!cfg.renewOnly && cfg.linuxPortable && name.startsWith('fastllm-hub-linux-x86_64') &&
        !linux.some(({ dir }) => name === dir + '.tar.gz')) {
      delete downloads[name]
      continue
    }
    copyFileSync(join(cfg.previous, name), asset(name))
    assert.deepEqual(describe(asset(name)), blob, 'previous archive differs from signed catalog')
  }
  if (cfg.renewOnly) return
  const pins = JSON.parse(readFileSync('src/studio/agents.json', 'utf8')).find((a) => a.id === 'fastagent')
  for (const file of cfg.agentArchives ?? []) {
    const name = basename(file)
    const pin = pins.versions.find(([v]) => name === 'fastagent-' + v + '-linux-x86_64.tar.gz')
    assert.ok(pin && statSync(file).size <= 64 * 1024 * 1024, 'unknown FastAgent archive')
    copyFileSync(file, asset(name))
    const blob = describe(asset(name))
    assert.equal(blob.sha256, pin[1], 'FastAgent archive differs from Hub pin')
    assert.deepEqual(
      studioFiles(asset(name), pin[0], pins.fastplugin.includes(pin[0])),
      pins.files[pin[0]],
      'Studio files differ from Hub pins',
    )
    downloads[name] = blob
  }
  for (const { os, dir, sm } of [...linux, { os: 'windows', dir: 'fastllm-hub-windows-x64' }]) {
    const win = os === 'windows'
    const suffix = win ? '.exe' : ''
    const name = dir + (win ? '.zip' : '.tar.gz')
    const rebuild = (!win && cfg.linuxPortable) || cfg.entries.some((p) => {
      if (p.target.os !== os) return false
      if (!win && ['engine', 'runtime'].includes(p.kind)) return true
      return p.kind === 'application' && p.files.some((file) =>
        ['fastllm-hub' + suffix, 'fastllm-hub-desktop' + suffix].includes(basename(file)))
    })
    if (downloads[name] && !rebuild && !rehearsal &&
      digest(readFileSync(cfg.reviewedNotices)) === digest(readFileSync(join(cfg.previous, 'THIRD_PARTY_NOTICES.txt')))) continue
    const apps = feed.packages.filter((p) => p.kind === 'application' && p.target.os === os &&
      p.target.arch === 'x86_64' && p.target.cpu === 'baseline' && p.target.backend === 'cpu')
    const extract = (entry) => {
      const matches = apps.flatMap((p) => p.files.filter((f) => f.file === entry + suffix))
      assert.ok(matches.length <= 1, 'ambiguous portable entry ' + entry)
      if (!matches.length) return
      const { full, content } = matches[0]
      const raw = zstdDecompressSync(readFileSync(join(objects, full.sha256)), { maxOutputLength: content.bytes })
      assert.equal(digest(raw), content.sha256)
      const marker = key ? feed.channel + ':' + key : 'fastllm-portable-v1:' + feed.channel
      assert.ok(raw.includes(marker), 'rebuild ' + entry + ' for this distribution and channel')
      if (!win) assert.ok(!raw.includes('/ld-linux-') && !raw.includes('/ld-musl-'), 'build Linux Hub statically with musl')
      return raw
    }
    const cli = extract('fastllm-hub')
    if (!cli) {
      assert.ok(!win || !apps.some((p) => p.files.some((f) => f.file === 'fastllm-hub-desktop.exe')), 'include the Windows Hub CLI')
      continue
    }
    const folder = join(temp, dir)
    mkdirSync(folder)
    const git = (...args) => execFileSync('git', args, { cwd: folder, encoding: 'utf8', windowsHide: true }).trim()
    // Git records POSIX executable bits even when the release is assembled on Windows.
    if (win) git('init', '-q')
    const add = (file, data, executable = false) => {
      writeFileSync(join(folder, file), data, { flag: 'wx', mode: executable ? 0o755 : 0o644 })
      if (win) git('-c', 'core.autocrlf=false', 'add', '-f', executable ? '--chmod=+x' : '--chmod=-x', '--', file)
    }
    add('fastllm-hub' + suffix, cli, true)
    if (win) {
      const desktop = extract('fastllm-hub-desktop')
      assert.ok(desktop, 'include the Windows desktop package')
      add('FastLLM Hub.exe', desktop, true)
    }
    add('START.md', readFileSync('spec/PORTABLE.md'))
    if (rehearsal) add('REHEARSAL.txt', 'Internal preview only. Do not distribute.\n')
    else add('THIRD_PARTY_NOTICES.txt', readFileSync(cfg.reviewedNotices))
    if (win) git('archive', '--format=zip', '--prefix=' + dir + '/', '--output=' + asset(name), git('write-tree'))
    else linuxBundle({ folder, output, objects, feed, temp, options: { ...cfg.linuxPortable, sm }, archive: asset(name) })
    downloads[name] = describe(asset(name))
  }
  if (!Object.keys(downloads).length) delete feed.downloads
}
