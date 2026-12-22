// Run after npm run build:server. No display, browser, or desktop runtime required.
import test from 'node:test'
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { readFile, readdir } from 'node:fs/promises'
import { resolve } from 'node:path'
import { tmpdir } from 'node:os'

const server = resolve(process.env.FASTLLM_HUB_SERVER ||
  'target/server/release/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''))

test('headless server embeds the desktop assets and shares one service across clients', {
  timeout: 25000,
}, async (t) => {
  const child = spawn(server, ['serve', '0'], {
    cwd: tmpdir(), windowsHide: true, stdio: ['ignore', 'pipe', 'inherit'],
    env: { ...process.env, DISPLAY: '', WAYLAND_DISPLAY: '' },
  })
  const lines = createInterface({ input: child.stdout })
  const exited = once(child, 'exit')
  t.after(async () => {
    lines.close()
    if (child.pid && child.exitCode === null) child.kill()
    if (child.pid) await exited
  })
  const line = await Promise.race([
    once(lines, 'line').then(([text]) => text),
    exited.then(() => { throw Error('server exited before startup') }),
  ])
  const url = line.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0]
  assert.ok(url, line)
  const config = JSON.parse(await readFile('desktop/tauri.conf.json', 'utf8'))
  const dist = resolve('desktop', config.build.frontendDist)
  const files = ['index.html', ...(await readdir(resolve(dist, 'assets'))).map((f) => 'assets/' + f)]
  for (const name of files) {
    const r = await fetch(url + (name === 'index.html' ? '' : name))
    assert.equal(r.status, 200, name)
    assert.deepEqual(Buffer.from(await r.arrayBuffer()), await readFile(resolve(dist, name)), name)
  }

  const client = (name) => async (method, params = {}) => {
    const r = await fetch(url + 'api/v1', {
      method: 'POST',
      headers: { Origin: new URL(url).origin, 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
      body: JSON.stringify({ version: 1, request_id: name, method, params }),
    })
    assert.equal(r.status, 200)
    const reply = await r.json()
    assert.equal(reply.request_id, name)
    assert.equal(reply.error, undefined)
    return reply.result
  }
  const a = client('client-a')
  const b = client('client-b')
  const hello = await a('hello')
  assert.equal(hello.live_execution, false)
  assert.equal(hello.inference, true)
  assert.equal(hello.mode, 'studio')
  assert.ok(hello.capabilities.includes('chat.send'))
  const studio = await b('studio.state')
  assert.equal(studio.engine.status, 'idle')
  assert.deepEqual(studio.models.map(m=>m.quant), ['NVFP4','FP8'])
  assert.ok(studio.models.every(m=>m.engine==='fastq4'))
  assert.ok(hello.capabilities.includes('metrics.recent'))
  assert.ok(Array.isArray((await a('metrics.recent')).samples))
  const { devices } = await b('catalog.inspect')
  const plan = await a('update.plan', { device: devices[0], selected: ['fastq4', 'fastnano'] })
  assert.equal(plan.bytes, 4457259)
  const job = await a('job.submit', { key: 'server-test', action: 'agent_draft' })
  assert.equal((await b('job.list'))[0].job_id, job.job_id)
  await b('job.cancel', { job_id: job.job_id })
  const { events } = await a('events.list', { after: 0 })
  assert.deepEqual(events.map((e) => e.status), ['waiting', 'cancelled'])
})
