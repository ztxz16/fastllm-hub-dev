// Expand a Linux release build into installable Hub packages. A CUDA image
// inside a multi-image library is not necessarily a Launch v1 target.
import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

const read = (file) => JSON.parse(readFileSync(file, 'utf8'))
const digest = (file) => createHash('sha256').update(readFileSync(file)).digest('hex')

export function groups(spec, targets) {
  assert.equal(spec.schema, 1)
  assert.match(spec.engine, /^fast[a-z0-9-]+$/)
  assert.ok(Array.isArray(targets) && targets.length, 'empty SM list')
  const sms = [...new Set(targets)].sort((a, b) => a - b)
  for (const sm of sms) {
    assert.ok(Number.isSafeInteger(sm) && sm >= 70 && spec.targets[sm],
      spec.engine + ' does not declare SM' + sm)
  }
  if (spec.primary) {
    assert.ok(sms.includes(spec.primary), 'include primary SM' + spec.primary)
    return [{ sm: spec.primary, images: sms }]
  }
  return sms.map((sm) => ({ sm, images: [sm] }))
}

export function engineEntries({ repo, root, runtime, version, source, driver, sms, requires = [] }) {
  const manifest = join(repo, 'acceptance.json')
  const spec = read(manifest)
  const { engine, family, library } = spec
  if (library) assert.match(library, /^(?:[\w-]+\/)*lib[\w-]+\.so$/)
  const targets = sms ?? (spec.primary && Object.keys(spec.targets).length === 1
    ? [spec.primary]
    : read(join(runtime, 'acceptance', 'default-sms.json')).targets)
  return groups(spec, targets).map(({ sm, images }) => {
    const dir = join(root, engine, 'sm' + images.join('-'))
    const exe = join(dir, engine)
    const files = library ? [exe, join(dir, library)] : [exe]
    const exeHash = digest(exe)
    const imageHash = library ? digest(files[1]) : exeHash
    for (const target of images) {
      const path = join(root, 'reports', engine, 'sm' + target, 'report.json')
      const report = read(path)
      const valid = report.schema === 1 && report.result === 'PASS' && report.platform === 'Linux' &&
        report.sm === target && report.profile === spec.targets[target] && report.engine === engine &&
        report.manifest === digest(manifest) && report.exe_sha256 === exeHash && report.image_sha256 === imageHash &&
        report.description?.schema === 1 && report.description.engine === engine &&
        report.description.family === family && report.description.sm === sm &&
        ['config', 'image', 'contract'].every((id) => report.checks?.[id]?.status === 'PASS')
      assert.ok(valid, 'missing, failed or stale CUDA image acceptance: ' + path)
    }
    const minDriver = typeof driver === 'number' ? driver : driver?.[sm] ?? driver?.default
    assert.ok(Number.isSafeInteger(minDriver) && minDriver > 0, 'set minimum driver for SM' + sm)
    return {
      id: engine + '-linux-x86_64-sm' + sm, kind: 'engine', repo, source, version, files,
      compileCommands: join(dir, 'compile_commands.json'),
      target: { os: 'linux', arch: 'x86_64', backend: 'cuda', cpu: 'baseline', sm, driver: minDriver },
      requires: Array.isArray(requires) ? requires : requires[sm] ?? requires.default ?? [],
    }
  })
}
