import type { Fit, LaunchOptions, LaunchPlan, Preflight } from './api'
import { settingFields, type SharedLaunch } from '../vendor/fastllm-bench/core/share.js'

// Bench reads the resolved plan for the engine and speculative method.
export function benchOptions(o: LaunchOptions) {
  const { draft_tokens, gpu_mib, host_mib, profile, offload, engram, threads } = o
  return { draft_tokens, gpu_mib, host_mib, profile, offload, engram, threads }
}

export {
  models,
  parseShare,
  shareBase,
  shareCode,
  shareSummary,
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
  if (o.speculative === 'dflash2' && !check.dflash) issues.push('未检测到 DFlash2 草稿权重，需要单独配置。')
  const need = Math.max(o.gpu_mib ?? 0, s.peak)
  const ram = Math.max(o.host_mib ?? 0, s.host)
  const gpu = check.gpus[s.cards - 1]
  if (!gpu) issues.push('需要 ' + s.cards + ' 张兼容显卡，当前只有 ' + check.gpus.length + ' 张。')
  else if (gpu.available < need)
    issues.push('每卡预算差 ' + (need - gpu.available).toLocaleString() + ' MiB，可尝试混推或缩短上下文。')
  if (check.host_mib < ram) issues.push('主存预算差 ' + (ram - check.host_mib).toLocaleString() + ' MiB。')
  if (!s.peak) issues.push('分享方未提供显存估算，需在本机重新规划。')
  return issues
}

export function planChanges(s: SharedLaunch, p: LaunchPlan, cards: number, current: LaunchOptions) {
  const diff: string[] = []
  if (s.cards !== cards) diff.push('显卡数量')
  if (s.mode !== p.mode) diff.push('全显存 / 混推')
  const resolved = { ...current, ...p, prefix_cache: p.prefix_cache ? 'on' : 'off' }
  if (s.id === 'fastmuse' && Boolean(s.options.draft_tokens) !== Boolean(current.draft_tokens))
    diff.push('动态选宽')
  const expected = { ...s.options, draft_tokens: s.draft }
  for (const key of settingFields) {
    const v = resolved[key]
    const fallback = typeof expected[key] === 'number' ? 0 : 'auto'
    if ((expected[key] ?? fallback) !== (v === 'native' ? 'auto' : (v ?? fallback))) diff.push(key)
  }
  if (s.cards === cards && (s.options.parallel ?? 'single') !== p.parallel) diff.push('并行模式')
  return diff
}
