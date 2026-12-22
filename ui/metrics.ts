import type { Sample } from './api'

export const peakMin = 16
type OptionalRate = number | null
export const ratio = (amount: number, us: number): OptionalRate =>
  amount > 0 && us > 0 ? (amount * 1e6) / us : null

export function summarize(samples: Sample[]) {
  let input = 0,
    cached = 0,
    output = 0,
    first = 0,
    readUs = 0,
    generated = 0,
    decodeUs = 0,
    peak: number | null = null
  const rows = samples.map((s) => {
    const fresh = s.prompt - s.cached
    const prefill = ratio(fresh, s.first_us)
    const decode = ratio(s.tokens - 1, s.decode_us)
    input += s.prompt
    cached += s.cached
    output += s.tokens
    first += s.first_us
    if (prefill !== null) readUs += s.first_us
    if (decode !== null) {
      generated += s.tokens - 1
      decodeUs += s.decode_us
      if (s.tokens >= peakMin) peak = Math.max(peak ?? 0, decode)
    }
    return { ...s, prefill, decode, first: s.first_us / 1000 }
  })
  return {
    rows,
    input,
    cached,
    output,
    peak,
    ttft: samples.length ? first / samples.length / 1000 : null,
    prefill: ratio(input - cached, readUs),
    decode: ratio(generated, decodeUs),
  }
}
export type Row = ReturnType<typeof summarize>['rows'][number]
