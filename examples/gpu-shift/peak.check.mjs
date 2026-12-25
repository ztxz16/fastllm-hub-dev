// Standalone exercise. The initial implementation intentionally fails two cases.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { peakGiB } from './peak.mjs'

const cases = [
  ['no jobs', [], 0],
  ['one job', [[0, 3, 9]], 9],
  ['true overlap', [[1, 5, 8], [3, 7, 6]], 14],
  ['nested jobs and an idle gap', [[0, 10, 4], [2, 3, 8], [12, 20, 7]], 12],
  ['11 GiB job starts when 9 GiB job ends', [[5, 8, 11], [0, 5, 9]], 11],
  ['multiple changes in one tick', [[4, 9, 5], [4, 6, 6], [1, 4, 7], [2, 4, 2], [0, 8, 1]], 12],
]
for (const [name, rows, expected] of cases) {
  test(name, () => {
    const jobs = rows.map(([start, end, gib]) => Object.freeze({start, end, gib}))
    assert.equal(peakGiB(Object.freeze(jobs)), expected)
    assert.equal(peakGiB(Object.freeze([...jobs].reverse())), expected)
  })
}
