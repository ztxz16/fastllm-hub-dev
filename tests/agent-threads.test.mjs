import test from 'node:test'
import assert from 'node:assert/strict'
import {
  harnessSource,
  resumeId,
  branchSteps,
  context,
  message,
  readFiles,
  safeFile,
  keyFor,
  patches,
  url,
} from '../ui/agentThreads.ts'

test('Harness loads only the matching mount from this node or the desktop loopback listener', () => {
  const id = crypto.randomUUID()
  const path = '/_dsh/' + id + '/'
  const web = { id, path }
  assert.equal(harnessSource({ web }), path)
  const fast = { ...web, agent: 'fastagent', path: '/_fastagent/' + id + '/' }
  assert.equal(harnessSource({ web: fast }), fast.path)
  assert.equal(harnessSource({ web: { ...fast, path } }), '')
  assert.equal(harnessSource({ web, surface_port: 17861 }), 'http://127.0.0.1:17861' + path)
  for (const surface_port of [0, -1, 65536, 1.5, '8080'])
    assert.equal(harnessSource({ web, surface_port }), '')
  for (const other of [null, '/', '/_dsh/' + crypto.randomUUID() + '/', '//other/'])
    assert.equal(harnessSource({ web: { id, path: other } }), '')
  assert.equal(harnessSource({ web: null }), '')
})

test('Codex resumes only a completed matching thread and forks independently', () => {
  const steps = [{ status: 'done', model: 'q', version: 'v', thread: 'native' }]
  assert.equal(resumeId(steps, 'q', 'v'), 'native')
  assert.equal(resumeId(steps, 'q', 'new'), undefined)
  assert.equal(resumeId(steps, 'other', 'v'), undefined)
  assert.equal(resumeId([...steps, { status: 'cancelled' }], 'q', 'v'), undefined)
  assert.equal(resumeId(branchSteps(steps, 0), 'q', 'v'), undefined)
  assert.equal(steps[0].thread, 'native')
})

const turn = (prompt, status = 'done') => ({ prompt, text: 'reply', files: [], status })
test('Agent history includes complete turns in order and bounds prior input', () => {
  const turns = [turn('old'), turn('stop', 'cancelled'), turn('bad', 'failed'), turn('last')]
  assert.deepEqual(
    context(turns, 'next', 4096).turns.map((x) => x.user),
    ['old', 'last'],
  )
  const large = context([turn('a'.repeat(31000)), ...turns], 'next', 8192)
  assert.equal(large.omitted, 1)
  assert.equal(large.turns.length, 2)
  assert.equal(
    context(
      Array.from({ length: 35 }, () => turn('p')),
      'next',
      16384,
    ).turns.length,
    32,
  )
  assert.notEqual(keyFor('codex', '', 'a'), keyFor('opencode', '', 'a'))
  assert.notEqual(keyFor('codex', 'c', 'a'), keyFor('codex', '', 'a'))
  assert.equal(url('codex', '123'), '#agents/codex/123')
})
test('only explicit UTF-8 files enter the message', async () => {
  for (const name of ['p/.env.local', 'p/.git/index', 'secret.key', 'p/node_modules/a.js'])
    assert.equal(safeFile({ name }), false)
  await assert.rejects(readFiles([new File([new Uint8Array([0, 1])], 'a.cpp')], []))
  await assert.rejects(readFiles([new File(['A'.repeat(32769)], 'b.rs')], []))
  const files = await readFiles([new File(['int x;'], 'main.cpp')], [])
  assert.match(message({ prompt: 'review', files }), /main\.cpp[\s\S]*int x;/)
})
test('review groups unified diffs and preserves patch content', () => {
  const a = '--- a/x.cpp\n+++ b/x.cpp\n@@ -1 +1 @@\n-return 1;\n+return 2;\n'
  const b = '--- /dev/null\n+++ b/test.cpp\n@@ -0,0 +1 @@\n+test();\n'
  const result = patches('```diff\n' + a + b + '```')
  assert.deepEqual(
    result.map((p) => [p.name, p.plus, p.minus]),
    [
      ['x.cpp', 1, 1],
      ['test.cpp', 1, 0],
    ],
  )
  assert.equal(result.map((p) => p.raw).join(''), a + b)
  assert.deepEqual(patches('no changes'), [])
})
