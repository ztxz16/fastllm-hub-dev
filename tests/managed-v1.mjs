// Integration test for a private, idle FastLLM Hub test node with the selected weights.
// Temporarily enables the API, starts and stops the chosen models in order.
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { readFile } from 'node:fs/promises'
import { execFileSync } from 'node:child_process'

const [base, ...ids] = process.argv.slice(2)
assert.match(base ?? '', /^http:\/\/127\.0\.0\.1:\d+$/)
assert.ok(ids.length)
async function call(method, params = {}) {
  const r = await fetch(base + '/api/v1', {
    method: 'POST',
    headers: { Origin: base, 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
    body: JSON.stringify({ version: 1, request_id: 'test', method, params }),
  })
  const reply = await r.json()
  assert.equal(reply.error, undefined, JSON.stringify(reply.error))
  return reply.result
}
assert.equal((await call('studio.state')).engine.status, 'idle')
assert.equal((await call('api.state')).enabled, false)
await call('api.configure', { enabled: true })
try {
  const { key } = await call('api.key')
  async function api(route, body) {
    return fetch(base + '/v1/' + route, {
      method: body ? 'POST' : 'GET',
      headers: { Authorization: 'Bearer ' + key, 'Content-Type': 'application/json' },
      body: body && JSON.stringify(body),
    })
  }
  for (const id of ids) {
    const state = await call('studio.state')
    const model = state.models.find((m) => m.id === id)
    assert.equal(model?.status, 'installed')
    await call('engine.start', { id, context: 4096 })
    try {
      for (;;) {
        await delay(500)
        const state = await call('studio.state')
        assert.ok(!state.error, state.error)
        if (state.engine.status === 'ready') break
        assert.equal(state.engine.status, 'loading')
      }
      const caps = await (await api('capabilities')).json()
      assert.equal(caps.engine, model.engine)
      assert.equal(caps.model, id)
      assert.equal(caps.telemetry.native_schema, 1)
      assert.deepEqual((await call('api.state')).endpoints, caps.protocols)
      const native = {
        fastq4: ['chat/completions', 'completions', 'responses', 'messages'],
        fastnano: ['chat/completions', 'responses'],
        fastdsv41: ['chat/completions', 'completions'],
        fastmuse: ['chat/completions'],
      }[model.engine]
      const expected = ['chat/completions', 'completions', 'responses', 'messages']
  assert.deepEqual(caps.protocols, expected)
  assert.deepEqual([...caps.native_protocols].sort(), [...native].sort())
  assert.deepEqual(caps.translated_protocols, expected.filter((k) => !native.includes(k)))
      assert.equal((await (await api('models')).json()).data[0].owned_by, model.engine)
      for (const name of ['messages', 'completions', 'responses']) {
        if (!native.includes(name)) assert.equal((await api(name, {})).status, 400)
      }
      const request = {
        messages: [{ role: 'user', content: 'Write a short poem.' }],
        max_tokens: 32,
        temperature: 0,
      }
      const chat = await call('chat.send', { id, ...request })
      let result
      do {
        await delay(100)
        result = await call('chat.read', chat)
      } while (!result.done)
      assert.ok(!result.error && result.tokens > 0, result.error)
      const stream = await api('chat/completions', { model: id, stream: true, ...request })
      const body = await stream.text()
      assert.equal(stream.status, 200, body.slice(0, 180))
      assert.match(body, /data: \[DONE\]/)
      assert.match(body, /"finish_reason":\s*"/)
      assert.doesNotMatch(body, /"usage":/)
      const completion = await (await api('chat/completions', { model: id, ...request })).json()
      assert.ok(completion.usage.completion_tokens > 0)
      const prompt = 'Write three words about CUDA.'
      for (const route of expected.slice(1)) {
        const data =
          route === 'responses'
            ? { input: prompt, max_output_tokens: 16 }
            : route === 'messages'
              ? { messages: [{ role: 'user', content: prompt }], max_tokens: 16 }
              : { prompt, max_tokens: 16 }
        const response = await api(route, { model: id, ...data })
        const value = await response.json()
        assert.equal(response.status, 200, route + ' ' + JSON.stringify(value.error))
        assert.ok((value.usage?.output_tokens ?? value.usage?.completion_tokens) > 0, route)
      }
      const succeeded = 2 + expected.length
      let metrics
      for (let i = 0; i < 30; ++i) {
        metrics = await (await api('metrics')).json()
        if (metrics.native?.requests.succeeded === succeeded) break
        await delay(200)
      }
      assert.equal(metrics.native?.instance, caps.instance)
      assert.equal(metrics.native.requests.succeeded, succeeded)
      assert.equal(metrics.native.requests.active, 0)
      assert.equal(metrics.engine.id, model.engine)
      console.log(JSON.stringify({ id, protocols: caps.protocols, native: metrics.native }))
      if (process.env.FASTLLM_HUB_TEST_NATIVE === '1' && process.platform === 'linux') {
        const { engine } = await call('studio.state')
        const args = (await readFile('/proc/' + engine.pid + '/cmdline', 'utf8')).split('\0')
        const flag = ['fastq4', 'fastmuse'].includes(model.engine) ? '--serve' : '--port'
        assert.ok(args.includes(flag))
        const port = args[args.indexOf(flag) + 1]
        execFileSync(process.execPath, ['tests/engine-v1.mjs', 'http://127.0.0.1:' + port, model.engine], {
          stdio: 'inherit',
        })
      }
    } finally {
      if ((await call('studio.state')).engine.id === id) await call('engine.stop', { id })
    }
    assert.equal((await call('metrics.recent')).native, null)
  }
} finally {
  await call('api.configure', { enabled: false })
}
