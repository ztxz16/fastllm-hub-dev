import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { mkdtempSync, rmSync } from 'node:fs'
import { capabilities, snapshot } from './v1-schema.mjs'

const id = { schema: 1, engine: 'example', model: 'test', instance: 'a' }

test('v1 requires streaming Chat, matching schema versions and a fixed monitoring path', () => {
  const c = {
    ...id,
    context: 2048,
    max_concurrent_requests: 1,
    prefix_cache: false,
    stream: true,
    protocols: ['chat/completions'],
    metrics: '/metrics',
    metrics_schema: 1,
  }
  assert.ok(capabilities(c))
  for (const invalid of [
    { schema: 2 },
    { protocols: ['messages'] },
    { metrics: 'http://example.org' },
    { stream: false },
    { context: 0 },
    { metrics_schema: 2 },
    { instance: '' },
  ]) {
    assert.equal(capabilities({ ...c, ...invalid }), false)
  }
  assert.equal(snapshot(c), false)
})

test('v1 distinguishes null and zero, and requires complete counter groups', () => {
  const value = {
    ...id,
    requests: { started: 0, active: 0, succeeded: 0, failed: 0, queued: null, rejected: 0 },
    tokens: { input: 0, output: 0, cached: 0 },
    kv: { capacity_tokens: 4096, active_tokens: 0, retained_tokens: null },
    speculative: { method: 'none', proposed: null, accepted: null },
    graph: { batch_replays: 0, prefill_rows: null },
    batch: { last_decode: null },
    expert_cache: { hits: null, lookups: null },
    last: { first_us: null, decode_us: null, output: null },
  }
  assert.ok(snapshot(value))
  for (const invalid of [
    { requests: null },
    { kv: {} },
    { batch: { last_decode: -1 } },
    { speculative: { method: 'mtp', proposed: 0, accepted: null } },
    { expert_cache: { hits: 0, lookups: null } },
    { tokens: { ...value.tokens, input: null } },
    { engine: '' },
  ]) {
    assert.equal(snapshot({ ...value, ...invalid }), false)
  }
})

test(
  'the C++ producer implements both schemas and the request lifecycle',
  {
    skip: process.platform === 'win32' || !process.env.CXX,
  },
  () => {
    const dir = mkdtempSync(join(tmpdir(), 'fh-v1-'))
    try {
      const bin = join(dir, 'fixture')
      execFileSync(process.env.CXX, [
        '-std=c++17',
        '-pthread',
        '-Wall',
        '-Wextra',
        '-Werror',
        'tests/native-v1.cpp',
        '-o',
        bin,
      ])
      const [caps, initial, busy, done] = execFileSync(bin, { encoding: 'utf8' })
        .trim()
        .split('\n')
        .map((v) => JSON.parse(v))
      assert.ok(capabilities(caps))
      assert.equal(caps.model, '测试\n"model\\')
      for (const v of [initial, busy, done]) {
        assert.ok(snapshot(v), JSON.stringify(snapshot.errors))
        assert.equal(v.instance, caps.instance)
      }
      assert.equal(initial.last.first_us, null)
      assert.equal(busy.requests.active, 1)
      assert.equal(busy.requests.rejected, 1)
      assert.deepEqual(done.requests, {
        started: 2,
        active: 0,
        succeeded: 1,
        failed: 1,
        rejected: 1,
        queued: null,
      })
      assert.deepEqual(done.tokens, { input: 20, cached: 12, output: 1 })
      assert.equal(done.kv.active_tokens, 0)
      assert.equal(done.kv.retained_tokens, null)
    } finally {
      rmSync(dir, { recursive: true, force: true })
    }
  },
)
