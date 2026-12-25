// Run after npm run build:server. No display, browser, or desktop runtime required.
import test from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { promisify } from 'node:util'
import { spawn, execFileSync, execFile } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { readFile, readdir, mkdtemp, rm } from 'node:fs/promises'
import { resolve } from 'node:path'
import { tmpdir } from 'node:os'

const server = resolve(
  process.env.FASTLLM_HUB_SERVER ||
    'target/server/release/fastllm-hub' + (process.platform === 'win32' ? '.exe' : ''),
)

test(
  'headless server embeds the desktop assets and shares one service across clients',
  {
    timeout: 25000,
  },
  async (t) => {
    const home = await mkdtemp(resolve(tmpdir(), 'fastllm-hub-server-'))
    const child = spawn(server, ['serve', '0'], {
      cwd: tmpdir(),
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'inherit'],
      env: { ...process.env, FASTLLM_HUB_HOME: home, DISPLAY: '', WAYLAND_DISPLAY: '' },
    })
    const lines = createInterface({ input: child.stdout })
    const exited = once(child, 'exit')
    t.after(async () => {
      lines.close()
      if (child.pid && child.exitCode === null) child.kill()
      if (child.pid) await exited
      await rm(home, { recursive: true, force: true })
    })
    const line = await Promise.race([
      once(lines, 'line').then(([text]) => text),
      exited.then(() => {
        throw Error('server exited before startup')
      }),
    ])
    const url = line.match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0]
    assert.ok(url, line)
    const config = JSON.parse(await readFile('desktop/tauri.conf.json', 'utf8'))
    assert.equal(config.productName, 'FastLLM Hub')
    assert.equal(config.app.windows[0].title, config.productName)
    assert.ok(line.startsWith(config.productName + ' '))
    const dist = resolve('desktop', config.build.frontendDist)
    const html = await readFile(resolve(dist, 'index.html'), 'utf8')
    assert.ok(html.includes('<title>' + config.productName + ' · 本地大模型与智能体工作台</title>'))
    const files = ['index.html', ...(await readdir(resolve(dist, 'assets'))).map((f) => 'assets/' + f)]
    for (const name of files) {
      const r = await fetch(url + (name === 'index.html' ? '' : name))
      assert.equal(r.status, 200, name)
      assert.deepEqual(Buffer.from(await r.arrayBuffer()), await readFile(resolve(dist, name)), name)
    }

    const mismatch = await fetch(url + 'api/v1', {
      method: 'POST',
      headers: { Origin: new URL(url).origin, 'Content-Type': 'application/json', 'X-FastHub': '1' },
      body: JSON.stringify({ version: 1, request_id: 'stale', method: 'studio.state', params: {} }),
    })
    assert.equal(mismatch.status, 415)
    assert.equal(await mismatch.text(), '')

    const client =
      (name) =>
      async (method, params = {}) => {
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
    assert.ok(hello.capabilities.includes('agent.run'))
    const cli = (...args) =>
      JSON.parse(
        execFileSync(server, [...args, '--connect', new URL(url).port, '--json'], {
          encoding: 'utf8',
          windowsHide: true,
        }),
      )
    assert.equal(cli('ps').status, 'idle')
    const preset = {
      id: 'fastq4',
      name: 'my-agent',
      options: { profile: 'agent', context: 65536, gpu_mib: 16384 },
    }
    cli(
      'preset',
      'save',
      'my-agent',
      'qwen4',
      '--profile',
      'agent',
      '--context',
      '64K',
      '--gpu-memory',
      '16G',
    )
    assert.deepEqual((await b('preset.list')).presets, [preset])
    await a('preset.save', { ...preset, options: { concurrency: 2 }, replace: true })
    assert.deepEqual(cli('preset', 'list')['presets'][0].options, { concurrency: 2 })
    cli('preset', 'delete', 'my-agent', 'qwen4')
    assert.deepEqual((await a('preset.list')).presets, [])
    const agents = await b('agent.state')
    assert.deepEqual(
      agents.agents.map((a) => a.id),
      ['fastagent', 'codex', 'dsh', 'opencode'],
    )
    assert.equal(agents.current, null)
    assert.deepEqual(agents.history, [])
    const studio = await b('studio.state')
    assert.equal(studio.engine.status, 'idle')
    assert.deepEqual(
      studio.models.map((m) => m.quant),
      ['NVFP4', 'FP8', 'FP8 Block', 'MXFP4 / FP8', 'FP4 / FP8'],
    )
    assert.deepEqual(
      studio.models.map((m) => m.engine),
      ['fastq4', 'fastq4', 'fastmuse', 'fastnano', 'fastdsv41'],
    )
    assert.equal(studio.models[2].family, 'muse_glimmer')
    const muse = cli('preset', 'save', 'muse-chat', 'muse', '--engine', 'fastmuse', '--context', '16K')
    assert.equal(muse.presets[0].id, 'fastmuse')
    cli('preset', 'delete', 'muse-chat', 'muse-glimmer')
    assert.ok(hello.capabilities.includes('metrics.recent'))
    assert.ok(Array.isArray((await a('metrics.recent')).samples))
    assert.equal((await a('api.state')).enabled, false)
    const access = (path, key) => fetch(url + path, { headers: key ? { 'x-api-key': key } : {} })
    assert.equal((await access('v1/models')).status, 403)
    const svc = await a('api.configure', { enabled: true })
    assert.equal(svc.enabled, true)
    assert.equal(svc.key, undefined)
    assert.equal((await access('v1/models')).status, 401)
    const { key } = await b('api.key')
    assert.equal((await access('health', key)).status, 503)
    assert.deepEqual((await (await access('v1/models', key)).json()).data, [])
    assert.equal((await (await access('v1/metrics', key)).json()).schema, 1)
    const caps = await (await access('v1/capabilities', key)).json()
    assert.deepEqual(caps.protocols, svc.endpoints)
    assert.equal(caps.telemetry.kv_live, false)
    assert.equal(caps.ready, false)
    assert.equal((await access('v1/unknown', key)).status, 404)
    assert.equal(
      (
        await fetch(url + 'v1/chat/completions', {
          method: 'POST',
          headers: { Authorization: 'Bearer ' + key },
          body: '{}',
        })
      ).status,
      503,
    )
    await a('api.rotate')
    assert.equal((await access('v1/models', key)).status, 401)
    await a('api.configure', { enabled: false })
    assert.equal((await access('v1/metrics', key)).status, 403)
    const { devices } = await b('catalog.inspect')
    const plan = await a('update.plan', { device: devices[0], selected: ['fastq4', 'fastnano'] })
    assert.equal(plan.bytes, 4457259)
    const job = await a('job.submit', { key: 'server-test', action: 'agent_draft' })
    assert.equal((await b('job.list'))[0].job_id, job.job_id)
    await b('job.cancel', { job_id: job.job_id })
    const { events } = await a('events.list', { after: 0 })
    assert.deepEqual(
      events.map((e) => e.status),
      ['waiting', 'cancelled'],
    )
  },
)

// The Agent surface closes each forwarded request. Simulate a tunnel where
// the body arrives before FIN. An RPC must not depend on socket reuse.
test('CLI uses a fresh connection for each forwarded control request', async (t) => {
  const sockets = new Set()
  const methods = []
  const peer = createServer(async (req, res) => {
    sockets.add(req.socket)
    let data = ''
    for await (const chunk of req) data += chunk
    const { version, request_id, method } = JSON.parse(data)
    methods.push(method)
    const result = method === 'hello' ? { mode: 'studio', inference: true } : { engine: { status: 'idle' } }
    const body = JSON.stringify({ version, request_id, result })
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) })
    res.end(body)
  })
  t.after(() => {
    peer.close()
    peer.closeAllConnections()
  })
  peer.listen(0, '127.0.0.1')
  await once(peer, 'listening')
  const { stdout } = await promisify(execFile)(
    server,
    ['ps', '--connect', String(peer.address().port), '--json'],
    { windowsHide: true },
  )
  assert.equal(JSON.parse(stdout).status, 'idle')
  assert.deepEqual(methods, ['hello', 'studio.state'])
  assert.equal(sockets.size, 2)
})

test(
  'attach exposes a Chat-only engine to clients without registering a model',
  { timeout: 15000 },
  async (t) => {
    const model = 'external-example'
    const calls = []
    const engine = createServer(async (req, res) => {
      if (req.url === '/v1/capabilities') {
        return res.end(
          JSON.stringify({
            schema: 1,
            engine: 'example',
            model,
            context: 8192,
            instance: 'one',
            max_concurrent_requests: 1,
            prefix_cache: true,
            protocols: ['chat/completions'],
            stream: true,
            metrics: '/metrics',
            metrics_schema: 1,
          }),
        )
      }
      if (req.url !== '/v1/chat/completions') return res.writeHead(404).end()
      let data = ''
      for await (const chunk of req) data += chunk
      const body = JSON.parse(data)
      calls.push(body)
      const usage = { prompt_tokens: 10, prompt_tokens_details: { cached_tokens: 3 }, completion_tokens: 1 }
      if (!body.stream) {
        return res.end(
          JSON.stringify({ choices: [{ message: { content: 'hello' }, finish_reason: 'stop' }], usage }),
        )
      }
      res.writeHead(200, { 'Content-Type': 'text/event-stream' })
      for (const chunk of [
        { choices: [{ delta: { content: 'hello' } }] },
        { choices: [{ delta: {}, finish_reason: 'stop' }] },
        { choices: [], usage },
      ])
        res.write('data: ' + JSON.stringify(chunk) + '\n\n')
      res.end('data: [DONE]\n\n')
    })
    engine.listen(0, '127.0.0.1')
    await once(engine, 'listening')
    const home = await mkdtemp(resolve(tmpdir(), 'fastllm-hub-attach-'))
    const child = spawn(server, ['attach', String(engine.address().port), '--port', '0'], {
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'inherit'],
      env: { ...process.env, FASTLLM_HUB_HOME: home },
    })
    const lines = createInterface({ input: child.stdout })
    const exited = once(child, 'exit')
    t.after(async () => {
      lines.close()
      engine.close()
      engine.closeAllConnections()
      if (child.pid && child.exitCode === null) child.kill()
      if (child.pid) await exited
      await rm(home, { recursive: true, force: true })
    })
    const [line] = await Promise.race([once(lines, 'line'), exited])
    const url = String(line).match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0]
    assert.ok(url, String(line))
    async function call(method, params = {}) {
      const response = await fetch(url + 'api/v1', {
        method: 'POST',
        headers: { Origin: new URL(url).origin, 'Content-Type': 'application/json', 'X-FastLLM-Hub': '1' },
        body: JSON.stringify({ version: 1, request_id: 'attach', method, params }),
      })
      const reply = await response.json()
      assert.equal(reply.error, undefined)
      return reply.result
    }
    const state = await call('studio.state')
    assert.equal(state.engine.attached, true)
    assert.equal(state.models.filter((m) => m.id === model && m.status === 'installed').length, 1)
    const { key } = await call('api.key')
    const headers = { 'x-api-key': key, 'content-type': 'application/json' }
    const caps = await (await fetch(url + 'v1/capabilities', { headers })).json()
    assert.deepEqual(caps.native_protocols, ['chat/completions'])
    assert.deepEqual(caps.translated_protocols.sort(), ['completions', 'messages', 'responses'])
    for (const [api, input, end] of [
      ['messages', { messages: [{ role: 'user', content: 'test' }], max_tokens: 16 }, 'message_stop'],
      ['responses', { input: 'test' }, 'response.completed'],
      ['completions', { prompt: 'test' }, '[DONE]'],
    ]) {
      for (const stream of [false, true]) {
        const response = await fetch(url + 'v1/' + api, {
          method: 'POST',
          headers,
          body: JSON.stringify({ ...input, stream }),
        })
        const text = await response.text()
        assert.equal(response.status, 200, text)
        assert.ok(text.includes('hello'))
        if (stream) assert.ok(text.includes(end))
        else {
          const { usage } = JSON.parse(text)
          assert.equal(usage.output_tokens ?? usage.completion_tokens, 1)
        }
        assert.equal(calls.at(-1).model, model)
        assert.deepEqual(calls.at(-1).messages, [{ role: 'user', content: 'test' }])
      }
    }
    assert.equal(calls.length, 6)
    await call('engine.stop', { id: model })
    assert.ok(!(await call('studio.state')).models.some((m) => m.id === model))
    assert.ok(engine.listening)
  },
)
