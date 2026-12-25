import { test } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { basename, join } from 'node:path'
import { tmpdir } from 'node:os'
import { existsSync, mkdtempSync, rmSync } from 'node:fs'
import { capabilities, snapshot } from './v1-schema.mjs'

// The C++ fixture consumes the same headers as the engines. Normal Hub
// builds and schema-only tests have no Runtime or CUDA dependency.
const sdk = process.env.FASTLLM_RUNTIME_DIR || '../fastllm-runtime'
const include = join(sdk, 'include')
const hasProducer = existsSync(join(include, 'fastllm_runtime/hub/fastllm_hub_v1.h'))
const cxx = process.env.CXX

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
    skip:
      (!cxx && 'Set CXX for the C++ fixture') ||
      (!hasProducer &&
        !process.env.FASTLLM_RUNTIME_DIR &&
        'Set FASTLLM_RUNTIME_DIR for the C++ fixture'),
  },
  () => {
    const dir = mkdtempSync(join(tmpdir(), 'fh-v1-'))
    try {
      const bin = join(dir, process.platform === 'win32' ? 'fixture.exe' : 'fixture')
      const source = 'tests/native-v1.cpp'
      const msvc = /^(cl|clang-cl)(\.exe)?$/i.test(basename(cxx))
      const args = msvc
        ? [
            '/nologo', '/std:c++17', '/EHsc', '/utf-8', '/W4', '/WX',
            '/I' + include, source, '/Fo' + join(dir, 'fixture.obj'), '/Fe' + bin,
          ]
        : ['-std=c++17', '-I', include, '-pthread', '-Wall', '-Wextra', '-Werror', source, '-o', bin]
      execFileSync(cxx, args)
      const [caps, initial, busy, done] = execFileSync(bin, { encoding: 'utf8' })
        .trim()
        .split('\n')
        .map((v) => JSON.parse(v))
      assert.ok(capabilities(caps))
      assert.equal(caps.image_input, true)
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
