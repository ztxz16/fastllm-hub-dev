// Compare each pinned file with ModelScope without fetching weights.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { createHash } from 'node:crypto'

const rows = JSON.parse(readFileSync('src/studio/models.json', 'utf8'))
const fetch = (url, limit) =>
  execFileSync(
    'curl',
    [
      '-q',
      '--fail',
      '--silent',
      '--show-error',
      '--location',
      '--proto',
      '=https',
      '--proto-redir',
      '=https',
      '--retry',
      '2',
      '--connect-timeout',
      '12',
      '--max-time',
      '90',
      '--max-filesize',
      String(limit),
      url,
    ],
    { maxBuffer: limit + 1024, windowsHide: true },
  )
const unique = new Set()
for (const { id, repo, revision, files } of rows) {
  assert.match(repo, /^[\w-][\w.-]*\/[\w-][\w.-]*$/)
  assert.match(revision, /^[0-9a-f]{40}$/)
  assert(!unique.has(id))
  unique.add(id)
  const url =
    'https://www.modelscope.cn/api/v1/models/' + repo + '/repo/files?Revision=' + revision + '&Recursive=true'
  const remote = JSON.parse(fetch(url, 8 * 1024 * 1024)).Data.Files
  const hashes = new Map(files.map((f) => [f.name, f]))
  assert.equal(hashes.size, files.length)
  for (const part of files) {
    const item = remote.find((v) => v.Path === part.name)
    assert.equal(item?.Sha256, part.sha256, id + ' / ' + part.name)
    assert.equal(item.Size, part.size, part.name)
  }
  const index = files.find((f) => f.name.endsWith('.safetensors.index.json'))
  assert.ok(index)
  const bytes = fetch(
    'https://www.modelscope.cn/models/' + repo + '/resolve/' + revision + '/' + index.name,
    index.size,
  )
  assert.equal(createHash('sha256').update(bytes).digest('hex'), index.sha256)
  const shards = new Set(Object.values(JSON.parse(bytes).weight_map))
  for (const name of shards) assert.ok(hashes.has(name), id + ' missing ' + name)
  console.log(id, revision.slice(0, 10), files.length, 'files', shards.size, 'shards')
}
