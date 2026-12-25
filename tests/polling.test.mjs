import test from 'node:test'
import assert from 'node:assert/strict'
import { setImmediate } from 'node:timers/promises'
import { getEventListeners } from 'node:events'
import { call, pollVisible } from '../ui/api.ts'

function page(t, hidden = false) {
  const doc = Object.assign(new EventTarget(), { hidden })
  globalThis.document = doc
  t.after(() => {
    delete globalThis.document
  })
  t.mock.timers.enable({ apis: ['setTimeout'] })
  return (hidden) => {
    doc.hidden = hidden
    doc.dispatchEvent(new Event('visibilitychange'))
  }
}

test('HTTP failures release the body before reporting status and never hide the 413 message', async (t) => {
  let status = 502
  let released = 0
  t.mock.method(
    globalThis,
    'fetch',
    async () =>
      new Response(
        new ReadableStream({
          async cancel() {
            await setImmediate()
            released++
            if (status === 413) throw Error('stream already closed')
          },
        }),
        { status },
      ),
  )
  for (let i = 1; i <= 95; i++) {
    await assert.rejects(call('studio.state', null), /HTTP 502/)
    assert.equal(released, i)
  }
  status = 413
  await assert.rejects(call('studio.state', null), /对话过长/)
  assert.equal(released, 96)
})

test('hidden pages pause reads and discard late replies even on rapid hide/show', async (t) => {
  const hide = page(t, true)
  const reads = []
  const applied = []
  const stop = pollVisible(
    (signal) => new Promise((resolve) => reads.push({ signal, resolve })),
    (value) => {
      applied.push(value)
      return 450
    },
    assert.fail,
  )
  assert.equal(reads.length, 0)
  hide(false)
  t.mock.timers.tick(60000)
  assert.equal(reads.length, 1)
  hide(true)
  assert.ok(reads[0].signal.aborted)
  hide(false)
  reads[0].resolve('stale')
  await setImmediate()
  t.mock.timers.tick(0)
  assert.equal(reads.length, 2)
  reads[1].resolve('fresh')
  await setImmediate()
  assert.deepEqual(applied, ['fresh'])
  hide(true)
  t.mock.timers.tick(60000)
  assert.equal(reads.length, 2)
  hide(false)
  assert.equal(reads.length, 3)
  stop()
  assert.ok(reads[2].signal.aborted)
  assert.equal(getEventListeners(document, 'visibilitychange').length, 0)
})

test('the hidden desktop startup probe can initialize without starting a timer', async (t) => {
  page(t, true)
  globalThis.isTauri = true
  t.after(() => {
    delete globalThis.isTauri
  })
  let count = 0
  const stop = pollVisible(
    async () => ++count,
    () => 450,
    assert.fail,
    true,
  )
  await setImmediate()
  t.mock.timers.tick(60000)
  assert.equal(count, 1)
  stop()
})

test('transient failures back off, cap at one minute and recover the normal interval', async (t) => {
  page(t)
  let calls = 0
  const stop = pollVisible(
    async () => {
      calls++
      if (calls !== 7) throw Error('offline')
    },
    () => 450,
    () => {},
  )
  for (const ms of [4000, 8000, 16000, 32000, 60000, 60000, 450, 4000]) {
    await setImmediate()
    const before = calls
    t.mock.timers.tick(ms - 1)
    assert.equal(calls, before)
    t.mock.timers.tick(1)
    assert.equal(calls, before + 1)
  }
  stop()
})

test('415 stops all polling and prevents repeated requests until reload', async (t) => {
  const hide = page(t)
  const { call, pollVisible, protocolMismatch } = await import('../ui/api.ts?stale')
  let cancelled = false
  const fetch = t.mock.method(
    globalThis,
    'fetch',
    async () =>
      new Response(
        new ReadableStream({
          cancel() {
            cancelled = true
          },
        }),
        { status: 415 },
      ),
  )
  let peer
  pollVisible(
    (signal) =>
      new Promise(() => {
        peer = signal
      }),
    assert.fail,
    assert.fail,
  )
  pollVisible((signal) => call('studio.state', null, signal), assert.fail, assert.fail)
  await setImmediate()
  assert.ok(cancelled && protocolMismatch.aborted && peer.aborted)
  assert.equal(getEventListeners(document, 'visibilitychange').length, 0)
  hide(true)
  hide(false)
  t.mock.timers.tick(60000)
  await assert.rejects(call('studio.state', null), /415.*不兼容/)
  assert.equal(fetch.mock.callCount(), 1)
})
