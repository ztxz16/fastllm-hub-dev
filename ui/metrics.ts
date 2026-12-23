import type { Sample, LocalModel } from './api'

// Local weights can share the same container format across engines.
export const modelLabel = (m?: LocalModel) => (m?.local ? m.id : m?.quant)
export const peakMin = 16
type OptionalRate = number | null
export const ratio = (amount: number, us: number): OptionalRate =>
  amount > 0 && us > 0 ? (amount * 1e6) / us : null

export const sources: Record<string, string> = {
  chat: '对话',
  api: '外部 API',
  codex: 'Codex',
  dsh: 'DeepSeek Harness',
  opencode: 'OpenCode',
  benchmark: '性能测试',
}
export const success = (s: Sample) => !(s.status >= 400 || s.finish === 'cancelled' || s.finish === 'error')
export function toRow(s: Sample) {
  const valid = success(s)
  return {
    ...s,
    prefill: valid ? ratio(s.prompt - s.cached, s.first_us) : null,
    decode: valid ? ratio(s.tokens - 1, s.decode_us) : null,
    first: valid && s.first_us > 0 ? s.first_us / 1000 : null,
  }
}
export function summarize(samples: Sample[]) {
  let input = 0,
    cached = 0,
    output = 0,
    first = 0,
    readUs = 0,
    freshTotal = 0,
    generated = 0,
    decodeUs = 0,
    peak: number | null = null
  const delays: number[] = []
  const rows = samples.filter(success).map(toRow)
  for (const s of rows) {
    const { prefill, decode } = s
    input += s.prompt
    cached += s.cached
    output += s.tokens
    if (s.first_us > 0) {
      first += s.first_us
      delays.push(s.first_us / 1000)
    }
    if (prefill !== null) {
      readUs += s.first_us
      freshTotal += s.prompt - s.cached
    }
    if (decode !== null) {
      generated += s.tokens - 1
      decodeUs += s.decode_us
      if (s.tokens >= peakMin) peak = Math.max(peak ?? 0, decode)
    }
  }
  delays.sort((a, b) => a - b)
  const percentile = (p: number) => delays[Math.ceil(delays.length * p) - 1] ?? null
  return {
    rows,
    p50: percentile(0.5),
    p95: percentile(0.95),
    timed: delays.length,
    input,
    cached,
    output,
    peak,
    ttft: delays.length ? first / delays.length / 1000 : null,
    prefill: ratio(freshTotal, readUs),
    decode: ratio(generated, decodeUs),
  }
}
export type Row = ReturnType<typeof summarize>['rows'][number]

export function recommend(models: LocalModel[], gpu: { total: number | null; used: number | null }) {
  if (gpu.total == null || gpu.used == null || gpu.total <= 0 || gpu.used > gpu.total) return null
  const free = (gpu.total - gpu.used) / 1024
  // A screening heuristic, not an engine allocation estimate.
  const room = free - Math.max(2, (gpu.total / 1024) * 0.1)
  const candidates = models.filter(
    (m) => m.supported && m.status !== 'invalid' && m.size > 0 && m.size / 2 ** 30 <= room,
  )
  candidates.sort(
    (a, b) => Number(b.status === 'installed') - Number(a.status === 'installed') || a.size - b.size,
  )
  return { free, model: candidates[0] ?? null }
}
