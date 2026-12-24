// Run against a dedicated, idle local server. Only models passed after the URL
// are loaded. The others are inspected without starting CUDA.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'

const [base, ...load] = process.argv.slice(2)
assert.match(base ?? '', /^http:\/\/127\.0\.0\.1:\d+$/)
async function rpc(method, params = {}) {
  const reply = await fetch(base + '/api/v1', {
    method: 'POST',
    headers: { Origin: base, 'X-FastLLM-Hub': '1', 'content-type': 'application/json' },
    body: JSON.stringify({ version: 1, request_id: 'launch-test', method, params }),
  })
  assert.equal(reply.status, 200)
  const response = await reply.json()
  if (response.error) throw new Error(response.error)
  return response.result
}
async function preview(id, options) {
  const { plan_id } = await rpc('engine.plan', { id, options })
  for (let i = 0; i < 300; i++) {
    const p = await rpc('engine.plan.read', { id: plan_id })
    if (p.status === 'ready') return p
    await delay(150)
  }
  throw Error('launch preview timeout')
}
const initial = await rpc('studio.state')
assert.equal(initial.engine.status, 'idle')
assert.equal((await rpc('api.state')).enabled, false)
for (const m of initial.models.filter((m) => m.supported && m.status === 'installed')) {
  const id = m.id
  const p = await preview(id, { profile: 'agent', context: 16384, concurrency: 2, prefix_cache: 'on' })
  assert.equal(p.engine, m.engine)
  assert.equal(p.description.family, m.family)
  assert.ok(p.devices.length && p.devices.every((id) => p.hardware.some((g) => g.id === id)))
  for (const plan of p.plans) {
    assert.equal(plan.context, 16384)
    assert.equal(plan.concurrency, 2)
    assert.equal(plan.prefix_cache, true)
    assert.ok(plan.estimate_mib.peak <= p.gpu_mib)
    assert.ok(plan.estimate_mib.host <= p.host_mib)
  }
  if (id === 'fastmuse') {
    assert.deepEqual(p.description.protocols, ['chat/completions'])
    assert.equal(p.plans[0]?.kv, 'bf16')
    assert.equal(p.plans[0]?.precision, 'fp8')
    assert.equal(p.devices.length, 1)
    for (const options of [
      { parallel: 'tp' },
      { threshold: '0.2' },
      { context: p.max_context + 1 },
      { speculative: 'mtp' },
      { kv: 'fp8' },
      { concurrency: 65 },
      { draft_tokens: 8 },
    ])
      await assert.rejects(preview(id, options))
    const plain = await preview(id, { speculative: 'off', context: 16384 })
    assert.equal(plain.plans[0].speculative, 'off')
    assert.equal(plain.plans[0].estimate_mib.draft, 0)
  }
  const blocked = await preview(id, { gpu_mib: 1, context: Math.min(p.max_context, 262144), offload: 'deny' })
  assert.equal(blocked.plans.length, 0)
  assert.ok(blocked.gpu_short_mib > 0)
  await assert.rejects(rpc('engine.start', { id, plan_id: blocked.plan_id, candidate: 0 }))
  await assert.rejects(preview(id, { engine: 'invalid' }))
  await assert.rejects(preview(id, { concurrency: 129 }))
  await assert.rejects(preview(id, { speculative: 'off', draft_tokens: 1 }))
  await assert.rejects(preview(id, { devices: [p.devices[0], p.devices[0]] }))
  await assert.rejects(preview(id, { args: ['--port'] }))
  console.log('preview', id, p.plans.length, p.plans[0]?.mode, p.plans[0]?.estimate_mib.peak)
}
if (!load.length) process.exit(0)
await rpc('api.configure', { enabled: true })
try {
  const { key } = await rpc('api.key')
  async function api(route, body) {
    return fetch(base + '/v1/' + route, {
      method: body ? 'POST' : 'GET',
      headers: { Authorization: 'Bearer ' + key, 'content-type': 'application/json' },
      body: body && JSON.stringify(body),
    })
  }
  for (const id of load) {
    const p = await preview(id, { profile: 'agent', context: 16384, concurrency: 2, prefix_cache: 'on' })
    assert.ok(p.plans.length)
    const selected = { id, plan_id: p.plan_id, candidate: 0 }
    await rpc('engine.start', selected)
    let s
    for (let i = 0; i < 7200; i++) {
      s = await rpc('studio.state')
      assert.ok(!s.error, s.error)
      if (s.engine.status === 'ready') break
      await delay(500)
    }
    assert.equal(s.engine.status, 'ready')
    assert.equal(s.engine.id, id)
    assert.deepEqual(s.engine.plan, p.plans[0])
    assert.equal(s.engine.options.context, 16384)
    await assert.rejects(rpc('engine.start', selected))
    const caps = await (await api('capabilities')).json()
    assert.equal(caps.context, 16384)
    assert.equal(caps.prefix_cache, true)
    assert.equal(caps.max_concurrent_requests, 2)
    assert.equal(caps.engine_max_concurrent_requests, 2)
    async function stream(i) {
      const r = await api('chat/completions', {
        model: id,
        messages: [{ role: 'user', content: 'List the integers from ' + i + ' through 500 one by one.' }],
        temperature: 0,
        max_tokens: 256,
        stream: true,
      })
      const body = await r.text()
      if (r.ok) assert.match(body, /\[DONE\]/)
      return r.status
    }
    const both = Promise.all([stream(1), stream(2)])
    try {
      for (let i = 0; i < 200; i++) {
        if ((await rpc('api.state')).active === 2) break
        await delay(10)
      }
      assert.equal((await rpc('api.state')).active, 2)
      await assert.rejects(rpc('engine.stop', { id }), /请求/)
      assert.equal(await stream(3), 429)
    } finally {
      assert.deepEqual(await both, [200, 200])
    }
    assert.equal((await rpc('api.state')).active, 0)
    assert.equal((await rpc('studio.state')).engine.pid, s.engine.pid)
    console.log('ready', id, s.engine.device, s.engine.loaded_ms, 'ms, two streams and overload OK')
  }
} finally {
  await rpc('api.configure', { enabled: false })
  const { engine } = await rpc('studio.state')
  if (load.includes(engine.id)) await rpc('engine.stop', { id: engine.id })
}
