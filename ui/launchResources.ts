import type { LaunchOptions } from './api'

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
    base
      .slice(0, len)
      .replace(/[\uD800-\uDBFF]$/, '')
      .trimEnd()
  for (let n = 1; ; n++) {
    const suffix = n === 1 ? '' : ' ' + n
    const candidate = trim(64 - suffix.length) + suffix
    if (!existing.includes(candidate)) return candidate
  }
}
