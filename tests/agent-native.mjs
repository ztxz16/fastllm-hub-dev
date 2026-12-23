// Opt in on a disposable loopback node with both packages installed and a
// Messages + Responses model already running. Creates real session records.
import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { request } from 'node:http'
import { setTimeout as wait } from 'node:timers/promises'
import test from 'node:test'

const port = Number(process.env.FASTLLM_HUB_AGENT_TEST_PORT)
const base = 'http://127.0.0.1:' + port
async function rpc(method, params = {}) {
  const res = await fetch(base + '/api/v1', {
    method: 'POST',
    headers: { Origin: base, 'X-FastLLM-Hub': '1', 'Content-Type': 'application/json' },
    body: JSON.stringify({ version: 1, request_id: crypto.randomUUID(), method, params }),
  })
  assert.equal(res.status, 200)
  const reply = await res.json()
  assert(!reply.error, reply.error)
  return reply.result
}
async function until(read) {
  for (let i = 0; i < 300; i++) {
    const value = await read()
    if (value) return value
    await wait(100)
  }
  throw Error('Timed out waiting for Agent')
}
function websocket(page) {
  return new Promise((resolve, reject) => {
    const r = request(page + 'api/remote.mux', {
      headers: {
        Origin: base,
        Connection: 'Upgrade',
        Upgrade: 'websocket',
        'Sec-WebSocket-Key': randomBytes(16).toString('base64'),
        'Sec-WebSocket-Version': '13',
      },
    })
    r.on('upgrade', (res, socket) => {
      socket.destroy()
      resolve(res.statusCode)
    })
    r.on('response', (res) => {
      res.resume()
      resolve(res.statusCode)
    })
    r.on('error', reject)
    r.end()
  })
}
test(
  'Harness web, reload, turn, persistence, Codex resume and cancellation',
  { skip: !port, timeout: 120000 },
  async (t) => {
    const { engine } = await rpc('studio.state')
    assert.equal(engine.status, 'ready')
    const model = engine.id
    const state = await rpc('agent.state')
    assert(!state.current)
    assert(!state.web, 'Use a dedicated test node with no active workspace')
    const version = (id) => state.agents.find((a) => a.id === id).current
    const open = async () => {
      const { id } = await rpc('agent.web.open', { model, version: version('dsh') })
      t.after(async () => {
        if ((await rpc('agent.state')).web?.id === id) await rpc('agent.web.close', { id })
      })
      return until(async () => {
        const { web } = await rpc('agent.state')
        assert.equal(web?.id, id)
        return web.path && web
      })
    }
    const web = await open()
    assert.equal((await open()).path, web.path)
    const page = base + web.path
    for (let i = 0; i < 2; i++) {
      const res = await fetch(page)
      assert.equal(res.status, 200)
      const html = await res.text()
      assert(!html.includes('?token='))
      const boot = JSON.parse(html.split('["__DSH_BOOT__"] = ')[1].split('</script>')[0])
      const ids = new Set(boot.entries.map((x) => x.id))
      for (const e of boot.entries) for (const dep of e.inject ?? []) assert(ids.has(dep), dep)
      for (const b of boot.batches) {
        const url = new URL(b.url, page)
        assert(url.href.startsWith(page))
        const r = await fetch(url)
        assert.equal(r.status, 200)
        assert((await r.arrayBuffer()).byteLength > 100)
      }
      assert.equal(await websocket(page), 101)
    }
    async function invoke(mount, method, request) {
      const result = await fetch(base + mount.path + 'api/' + method, {
        method: 'POST',
        headers: { Origin: base, 'Content-Type': 'application/json' },
        body: JSON.stringify({
          type: 'client-request',
          rpcId: crypto.randomUUID(),
          method,
          payload: { args: { request } },
        }),
      })
      const v = await result.json()
      assert(v.result?.ok, method)
      return v.result.value
    }
    const { sessionId } = await invoke(web, 'session/create', {})
    const log = async (w) =>
      (await invoke(w, 'session/page', { address: { kind: 'session', sessionId } })).records
    await invoke(web, 'session/prompt', {
      sessionId,
      requestId: crypto.randomUUID(),
      mode: 'queue',
      content: [{ type: 'text', text: 'Reply only with Blue1732' }],
    })
    const records = await until(async () => {
      const a = await log(web)
      return a.some((x) => x.event?.type === 'turn/end' && x.event.data.reason.kind === 'completed') && a
    })
    const hasAnswer = (records) =>
      records.some((r) => JSON.stringify(r).includes('"block":{"type":"text","text":"Blue1732'))
    assert.ok(hasAnswer(records), 'Harness did not return the requested answer')
    await rpc('agent.web.close', { id: web.id })
    assert.equal((await fetch(page)).status, 403)
    const next = await open()
    assert.notEqual(next.path, web.path)
    assert.ok(hasAnswer(await log(next)), 'Harness did not restore the answer')
    async function codex(prompt, thread, cancel = false) {
      const { id } = await rpc('agent.run', {
        model,
        agent: 'codex',
        version: version('codex'),
        prompt,
        thread,
      })
      let sent = false
      const result = await until(async () => {
        const r = await rpc('agent.read', { id })
        if (cancel && !sent && r.status === 'running' && r.text) {
          sent = true
          await rpc('agent.cancel', { id })
        }
        return !['running', 'cancelling'].includes(r.status) && r
      })
      assert.equal(result.status, cancel ? 'cancelled' : 'done', result.error)
      return result
    }
    const first = await codex('Remember River9428 as my code. Reply only with OK.')
    assert(first.thread)
    const second = await codex('What was my code? Reply only with the code.', first.thread)
    assert.equal(second.thread, first.thread)
    assert.match(second.text, /River9428/i)
    await codex('Write 600 words on astronomy in Chinese.', undefined, true)
    const metrics = await rpc('metrics.recent')
    for (const source of ['dsh', 'codex'])
      assert(metrics.samples.some((s) => s.model === model && s.source === source && s.status === 200))
  },
)
