import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import Ajv from 'ajv'

const json = (p) => JSON.parse(readFileSync(new URL('../' + p, import.meta.url), 'utf8'))
const ajv = new Ajv()
const catalog = ajv.compile(json('spec/catalog.v1.schema.json'))
const request = ajv.compile(json('spec/request.v1.schema.json'))

test('agent tasks accept catalog IDs and text only', () => {
  const valid = (method, params) => request({ version: 1, request_id: 'agent-test', method, params })
  const adapters = json('src/studio/agents.json')
  assert.deepEqual(
    adapters.map((a) => a.id),
    ['fastagent', 'codex', 'dsh', 'opencode'],
  )
  assert.ok(valid('agent.state', {}))
  assert.ok(valid('agent.web.open', { model: 'fastq4', version: '0.3.0-rc.4' }))
  assert.ok(!valid('agent.web.open', { model: 'fastq4', version: '0.3.0-rc.4', port: 1234 }))
  assert.ok(valid('agent.web.close', { id: 'test' }))
  assert.ok(valid('agent.cancel', { id: 'job-1' }))
  assert.ok(valid('agent.read', { id: 'job-1' }))
  for (const a of adapters) {
    for (const [version, hash] of a.versions) {
      assert.match(hash, a.id === 'fastagent' ? /^[0-9a-f]{64}$/ : /^sha512-[A-Za-z0-9+/]{86}==$/)
      const choice = { agent: a.id, version }
      assert.ok(valid('agent.install', choice))
      assert.ok(valid('agent.select', choice))
      assert.ok(!valid('agent.install', { ...choice, url: 'other' }))
      const run = { ...choice, model: 'fastq4', prompt: 'review' }
      if (a.id === 'fastagent') {
        assert.equal(a.files[version].length, 2)
        for (const file of a.files[version]) assert.match(file, /^[0-9a-f]{64}$/)
        assert.ok(valid('agent.web.open', { ...choice, model: 'fastq4' }))
        assert.ok(!valid('agent.run', run))
        continue
      }
      assert.ok(valid('agent.run', run))
      const thread = '01a2a234-28bb-7ae1-8175-6715fafcab21'
      assert.equal(valid('agent.run', { ...run, thread }), a.id === 'codex')
      assert.ok(!valid('agent.run', { ...run, thread, history: [{ user: 'one', assistant: 'two' }] }))
      assert.ok(!valid('agent.run', { ...run, thread: 'other' }))
      assert.ok(valid('agent.run', { ...run, history: [{ user: 'first', assistant: 'answer' }] }))
      assert.ok(!valid('agent.run', { ...run, history: [{ system: 'bad', assistant: 'answer' }] }))
      for (const extra of [{ agent: 'other' }, { prompt: ' ' }, { cwd: 'src' }, { args: [] }]) {
        assert.ok(!valid('agent.run', { ...run, ...extra }))
      }
    }
  }
})

test('local model, engine and chat controls share the v1 envelope', () => {
  const valid = (method, params) => request({ version: 1, request_id: 'studio', method, params })
  const id = 'fastq4'
  assert.ok(valid('studio.state', {}))
  assert.ok(valid('metrics.recent', {}))
  for (const m of ['api.state', 'api.rotate', 'api.key']) assert.ok(valid(m, {}))
  assert.ok(valid('api.configure', { enabled: true }))
  assert.ok(!valid('api.configure', { enabled: true, url: 'other' }))
  assert.ok(valid('bench.run', { id: 'fastq4' }))
  assert.ok(!valid('bench.run', { id: 'fastq4', prompt: 'other' }))
  assert.ok(!valid('engine.start', { id, context: 4096, cpu: true }))
  for (const method of ['model.download', 'model.pause', 'engine.stop', 'chat.read', 'chat.cancel']) {
    assert.ok(valid(method, { id }))
    assert.ok(!valid(method, { id, path: 'other' }))
  }
  assert.ok(valid('engine.start', { id, context: 4096 }))
  assert.ok(valid('preset.list', {}))
  assert.ok(valid('preset.list', { id }))
  const preset = { id, name: '16 GiB 混推', options: { context: 65536, gpu_mib: 16384, concurrency: 2 } }
  assert.ok(valid('preset.save', preset))
  assert.ok(valid('preset.save', { ...preset, replace: true }))
  assert.ok(valid('preset.delete', { id, name: preset.name }))
  assert.ok(!valid('preset.delete', preset))
  assert.ok(!valid('preset.save', { ...preset, name: '' }))
  assert.ok(valid('engine.plan', { id }))
  assert.ok(
    valid('engine.plan', {
      id: 'fastmuse',
      options: { engine: 'fastmuse', kv: 'bf16', precision: 'fp8', speculative: 'dflash2', draft_tokens: 7 },
    }),
  )
  assert.ok(
    valid('engine.plan', {
      id,
      options: {
        profile: 'agent',
        context: 262144,
        concurrency: 2,
        devices: [6, 7],
        threshold: '0.2',
        speculative: 'mtp',
      },
    }),
  )
  for (const options of [
    { args: ['--port'] },
    { context: 1 },
    { devices: [2, 2] },
    { parallel: 'dp' },
    { sm: 120 },
    { concurrency: 129 },
    { offload: 'true' },
  ]) {
    assert.ok(!valid('engine.plan', { id, options }))
    assert.ok(!valid('preset.save', { ...preset, options }))
  }
  assert.ok(valid('engine.plan.read', { id: 'preview' }))
  assert.ok(valid('engine.start', { id, plan_id: 'preview', candidate: 0 }))
  assert.ok(!valid('engine.start', { id, plan_id: 'preview', candidate: 3 }))
  assert.ok(!valid('engine.start', { id, plan_id: 'preview', candidate: 0, context: 4096 }))
  assert.ok(!valid('engine.start', { id, context: 0 }))
  const turn = { id, messages: [{ role: 'user', content: '你好' }], temperature: 0, max_tokens: 32 }
  assert.ok(valid('chat.send', turn))
  assert.ok(!valid('chat.send', { ...turn, messages: [] }))
  assert.ok(!valid('chat.send', { ...turn, temperature: 3 }))
})

test('v1 fixture catalog validates and rejects bad shapes', () => {
  const feed = json('examples/catalog.json')
  assert.ok(catalog(feed), JSON.stringify(catalog.errors))
  assert.ok(!catalog({ ...feed, schema: 2 }))
  feed.packages[0].files[0].file = '../lib.so'
  assert.ok(!catalog(feed))
})
test('engine repository can deliver an individual package', () => {
  const feed = json('examples/catalog.json')
  const replacement = json('examples/fastq4-next.json')
  const i = feed.packages.findIndex((p) => p.id === replacement.id)
  assert.ok(i >= 0)
  feed.packages[i] = replacement
  assert.ok(catalog(feed), JSON.stringify(catalog.errors))
})
test('planner fixtures and extension requests validate', () => {
  for (const path of ['device', 'device-sm75']) {
    const device = json('examples/' + path + '.json')
    assert.ok(
      request({
        version: 1,
        request_id: 'r1',
        method: 'update.plan',
        params: { device, selected: ['fastnano'] },
      }),
    )
  }
  for (const path of ['agent', 'cua']) {
    const example = json('examples/' + path + '.json')
    assert.ok(request(example), JSON.stringify(request.errors))
    example.params.execute = true
    assert.ok(!request(example))
  }
})
test('unknown tools and incorrect approval types fail closed', () => {
  const msg = {
    version: 1,
    request_id: 'r2',
    method: 'approval.decide',
    params: { job_id: 'a', approval_id: 'b', allow: false },
  }
  assert.ok(request(msg))
  assert.ok(!request({ ...msg, method: 'cua.execute' }))
  msg.params.allow = 'false'
  assert.ok(!request(msg))
})
