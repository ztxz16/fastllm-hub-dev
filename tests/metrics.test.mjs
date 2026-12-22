import test from 'node:test'
import assert from 'node:assert/strict'
import {summarize} from '../ui/metrics.ts'
test('aggregate durations are weighted, cached tokens excluded, peak uses sufficient output',()=>{
 const summary=summarize([
  {prompt:100,cached:20,tokens:21,first_us:100000,decode_us:200000},
  {prompt:200,cached:0,tokens:16,first_us:400000,decode_us:100000},
  {prompt:100,cached:100,tokens:2,first_us:30000,decode_us:2000},
  {prompt:25,cached:25,tokens:1,first_us:10000,decode_us:0},
 ])
 assert.equal(summary.prefill,560)
 assert.equal(summary.decode,36e6/302000)
 assert.equal(summary.peak,150)
 assert.equal(summary.ttft,135)
 assert.equal(summary.rows.at(-1).decode,null)
 assert.equal(summary.rows.at(-1).prefill,null)
})
test('empty and tiny samples cannot produce peaks or invented numbers',()=>{
 for(const k of ['peak','ttft','decode','prefill'])assert.equal(summarize([])[k],null)
 assert.equal(summarize([{prompt:70,cached:0,tokens:10,first_us:1000,decode_us:100}]).peak,null)
})
