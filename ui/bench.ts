import type { Answer, StudioState, Metrics } from './api'
import { models, parseShare, shareBase, shareCode } from './share.ts'

function median(xs: (number | null)[]) {
  if (xs.length !== 3 || xs.some((n) => n == null || !Number.isFinite(n))) return null
  return xs.map(Number).sort((a, b) => a - b)[1]
}
const valid = (v?: number): v is number => v != null && Number.isSafeInteger(v) && v >= 0
export function measure(a: Answer) {
  const { tokens, first_us, last_us, prompt, cached } = a
  if (
    !a.done ||
    a.error ||
    !['stop', 'length', 'eos'].includes(a.finish) ||
    !valid(tokens) ||
    tokens < 2 ||
    tokens > 128 ||
    !valid(prompt) ||
    !prompt ||
    !valid(cached) ||
    cached > prompt ||
    !valid(first_us) ||
    !first_us ||
    !valid(last_us) ||
    last_us <= first_us
  )
    throw Error('这轮缺少有效时序或输入计数，请重新测试。')
  return {
    prompt,
    cached,
    tokens,
    first_us,
    last_us,
    ttft: first_us / 1000,
    decode: ((tokens - 1) * 1e6) / (last_us - first_us),
    prefill: prompt === cached ? null : ((prompt - cached) * 1e6) / first_us,
  }
}
export type Round = ReturnType<typeof measure>
export function summarizeBench(rounds: Round[]) {
  const warm = rounds.slice(1)
  if (rounds.length !== 4 || rounds.some((v) => v.prompt !== rounds[0].prompt))
    throw Error('四轮的输入需一致。')
  return {
    ttft: median(warm.map((r) => r.ttft)),
    decode: median(warm.map((r) => r.decode)),
    prefill: median(warm.map((r) => r.prefill)),
    hit: warm.reduce((n, r) => n + r.cached, 0) / rounds[0].prompt / 3,
  }
}
const safe = (s?: string | null) =>
  typeof s === 'string' && /^[a-zA-Z0-9 ._+(),·-]{1,92}$/.test(s) ? s : null
export function report(info: StudioState, metrics: Metrics | undefined, rounds: Round[]) {
  const e = info.engine,
    m = info.models.find((m) => m.id === e.id),
    p = e.plan
  if (e.status !== 'ready' || !m || !p || e.attached || !e.instance)
    throw Error('需要使用 Hub 启动并规划的模型。')
  const hw = metrics?.hardware
  const ids = e.gpus?.split(',') || []
  const gpus = ids
    .map((id) => hw?.gpus.find((g) => g.index === id))
    .map((g) => ({ name: safe(g?.name), driver: safe(g?.driver), sm: g?.sm ?? null, mib: g?.total ?? null }))
  const command =
    typeof e.command === 'string' &&
    /^fastllm-hub serve [a-zA-Z0-9._-]+( --[a-z-]+ [a-zA-Z0-9,._-]+)*$/.test(e.command) &&
    (!m.local || Object.hasOwn(models, m.id))
      ? e.command.replace(/ --devices [0-9,]+/g, '')
      : null
  return {
    schema: 'fastllm.bench.v1',
    site: 'https://fastllm.com.cn',
    date: new Date().toISOString().slice(0, 10),
    self_reported: true,
    weights: m.local ? 'local' : 'catalog',
    workload: 'builtin-128-v1',
    temperature: 0,
    streams: 1,
    model: m.local
      ? Object.hasOwn(models, m.id)
        ? models[m.id as keyof typeof models][0]
        : 'Local model'
      : (safe(m.name) ?? safe(m.id) ?? 'Model'),
    engine: safe(m.engine),
    quant: m.quant?.match(/^[A-Za-z0-9 /._+-]{1,24}$/)?.[0] ?? null,
    revision: m.managed && m.revision && /^[0-9a-f]{40}$/.test(m.revision) ? m.revision : null,
    hub: safe(info.version),
    os: safe(info.os),
    ram_mib: hw?.total ?? null,
    gpus,
    config: {
      gpu_budget_mib: e.options?.gpu_mib || null,
      context: e.context,
      slots: e.concurrency,
      speculative: safe(p.speculative),
      draft: p.draft_tokens,
      mode: safe(p.mode),
      precision: safe(p.precision),
      kv: safe(p.kv),
      memory: safe(p.memory),
      prefix: e.prefix_cache,
      chunk: p.chunk,
      parallel: safe(p.parallel),
    },
    command,
    share_code: shareCode(m, e),
    rounds,
    median: summarizeBench(rounds),
  }
}
export type BenchReport = ReturnType<typeof report>
export const fmt = (n: number | null, d = 1) => (n === null ? '—' : n.toFixed(d))
export function hardware(r: BenchReport) {
  const labels = r.gpus.map(
    (g) =>
      (g.name || 'GPU') + (g.mib ? ' · ' + fmt(g.mib / 1024) + ' GiB' : '') + (g.sm ? ' · SM' + g.sm : ''),
  )
  return (
    (labels.length > 1 && new Set(labels).size === 1
      ? labels.length + ' × ' + labels[0]
      : labels.join(' + ')) || 'GPU —'
  )
}
export function describe(r: BenchReport, en: boolean) {
  const c = r.config
  const shared = r.share_code && parseShare(r.share_code)
  const adaptive = shared && shared.id === 'fastmuse' && shared.draft && !shared.options.draft_tokens
  return [
    r.engine,
    c.mode,
    c.memory,
    'KV ' + c.kv,
    'CTX ' + c.context,
    '×' + c.slots,
    c.speculative === 'off'
      ? en
        ? 'No draft'
        : '无推测'
      : c.speculative + (adaptive ? ' auto:' : ' ×') + c.draft,
    c.gpu_budget_mib ? 'GPU limit ' + fmt(c.gpu_budget_mib / 1024) + ' GiB' : null,
  ]
    .filter(Boolean)
    .join(' · ')
}
export function markdown(r: BenchReport, en: boolean) {
  const a = r.rounds[0],
    v = r.median
  return [
    '**FastLLM Hub v' + r.hub + ' · ' + r.model + '**',
    hardware(r) + ' · ' + r.os,
    describe(r, en),
    (en ? 'Median of rounds 2–4' : '第 2–4 轮中位数') +
      ' · Decode ' +
      fmt(v.decode) +
      ' tok/s · TTFT ' +
      fmt(v.ttft, 2) +
      ' ms · ' +
      (en ? 'Cache hit' : '缓存命中') +
      ' ' +
      fmt(v.hit * 100) +
      '%',
    (en ? 'Round 1' : '第 1 轮') +
      ' · Prefill≈ ' +
      fmt(a.prefill) +
      ' tok/s · Decode ' +
      fmt(a.decode) +
      ' tok/s · TTFT ' +
      fmt(a.ttft, 2) +
      ' ms',
    '| # | Input | Cached | Output | Decode (tok/s) | TTFT (ms) |',
    '|---|---|---|---|---|---|',
    ...r.rounds.map(
      (x, i) =>
        '| ' + [i + 1, x.prompt, x.cached, x.tokens, fmt(x.decode), fmt(x.ttft, 2)].join(' | ') + ' |',
    ),
    (en
      ? 'Local self-test, unverified · single stream · T=0 · up to 128 tokens'
      : '本地自测，未经独立认证 · 单路串行 · 温度 0 · 输出上限 128 tokens') +
      ' · ' +
      r.date,
    ...(r.command
      ? [
          '',
          '~~~sh',
          r.command,
          '# ' + (en ? 'In another terminal' : '在另一终端运行'),
          'fastllm-hub --connect 8000 bench card --json',
          '~~~',
        ]
      : []),
    ...(r.share_code
      ? [
          '',
          (en ? 'Import in FastLLM Hub' : '导入 FastLLM Hub') + '  ' + r.share_code,
          shareBase + r.share_code,
        ]
      : [r.site]),
  ].join('\n')
}
