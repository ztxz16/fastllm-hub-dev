import test from 'node:test'
import assert from 'node:assert/strict'
import { measure, report, markdown, summarizeBench } from '../ui/bench.ts'
const answer = {
  done: true,
  finish: 'length',
  prompt: 800,
  cached: 0,
  tokens: 101,
  first_us: 10000,
  last_us: 1010000,
  text: 'private',
  reasoning: 'private',
}
const hot = (duration) => measure({ ...answer, cached: 800, last_us: 10000 + duration })
const four = [measure(answer), hot(250000), hot(500000), hot(1000000)]
test('report separates round one from median, never credits cached tokens to prefill', () => {
  const m = summarizeBench(four)
  assert.equal(four[0].prefill, 80000)
  assert.equal(m.decode, 200)
  assert.equal(m.ttft, 10)
  assert.equal(m.prefill, null)
  assert.equal(m.hit, 1)
  for (const bad of [
    { finish: 'cancelled' },
    { cached: 801 },
    { first_us: 0 },
    { tokens: 1 },
    { last_us: 10 },
    { error: 'private' },
    { done: false },
  ]) {
    assert.throws(() => measure({ ...answer, ...bad }))
  }
  assert.throws(() => summarizeBench(four.slice(1)))
  assert.throws(() => summarizeBench([...four.slice(1), measure({ ...answer, prompt: 700 })]))
})
test('report whitelists fields, limits devices to the active plan and leaves operators in control of sharing', () => {
  const state = {
    models: [
      { id: 'fastq4', name: 'private', file: 'private', engine: 'fastq4', local: true, quant: 'NVFP4' },
    ],
    engine: {
      id: 'fastq4',
      status: 'ready',
      context: 8192,
      concurrency: 1,
      pid: 88110,
      gpus: '1',
      instance: 'private',
      command: 'fastllm-hub serve /private --port 8000',
      options: { gpu_mib: 16384 },
      plan: { kv: 'fp16', mode: 'hybrid', speculative: 'off' },
    },
  }
  const card = report(
    state,
    {
      hardware: {
        gpus: [
          { index: '0', name: 'private' },
          { index: '1', name: 'RTX', total: 73000 },
        ],
      },
    },
    four,
  )
  assert.equal(card.command, null)
  assert.equal(card.gpus.length, 1)
  assert.equal(card.gpus[0].mib, 73000)
  assert.equal(card.config.gpu_budget_mib, 16384)
  assert.doesNotMatch(JSON.stringify(card), /private|88110|reasoning/)
  assert.match(markdown(card, false), /第 2–4 轮中位数/)
  assert.match(markdown(card, true), /fastllm\.com\.cn/)
})
