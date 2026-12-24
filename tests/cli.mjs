// Run only on a dedicated Linux test node. Uses a private data directory and
// ephemeral port. No download is started, and no existing service is managed.
import { strict as assert } from 'node:assert'
import { spawn, spawnSync } from 'node:child_process'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { once } from 'node:events'
import { setTimeout as delay } from 'node:timers/promises'

const bin = process.env.FASTLLM_HUB_SERVER || './fastllm-hub'
const home = await mkdtemp(join(tmpdir(), 'fh-cli-'))
const env = { ...process.env, FASTLLM_HUB_HOME: home, FASTLLM_HUB_AGENT_HOME: '' }
const targets = [
  ['qwen4', 'fastq4', env.FASTLLM_HUB_FASTQ4, env.FASTLLM_HUB_QWEN4_DIR],
  ['qwen4-fp8', 'fastq4-fp8', env.FASTLLM_HUB_FASTQ4, env.FASTLLM_HUB_QWEN4_FP8_DIR],
  ['nano', 'fastnano', env.FASTLLM_HUB_FASTNANO, env.FASTLLM_HUB_FASTNANO_DIR],
  ['muse', 'fastmuse', env.FASTLLM_HUB_FASTMUSE, env.FASTLLM_HUB_FASTMUSE_DIR],
  ['deepseek-v41', 'fastdsv41', env.FASTLLM_HUB_FASTDSV41, env.FASTLLM_HUB_FASTDSV41_DIR],
].filter(([, , program, dir]) => program && dir)
function exec(file, args, fail = false, childEnv = env) {
  const r = spawnSync(file, args, { encoding: 'utf8', env: childEnv, timeout: 180000 })
  assert.ifError(r.error)
  assert.equal(r.signal, null)
  assert.equal(r.status === 0, !fail, r.stderr)
  if (!fail) return JSON.parse(r.stdout)
}
const hub = (...args) => exec(bin, [...args, '--json'])
const dry = ['--dry-run', '--context', '64K', '--concurrency', '4']
let child
try {
  assert.ok(
    targets.some(([alias]) => alias === 'qwen4'),
    'requires Qwen4 NVFP4',
  )
  for (const [alias, id, program, dir] of targets) {
    const preview = hub('serve', alias, ...dry)
    if (id === 'fastmuse') {
      const withoutDraft = { ...env, FASTLLM_HUB_FASTQ4_DFLASH_DIR: dir }
      delete withoutDraft.FASTLLM_HUB_FASTMUSE_DFLASH_DIR
      const plain = exec(bin, ['serve', alias, '--dry-run', '--json'], false, withoutDraft)
      assert.equal(plain.plans[0].speculative, 'off')
      assert.equal(plain.draft_limit, 0)
      assert.equal(exec(program, [dir, ...dry], false, withoutDraft).draft_limit, 0)
      exec(program, [dir, ...dry], true, { ...env, FASTLLM_HUB_FASTMUSE_DFLASH_DIR: dir })
      for (const args of [
        ['--parallel', 'tp'],
        ['--draft-tokens', '8'],
        ['--kv', 'fp16'],
        ['--concurrency', '65'],
      ]) {
        exec(bin, ['serve', alias, '--dry-run', ...args], true)
      }
      exec(bin, ['serve', alias, '--dry-run', '--speculative', 'dflash2'], true, withoutDraft)
    }
    const direct = exec(program, [dir, ...dry])
    const byPath = hub('serve', dir, ...dry)
    assert.ok(preview.plans.length)
    assert.deepEqual(byPath.plans, preview.plans)
    assert.deepEqual(direct.devices, preview.devices)
    assert.deepEqual(direct.plans, preview.plans)
    for (const [i, line] of preview.commands.entries()) {
      const [name, ...args] = line.split(' ')
      assert.equal(name, 'fastllm-hub')
      assert.deepEqual(hub(...args, '--dry-run').plans[0], preview.plans[i])
    }
    exec(program, [dir, '--dry-run', '--devices', '1,1'], true)
    exec(program, [dir, ...dry, '--context', '1M'], true)
    console.log(id, preview.devices, preview.plans.length, 'CLI, native, path, copied plans matched')
  }
  const args = ['serve', 'qwen4', '--context', '16K', '--concurrency', '2', '--port', '0', '--json']
  child = spawn(bin, args, { env, stdio: ['ignore', 'pipe', 'inherit'] })
  let raw = ''
  for await (const chunk of child.stdout.iterator({ destroyOnReturn: false })) {
    raw += chunk
    if (raw.includes('\n')) break
  }
  assert.ok(raw, 'service did not start')
  const { port, engine } = JSON.parse(raw)
  const cli = (...args) => hub(...args, '--connect', String(port))
  assert.ok(port)
  const base = 'http://127.0.0.1:' + port
  async function rpc(method, params = {}) {
    const r = await fetch(base + '/api/v1', {
      method: 'POST',
      headers: { 'X-FastLLM-Hub': '1', 'content-type': 'application/json', Origin: base },
      body: JSON.stringify({ version: 1, request_id: crypto.randomUUID(), method, params }),
    })
    assert.equal(r.status, 200)
    const reply = await r.json()
    assert.ok(!reply.error, reply.error)
    return reply.result
  }
  assert.equal(cli('ps').pid, engine.pid)
  assert.ok(cli('list').some((m) => m.id === 'fastq4' && m.status === 'installed'))
  assert.equal(cli('pull', 'qwen4').status, 'installed')
  const { key } = cli('api-key')
  assert.ok(key)
  assert.equal((await fetch(base + '/v1/models')).status, 401)
  assert.equal(
    (await fetch(base + '/v1/models', { headers: { Authorization: 'Bearer ' + key } })).status,
    200,
  )
  const preset = { id: 'fastq4', name: '对话', options: { profile: 'chat', context: 8192 } }
  await rpc('preset.save', preset)
  assert.deepEqual(cli('preset', 'list', 'qwen4').presets, [preset])
  const planned = cli('run', 'qwen4', '--preset', preset.name, '--context', '16K', '--dry-run')
  assert.equal(planned.plans[0].context, 16384)
  assert.equal(cli('ps').pid, engine.pid)
  cli('preset', 'delete', preset.name)
  cli('preset', 'save', 'my-agent')
  exec(bin, ['preset', 'save', 'my-agent', '--connect', String(port)], true)
  assert.deepEqual((await rpc('preset.list')).presets[0].options, engine.options)
  const turn = cli('run', 'qwen4', '--prompt', 'Reply with 42', '--max-tokens', '64')
  assert.ok(turn.done && turn.tokens)
  assert.equal(cli('ps').pid, engine.pid)
  const stats = cli('bench')
  assert.ok(stats.done && stats.decode_tps > 0 && stats.prompt > 0)
  console.log(
    'auth, presets, chat, bench OK',
    stats.first_us / 1000,
    'ms',
    stats.decode_tps.toFixed(1),
    'tok/s',
  )
  for (const alias of process.argv.slice(2)) {
    const loaded = cli('run', alias, '--context', '16K', '--concurrency', '2')
    assert.equal(loaded.status, 'ready')
    assert.equal(loaded.id, targets.find((t) => t[0] === alias)[1])
    const reply = cli('run', alias, '--prompt', 'Reply with 42', '--max-tokens', '64')
    assert.ok(reply.tokens && reply.done)
    console.log('switch', alias, loaded.loaded_ms, 'ms', reply.tokens, 'tokens')
  }
  cli('stop')
  for (let i = 0; i < 100 && cli('ps').status !== 'idle'; ++i) await delay(150)
  assert.equal(cli('ps').status, 'idle')
  console.log('stop OK')
} finally {
  if (child && child.exitCode === null && !child.signalCode) {
    const done = once(child, 'exit')
    child.kill('SIGTERM')
    await done
  }
  await rm(home, { recursive: true, force: true })
}
