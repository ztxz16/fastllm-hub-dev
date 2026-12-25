// Requires a built fastllm-gateway. Runs without a model, GPU or public network.
import test from 'node:test'
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { promisify } from 'node:util'
import { spawn, execFile } from 'node:child_process'
import { once } from 'node:events'
import { createInterface } from 'node:readline'
import { resolve } from 'node:path'
import { randomUUID } from 'node:crypto'

const exe = resolve(
  process.env.FASTLLM_GATEWAY ||
    'target/debug/fastllm-gateway' + (process.platform === 'win32' ? '.exe' : ''),
)
for (const image of [false, true])
  test('isolated protocol companion · ' + (image ? 'image' : 'chat'), { timeout: 15000 }, async (t) => {
    const id = { schema: 1, instance: 'example', model: 'example', engine: 'example' }
    const calls = []
    const peer = createServer(async (req, res) => {
      const send = (v) => res.end(JSON.stringify(v))
      if (req.url === '/health') return send({ status: 'ok' })
      if (req.url === '/v1/models') return send({ object: 'list', data: [{ id: id.model, object: 'model' }] })
      if (req.url === '/v1/capabilities')
        return send({
          ...id,
          context: 4096,
          max_concurrent_requests: 2,
          prefix_cache: false,
          stream: !image,
          protocols: [image ? 'images/generations' : 'chat/completions'],
          metrics: '/metrics',
          metrics_schema: 1,
        })
      if (req.url === '/metrics')
        return send({
          ...id,
          requests: {
            started: calls.length,
            succeeded: calls.length,
            failed: 0,
            queued: 0,
            rejected: 0,
            active: 0,
          },
          tokens: { input: 0, cached: 0, output: 0 },
          kv: { active_tokens: null, retained_tokens: null, capacity_tokens: null },
          speculative: { method: 'none', proposed: null, accepted: null },
          graph: { batch_replays: null, prefill_rows: null },
          batch: { last_decode: null },
          expert_cache: { hits: null, lookups: null },
          last: { first_us: null, decode_us: null, output: null },
        })
      calls.push(req.url)
      assert.equal(req.headers['x-api-key'], undefined)
      assert.equal(req.headers.authorization, undefined)
      let raw = ''
      for await (const b of req) raw += b
      const body = JSON.parse(raw)
      if (image) return send({ data: [{ b64_json: 'AAA=' }] })
      const usage = { prompt_tokens: 4, completion_tokens: 1 }
      if (!body.stream)
        return send({ choices: [{ message: { content: 'ok' }, finish_reason: 'stop' }], usage })
      res.writeHead(200, { 'content-type': 'text/event-stream' })
      for (const v of [
        { choices: [{ delta: { content: 'ok' } }] },
        { choices: [{ delta: {}, finish_reason: 'stop' }], usage },
      ])
        res.write('data: ' + JSON.stringify(v) + '\n\n')
      res.end('data: [DONE]\n\n')
    })
    peer.listen(0, '127.0.0.1')
    await once(peer, 'listening')
    const port = String(peer.address().port)
    const env = { ...process.env, FASTLLM_GATEWAY_KEY: randomUUID() }
    const child = spawn(exe, ['serve', port, '--port', '0'], {
      env,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'inherit'],
    })
    const lines = createInterface({ input: child.stdout })
    const exit = once(child, 'exit')
    t.after(async () => {
      lines.close()
      if (child.pid && child.exitCode === null) child.kill()
      if (child.pid) await exit
      peer.close()
      peer.closeAllConnections()
    })
    const [line] = await Promise.race([once(lines, 'line'), exit])
    const base = String(line).match(/http:\/\/127\.0\.0\.1:\d+\//)?.[0]
    assert.ok(base)
    assert.equal((await fetch(base + 'health')).status, 401)
    assert.equal(
      (await fetch(base + 'api/v1', { headers: { 'x-api-key': env.FASTLLM_GATEWAY_KEY } })).status,
      404,
    )
    if (!image) {
      const bad = await fetch(base + 'v1/chat/completions', {
        method: 'POST',
        headers: { 'x-api-key': env.FASTLLM_GATEWAY_KEY, 'content-type': 'application/json' },
        body: JSON.stringify({
          model: id.model,
          messages: [
            {
              role: 'user',
              content: [{ type: 'image_url', image_url: { url: 'data:image/png;base64,AAAA' } }],
            },
          ],
        }),
      })
      assert.equal(bad.status, 400)
    }
    const run = async (...args) =>
      JSON.parse((await promisify(execFile)(exe, args, { env, windowsHide: true })).stdout)
    assert.equal((await run('probe', port)).checks.length, image ? 1 : 2)
    const result = await run('check', new URL(base).port)
    assert.equal(result.checks.length, image ? 1 : 8)
    assert.equal(calls.length, image ? 2 : 10)
    if (!image && process.env.FASTAGENT_TEST_BIN) {
      const { mkdtempSync, rmSync } = await import('node:fs')
      const { tmpdir } = await import('node:os')
      const dir = mkdtempSync(resolve(tmpdir(), 'fh-agent-'))
      t.after(() => rmSync(dir, { recursive: true, force: true }))
      const agent = spawn(
        process.env.FASTAGENT_TEST_BIN,
        [
          '--base-url',
          base,
          '--model',
          id.model,
          '--stdio',
          '--read-only',
          '--turns',
          '2',
          '--seconds',
          '60',
          '--strict-exit',
          'Reply ok.',
        ],
        {
          cwd: dir,
          env: { ...process.env, FASTAGENT_API_KEY: env.FASTLLM_GATEWAY_KEY },
          windowsHide: true,
          stdio: ['pipe', 'pipe', 'pipe'],
        },
      )
      let log = ''
      agent.stderr.on('data', (d) => {
        log += d
      })
      const finish = once(agent, 'exit')
      t.after(() => {
        if (agent.exitCode === null) agent.kill()
      })
      // Simulate a clean, empty checkout. No model or agent command is ever executed.
      createInterface({ input: agent.stdout }).on('line', (line) => {
        const req = JSON.parse(line)
        assert.equal(req.op, 'exec')
        const stdout =
          req.command.startsWith('git rev-parse HEAD') || req.command.endsWith('na_tree')
            ? 'a'.repeat(40)
            : ''
        agent.stdin.write(JSON.stringify({ code: 0, stdout }) + '\n')
      })
      assert.equal((await finish)[0], 0, log.slice(-800))
      assert.ok(calls.length > 10)
    }
    assert.ok(calls.every((url) => url === (image ? '/v1/images/generations' : '/v1/chat/completions')))
  })
