import type { EngineBuild, Fit, LaunchOptions, LaunchPlan, Preflight } from './api'
import { settingFields, type SharedLaunch } from '../vendor/fastllm-bench/core/share.js'

// Bench reads the resolved plan for the engine and speculative method.
export function benchOptions(o: LaunchOptions) {
  const { draft_tokens, gpu_mib, host_mib, profile, offload, engram, threads, vision } = o
  return { draft_tokens, gpu_mib, host_mib, profile, offload, engram, threads, vision }
}

export {
  models,
  parseShare,
  shareBase,
  shareCode,
  type SharedLaunch,
} from '../vendor/fastllm-bench/core/share.js'

// Older short, single-stream captures omitted the sender's memory estimate.
// Only offer the node's full-GPU estimate for this narrow case. The planner
// still has to validate the exact launch after all files are available.
export function withNodeEstimate(s: SharedLaunch, fit?: Fit): SharedLaunch {
  const o = s.options
  const full = fit?.full_gpu_mib
  if (
    s.peak ||
    !full ||
    fit?.level !== 'gpu' ||
    !fit.host_mib ||
    s.mode !== 'gpu' ||
    s.cards !== 1 ||
    o.concurrency !== 1 ||
    (o.context ?? Infinity) > 8192 ||
    (o.chunk ?? Infinity) > 4096 ||
    o.speculative !== 'off' ||
    (o.gpu_mib && o.gpu_mib < full) ||
    (o.host_mib && o.host_mib < fit.host_mib)
  )
    return s
  return { ...s, peak: full, host: Math.max(s.host, fit.host_mib) }
}

const shortfall = (mib: number) => mib < 1024 ? mib.toLocaleString() + ' MiB' : (mib / 1024).toFixed(1) + ' GiB'

export function assess(s: SharedLaunch, check: Preflight) {
  if (check.warning) return [check.warning]
  if (!check.gpus?.length || check.host_mib == null) return ['缺少设备容量信息，请在启动预览中确认。']
  const issues: string[] = []
  const o = s.options
  for (const k of ['context', 'concurrency', 'chunk', 'threads', 'draft_tokens'] as const) {
    const max = check.limits?.[k]
    if (typeof max === 'number' && (k === 'draft_tokens' ? s.draft : (o[k] ?? 0)) > max)
      issues.push('参数 ' + k + ' 超过引擎上限 ' + max)
  }
  for (const k of ['parallel', 'speculative', 'precision', 'memory', 'kv'] as const) {
    const v = o[k]
    if (v && v !== 'off' && check[k] && !check[k].includes(v)) issues.push('引擎不支持 ' + v)
  }
  if (o.vision === 'on' && check.limits?.vision === false) issues.push('引擎不支持图片输入。')
  if (o.resident && check.limits?.resident === false) issues.push('引擎不支持常驻 KV 设置。')
  if (o.engram === 'cpu' && check.engram && !check.engram.includes('cpu'))
    issues.push('引擎不支持常驻 N-gram。')
  if (o.speculative === 'dflash2' && !check.dflash) issues.push('未检测到 DFlash2 草稿权重，需要单独配置。')
  const need = Math.max(o.gpu_mib ?? 0, s.peak)
  const ram = Math.max(o.host_mib ?? 0, s.host)
  const gpu = check.gpus[s.cards - 1]
  if (!gpu) issues.push('需要 ' + s.cards + ' 张兼容显卡，当前只有 ' + check.gpus.length + ' 张。')
  else if (gpu.available < need)
    issues.push('每卡预算差 ' + shortfall(need - gpu.available) + '，可混推或缩短上下文。')
  if (check.host_mib < ram) issues.push('主存预算差 ' + shortfall(ram - check.host_mib) + '。')
  if (!s.peak) issues.push('分享方未提供显存估算，需在本机重新规划。')
  return issues
}

export function planChanges(s: SharedLaunch, p: LaunchPlan, cards: number, current: LaunchOptions) {
  const diff: string[] = []
  if (s.cards !== cards) diff.push('显卡数量')
  if (s.mode !== p.mode) diff.push('全显存 / 混推')
  const resolved = { ...current, ...p, prefix_cache: p.prefix_cache ? 'on' : 'off' }
  if (s.options.engine === 'fastmuse' && Boolean(s.options.draft_tokens) !== Boolean(current.draft_tokens))
    diff.push('动态选宽')
  const expected = { ...s.options, draft_tokens: s.draft }
  for (const key of settingFields) {
    const v = resolved[key]
    const fallback = typeof expected[key] === 'number' ? 0 : 'auto'
    if (key === 'engram' && !expected.engram && !current.engram) continue
    if ((expected[key] ?? fallback) !== (v === 'native' ? 'auto' : (v ?? fallback))) diff.push(key)
  }
  if (cards === s.cards && (s.options.parallel ?? 'single') !== p.parallel) diff.push('并行模式')
  return diff
}

// Match the release catalog's SemVer ordering, including numeric prerelease
// identifiers. Source hashes identify a build but cannot tell us its age.
export function compareVersions(a?: string, b?: string) {
  const pattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/
  const left = a?.match(pattern)
  const right = b?.match(pattern)
  if (!left || !right) return
  const pre = (m: RegExpMatchArray) => m[4]?.split('.') ?? []
  const x = pre(left)
  const y = pre(right)
  if ([...x, ...y].some((v) => /^0\d+$/.test(v))) return
  for (const i of [1, 2, 3]) {
    if (left[i] !== right[i]) return BigInt(left[i]) > BigInt(right[i]) ? 1 : -1
  }
  if (!x.length || !y.length) return Math.sign(y.length - x.length)
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    const l = x[i],
      r = y[i]
    if (l === r) continue
    const ln = /^\d+$/.test(l),
      rn = /^\d+$/.test(r)
    if (ln !== rn) return ln ? -1 : 1
    if (ln) return BigInt(l) > BigInt(r) ? 1 : -1
    return l > r ? 1 : -1
  }
  return Math.sign(x.length - y.length)
}

export function compareEngine(s: SharedLaunch, local?: Partial<EngineBuild> | null) {
  const sent = s.engineBuild
  const label = (b?: Partial<EngineBuild> | null) =>
    b?.version ? 'v' + b.version + (b.source ? ' · ' + b.source.slice(0, 10) : '') : '未知'
  const order = compareVersions(sent?.version, local?.version)
  const state =
    order === undefined || (order === 0 && !local?.source)
      ? 'unknown'
      : order === 0 && sent?.source === local?.source
        ? 'same'
        : 'different'
  return { state, order, sent: label(sent), local: label(local) }
}

// Only try the same model. Keep memory ceilings, offload policy, vision and
// activation precision even if the local planner needs to relax other fields.
export function shareCandidates(s: SharedLaunch, missingDraft: boolean) {
  const o = s.options
  const { engine, profile, vision, precision, gpu_mib, host_mib, offload } = o
  const base: LaunchOptions = { engine, profile, vision, precision, gpu_mib, host_mib, offload }
  if (missingDraft || o.speculative === 'off') base.speculative = 'off'
  if (vision === 'on') {
    base.concurrency = 1
    base.prefix_cache = 'off'
    base.speculative = 'off'
  }
  const close: LaunchOptions = {
    ...base,
    context: o.context,
    concurrency: o.concurrency,
    prefix_cache: o.prefix_cache,
    speculative: missingDraft ? 'off' : o.speculative,
    kv: o.kv,
  }
  return [
    ...(!missingDraft ? [{ original: true, options: o, single: s.cards === 1 }] : []),
    { original: false, options: close, single: false },
    { original: false, options: base, single: false },
  ]
}

const fieldNames: Record<string, string> = {
  context: '上下文',
  concurrency: '并发',
  parallel: '并行',
  prefix_cache: '前缀缓存',
  memory: '内存管理',
  resident: '常驻 KV',
  kv: 'KV 精度',
  precision: '计算精度',
  draft_tokens: '草稿长度',
  speculative: '推测解码',
  threshold: '草稿阈值',
  threads: 'CPU 线程',
  chunk: '预填充分块',
  engram: 'N-gram',
  vision: '视觉',
  gpu_mib: '每卡显存上限',
  host_mib: '主存上限',
  profile: '场景',
  offload: '混推策略',
}
export function differences(s: SharedLaunch, p: LaunchPlan, cards: number, current: LaunchOptions) {
  const label = (v: unknown) => {
    if (v == null || v === 'native' || v === 'auto' || v === 0) return '自动'
    const labels: Record<string, string> = {
      on: '开启',
      off: '关闭',
      gpu: '全显存',
      hybrid: '混推',
      single: '单卡',
      strict: '严格',
      pooled: '内存池',
      cpu: '内存',
      mmap: '磁盘按需读取',
    }
    return labels[String(v)] ?? String(v)
  }
  const actual = { ...current, ...p, prefix_cache: p.prefix_cache ? 'on' : 'off' }
  return planChanges(s, p, cards, current).map((k) => {
    if (k === '显卡数量') return [k, s.cards + ' 张', cards + ' 张']
    if (k === '全显存 / 混推') return ['运行方式', label(s.mode), label(p.mode)]
    if (k === '并行模式') return [k, label(s.options.parallel ?? 'single'), label(p.parallel)]
    if (k === '动态选宽')
      return [k, s.options.draft_tokens ? '关闭' : '开启', current.draft_tokens ? '关闭' : '开启']
    const key = k as keyof typeof s.options
    if (key === 'draft_tokens') return [fieldNames[k], String(s.draft), String(p.draft_tokens)]
    return [fieldNames[k] ?? k, label(s.options[key]), label(actual[key])]
  })
}
