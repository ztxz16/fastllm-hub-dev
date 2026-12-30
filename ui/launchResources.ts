import type { LaunchOptions, LaunchPlan, MediaOptions } from './api'

export const draftMethods: Record<string, string> = {
  dflash2: 'DFlash2',
  dspark: 'DSpark',
  dfly: 'DFly2.1',
}

export function draftName(p: LaunchPlan) {
  if (!p.draft_tokens || p.speculative === 'off') return '无推测'
  const method = draftMethods[p.speculative] ?? p.speculative.toUpperCase()
  if (p.draft_mode === 'dynamic') return method + ' 动态 ≤ ' + p.draft_tokens
  if (p.draft_mode === 'threshold') return method + ' 阈值 ' + p.threshold + ' ≤ ' + p.draft_tokens
  if (p.draft_mode === 'limited') return method + ' 动态受限'
  return method + (p.draft_mode === 'fixed' ? ' 固定 × ' : ' × ') + p.draft_tokens
}

// Keep saved presets and hand-written CLI flags on the same Launch v1 fields.
export function draftSetting(o: LaunchOptions, muse: boolean) {
  if (o.speculative === 'off' || o.vision === 'on') return 'off'
  if ((muse && o.draft_tokens) || o.threshold === '0') return 'fixed'
  if (o.threshold && o.threshold !== 'auto') return 'threshold'
  if (o.profile === 'api' && (!o.speculative || o.speculative === 'auto') && !o.draft_tokens) return 'auto'
  return 'dynamic'
}

export function withDraftSetting(
  options: LaunchOptions,
  mode: string,
  muse: boolean,
  method: LaunchOptions['speculative'],
  width: number,
) {
  const next = { ...options }
  delete next.threshold
  if (mode === 'off' || mode === 'auto') {
    delete next.draft_tokens
    next.speculative = mode
    return next
  }
  next.speculative = method
  if (muse) {
    // Passing even the default width explicitly pins a single graph.
    if (mode === 'dynamic') delete next.draft_tokens
    else next.draft_tokens = options.draft_tokens || width
  } else if (mode === 'fixed') next.threshold = '0'
  else if (mode === 'threshold') next.threshold = '0.2'
  return next
}

type Resources = Pick<LaunchOptions, 'devices' | 'gpu_mib' | 'host_mib'>

export function resourceLimits({ devices, gpu_mib, host_mib }: Resources = {}) {
  return {
    devices: devices?.length ? devices : undefined,
    gpu_mib: gpu_mib || undefined,
    host_mib: host_mib || undefined,
  }
}

export function resourceSummary(o?: Resources, includeDevices = true) {
  const { devices, gpu_mib, host_mib } = resourceLimits(o)
  const size = (mib: number) => (mib % 1024 ? mib.toLocaleString() + ' MiB' : mib / 1024 + ' GiB')
  return [
    includeDevices && devices && 'GPU ' + devices.join(' + '),
    gpu_mib && (devices?.length === 1 ? '显存 ' : '每卡显存 ') + size(gpu_mib),
    host_mib && '内存 ' + size(host_mib),
  ]
    .filter(Boolean)
    .join(' · ')
}

export function isResourceError(message: string) {
  return message.includes('预算超出可用资源') || message.includes('所选 GPU 不可见')
}

export function nextTitle(base: string, existing: string[]) {
  const trim = (len: number) =>
    base.trim()
      .slice(0, len)
      .replace(/[\uD800-\uDBFF]$/, '')
      .trimEnd()
  for (let n = 1; ; n++) {
    const suffix = n === 1 ? '' : ' ' + n
    const candidate = trim(64 - suffix.length) + suffix
    if (!existing.includes(candidate)) return candidate
  }
}

// Only export portable Launch v1 fields. Never serialize an entry's path, ID,
// credentials or the raw command pasted into the editor.
const launchKeys = new Set<string>([
  'engine', 'devices', 'gpu_mib', 'host_mib', 'profile', 'context', 'concurrency',
  'speculative', 'vision', 'threshold', 'draft_tokens', 'prefix_cache', 'offload',
  'memory', 'kv', 'precision', 'parallel', 'engram', 'chunk', 'threads', 'resident',
  'generate_only', 'vae_precision',
] satisfies (keyof LaunchOptions | keyof MediaOptions)[])

export function launchFlags(options: LaunchOptions | MediaOptions) {
  const lines: string[] = []
  for (const [key, value] of Object.entries(options)) {
    if (!launchKeys.has(key)) continue
    if (value == null || value === 'auto' || value === 0 || value === false || String(value) === '') continue
    // Launch v1 has only enum tokens, numbers, booleans and numeric device IDs.
    if (!/^[a-z0-9]+(?:[.,][0-9]+)*$/i.test(String(value))) continue
    const flag = key === 'gpu_mib' ? 'gpu-memory' : key === 'host_mib' ? 'host-memory' : key.replaceAll('_', '-')
    let raw = value === true ? 'on' : String(value)
    if (typeof value === 'number' && value % 1024 === 0) {
      if (key.endsWith('_mib')) raw = value / 1024 + 'G'
      else if (['context', 'chunk', 'resident'].includes(key)) raw = value === 1048576 ? '1M' : value / 1024 + 'K'
    }
    lines.push('--' + flag + ' ' + raw)
  }
  return lines.join('\n')
}
