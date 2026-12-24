// Run against a dedicated, idle native instance. Uses no API key.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { capabilities, snapshot as validSnapshot } from './v1-schema.mjs'

const [base, engine] = process.argv.slice(2)
assert.match(base ?? '', /^http:\/\/127\.0\.0\.1:\d+$/)
async function get(path) {
  const r = await fetch(base + path, { signal: AbortSignal.timeout(30000) })
  assert.equal(r.status, 200, path)
  return r.json()
}
const caps = await get('/v1/capabilities')
assert.ok(capabilities(caps), JSON.stringify(capabilities.errors))
assert.equal(caps.engine, engine)
assert.equal((await get('/health')).status, 'ok')
const models = await get('/v1/models')
assert.equal(models.object, 'list')
assert.ok(models.data.some((m) => m.id === caps.model && m.object === 'model'))
const count = (n) => Number.isSafeInteger(n) && n >= 0
async function snapshot() {
  const v = await get(caps.metrics)
  for (const k of ['schema', 'instance', 'model', 'engine']) assert.equal(v[k], caps[k])
  assert.ok(validSnapshot(v), JSON.stringify(validSnapshot.errors))
  const r = v.requests
  assert.equal(r.started, r.active + r.succeeded + r.failed)
  assert.ok(r.active <= caps.max_concurrent_requests)
  assert.ok(v.tokens.cached <= v.tokens.input)
  if (v.speculative.proposed != null) assert.ok(v.speculative.accepted <= v.speculative.proposed)
  if (v.expert_cache.lookups != null) assert.ok(v.expert_cache.hits <= v.expert_cache.lookups)
  return v
}
const before = await snapshot()
assert.equal(before.requests.active, 0)
for (const key of ['frequency_penalty', 'presence_penalty']) {
  const invalid = await fetch(base + '/v1/chat/completions', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      model: caps.model,
      messages: [{ role: 'user', content: 'Hello' }],
      max_tokens: 1,
      [key]: 0.5,
    }),
  })
  assert.equal(invalid.status, 400, key)
  await invalid.text()
}
if (engine === 'fastmuse') {
  if (before.requests.started === 0) assert.equal(before.batch.last_decode, null)
  const r = await fetch(base + '/v1/chat/completions', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      model: caps.model,
      messages: [{ role: 'user', content: 'Hello' }],
      max_tokens: caps.context - 1,
    }),
  })
  assert.equal(r.status, 400, 'prompt and output exceed context')
  await r.text()
}
assert.deepEqual((await snapshot()).requests, before.requests)
const prompt =
  'This test exercises the reusable prefix. '.repeat(130) +
  'Please list the prime numbers from 2 to 1000 and explain each entry.'
async function chat(stream) {
  const r = await fetch(base + '/v1/chat/completions', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      model: caps.model,
      messages: [{ role: 'user', content: prompt }],
      max_tokens: 96,
      temperature: 0,
      stream,
      ...(stream && { stream_options: { include_usage: true } }),
    }),
    signal: AbortSignal.timeout(180000),
  })
  const body = await r.text()
  assert.equal(r.status, 200, body.slice(0, 200))
  let usage
  if (!stream) {
    const reply = JSON.parse(body)
    assert.ok(reply.choices[0].message && reply.choices[0].finish_reason)
    usage = reply.usage
  } else {
    const data = body
      .split(/\r?\n/)
      .filter((s) => s.startsWith('data:'))
      .map((s) => s.slice(5).trim())
    assert.equal(data.pop(), '[DONE]')
    const events = data.map((s) => JSON.parse(s))
    assert.ok(!events.some((e) => e.error))
    assert.ok(events.some((e) => e.choices?.[0]?.finish_reason))
    usage = events.find((e) => e.usage)?.usage
  }
  assert.ok(count(usage.prompt_tokens) && count(usage.completion_tokens))
  assert.equal(usage.total_tokens, usage.prompt_tokens + usage.completion_tokens)
  assert.ok(count(usage.prompt_tokens_details.cached_tokens))
  assert.ok(usage.prompt_tokens_details.cached_tokens <= usage.prompt_tokens)
  return usage
}
const width = Math.min(2, caps.max_concurrent_requests)
const parallel = Promise.all(Array.from({ length: width }, () => chat(true)))
let rejected = false
let peak = 0
for (let i = 0; i < 30; i++) {
  await delay(15)
  const s = await snapshot()
  peak = Math.max(peak, s.requests.active)
  if (peak === width) {
    if (width === caps.max_concurrent_requests) {
      const extra = await fetch(base + '/v1/chat/completions', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          model: caps.model,
          messages: [{ role: 'user', content: 'Hello' }],
          max_tokens: 1,
        }),
      })
      assert.equal(extra.status, 503)
      await extra.text()
      rejected = true
    }
    break
  }
}
const usage = await parallel
usage.push(await chat(false))
const after = await snapshot()
assert.equal(peak, width, 'must serve metrics during inference')
assert.equal(after.requests.active, 0)
assert.equal(after.requests.succeeded - before.requests.succeeded, usage.length)
assert.equal(after.requests.failed, before.requests.failed)
assert.equal(after.requests.rejected - before.requests.rejected, Number(rejected))
assert.equal(after.last.output, usage.at(-1).completion_tokens)
assert.ok(count(after.last.first_us) && count(after.last.decode_us))
for (const [k, getter] of Object.entries({
  input: (u) => u.prompt_tokens,
  output: (u) => u.completion_tokens,
  cached: (u) => u.prompt_tokens_details.cached_tokens,
})) {
  const total = usage.reduce((sum, u) => sum + getter(u), 0)
  assert.equal(after.tokens[k] - before.tokens[k], total, k)
}
assert.ok(after.tokens.output > before.tokens.output)
if (engine === 'fastmuse') {
  // Muse replays only when each prompt contributes a single row.
  const rows = after.graph.prefill_rows - before.graph.prefill_rows
  assert.ok(count(after.graph.prefill_rows) && rows >= 0 && rows <= usage.length)
}
// Drop a stream before generation finishes. The failed request must release
// its lane and must not contribute any successful tokens or timing.
const cancel = new AbortController()
const interrupted = await fetch(base + '/v1/chat/completions', {
  method: 'POST',
  headers: { 'content-type': 'application/json' },
  body: JSON.stringify({
    model: caps.model,
    messages: [{ role: 'user', content: 'Count by ones from 1 to 5000 in a numbered list.' }],
    max_tokens: 1024,
    temperature: 0,
    stream: true,
  }),
  signal: AbortSignal.any([cancel.signal, AbortSignal.timeout(90000)]),
})
assert.equal(interrupted.status, 200)
assert.equal((await interrupted.body.getReader().read()).done, false)
cancel.abort()
let final
for (let i = 0; i < 120; i++) {
  await delay(100)
  final = await snapshot()
  if (final.requests.active === 0) break
}
assert.equal(final.requests.active, 0)
assert.equal(final.requests.failed, after.requests.failed + 1)
assert.equal(final.requests.succeeded, after.requests.succeeded)
assert.deepEqual(final.tokens, after.tokens)
assert.deepEqual(final.last, after.last)
console.log(JSON.stringify({ peak, ...final }))
